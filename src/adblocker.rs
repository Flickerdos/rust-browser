//! Блокировщик рекламы на базе `adblock` (движок Brave) со списками uBlock Origin.
//!
//! Три уровня защиты (как uBlock Origin в Firefox):
//! 1. **Сеть** — каждый запрос проверяется [`AdBlocker::should_block`] (см. `webview2.rs`).
//! 2. **Скриптлеты** — `+js(...)` правила uBO (json-prune, set-constant...) внедряются в
//!    страницу ДО её скриптов: [`AdBlocker::document_start_script`]. Это то, что режет
//!    рекламу на YouTube и подобных сайтах, где она идёт с того же домена.
//! 3. **Косметика** — скрытие элементов: [`AdBlocker::cosmetic_css`].

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use adblock::{
    Engine,
    cosmetic_filter_cache::ProceduralOrActionFilter,
    lists::{FilterSet, ParseOptions},
    request::Request,
    resources::PermissionMask,
};

use crate::scriptlets;

/// Описание подписки на фильтры.
pub struct FilterList {
    pub id: &'static str,
    pub title: &'static str,
    pub urls: &'static [&'static str],
    /// Доверенный список: может использовать `trusted-*` скриптлеты.
    pub trusted: bool,
}

pub const FILTER_LISTS: &[FilterList] = &[
    FilterList {
        id: "ublock",
        title: "uBlock Origin (фильтры, вредоносное, приватность, быстрые исправления)",
        urls: &[
            "https://ublockorigin.github.io/uAssets/filters/filters.txt",
            "https://ublockorigin.github.io/uAssets/filters/badware.txt",
            "https://ublockorigin.github.io/uAssets/filters/privacy.txt",
            "https://ublockorigin.github.io/uAssets/filters/quick-fixes.txt",
            "https://ublockorigin.github.io/uAssets/filters/unbreak.txt",
        ],
        trusted: true,
    },
    FilterList {
        id: "easylist",
        title: "EasyList — реклама",
        urls: &["https://easylist.to/easylist/easylist.txt"],
        trusted: false,
    },
    FilterList {
        id: "easyprivacy",
        title: "EasyPrivacy — трекеры",
        urls: &["https://easylist.to/easylist/easyprivacy.txt"],
        trusted: false,
    },
    FilterList {
        id: "ru",
        title: "RU AdList — реклама на русскоязычных сайтах",
        urls: &["https://easylist-downloads.adblockplus.org/advblock+cssfixes.txt"],
        trusted: false,
    },
    FilterList {
        id: "cookies",
        title: "Fanboy Cookie Monster — cookie-баннеры",
        urls: &["https://secure.fanboy.co.nz/fanboy-cookiemonster.txt"],
        trusted: false,
    },
    FilterList {
        id: "peterlowe",
        title: "Peter Lowe — рекламные и следящие серверы",
        urls: &["https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=1&mimetype=plaintext"],
        trusted: false,
    },
    FilterList {
        id: "malware",
        title: "URLhaus — сайты с вредоносными программами",
        urls: &["https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-online.txt"],
        trusted: false,
    },
    // ---- списки AdGuard (как в AdGuard-расширении для Firefox)
    FilterList {
        id: "adguard_base",
        title: "AdGuard Base — реклама (без дубля EasyList)",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/2_without_easylist.txt"],
        trusted: false,
    },
    FilterList {
        id: "adguard_tracking",
        title: "AdGuard Tracking Protection — трекеры и аналитика",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/3.txt"],
        trusted: false,
    },
    FilterList {
        id: "adguard_ru",
        title: "AdGuard Russian — реклама на русскоязычных сайтах",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/1.txt"],
        trusted: false,
    },
    FilterList {
        id: "adguard_annoyances",
        title: "AdGuard Annoyances — попапы, виджеты, раздражители",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/14.txt"],
        trusted: false,
    },
    FilterList {
        id: "adguard_cookies",
        title: "AdGuard Cookie Notices — уведомления о cookie",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/18.txt"],
        trusted: false,
    },
    FilterList {
        id: "adguard_mobile",
        title: "AdGuard Mobile Ads — мобильная реклама",
        urls: &["https://filters.adtidy.org/extension/ublock/filters/11.txt"],
        trusted: false,
    },
];

pub fn default_lists() -> Vec<String> {
    [
        "ublock",
        "easylist",
        "easyprivacy",
        "ru",
        "adguard_base",
        "adguard_ru",
        "cookies",
        "peterlowe",
        "malware",
    ]
    .map(String::from)
    .to_vec()
}

/// Что делать с сетевым запросом.
pub enum Verdict {
    Allow,
    Block,
    /// Подменить ответ безвредной «пустышкой» (правило `$redirect`).
    Redirect { mime: String, body: Vec<u8> },
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.rsplit('@').next().unwrap_or(auth);
    host.split(':').next().unwrap_or(host)
}

/// `data:mime;base64,XXXX` → (mime, байты).
fn parse_data_url(url: &str) -> Option<(String, Vec<u8>)> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.trim_end_matches(";base64").to_string();
    let body = if meta.ends_with(";base64") { STANDARD.decode(data).ok()? } else { data.as_bytes().to_vec() };
    Some((mime, body))
}

/// Домены из правил `||host^$popup`: движок Brave такие правила не поддерживает,
/// поэтому всплывающие окна (popunder) проверяются отдельно по этому списку.
fn popup_hosts(lists: &[(String, bool)]) -> HashSet<String> {
    let mut out = HashSet::new();
    for (text, _) in lists {
        for line in text.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("||") else { continue };
            let Some((pattern, opts)) = rest.split_once('$') else { continue };
            let opts: Vec<&str> = opts.split(',').collect();
            if !opts.contains(&"popup") || opts.iter().any(|o| o.starts_with("domain=") || o.starts_with('~')) {
                continue;
            }
            let host = pattern.trim_end_matches('^').trim_end_matches('/');
            if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
                out.insert(host.to_ascii_lowercase());
            }
        }
    }
    out
}

const CACHE_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Минимальный встроенный набор — работает до загрузки списков или без сети.
const BUILTIN_RULES: &str = r#"
$removeparam=utm_source,document
$removeparam=utm_medium,document
$removeparam=utm_campaign,document
$removeparam=utm_term,document
$removeparam=utm_content,document
$removeparam=gclid,document
$removeparam=yclid,document
$removeparam=_openstat,document
$removeparam=mc_eid,document
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^
||googletagservices.com^
||adservice.google.com^
||amazon-adsystem.com^
||adnxs.com^
||criteo.com^
||criteo.net^
||taboola.com^
||outbrain.com^
||scorecardresearch.com^
||hotjar.com^
||mc.yandex.ru^
||an.yandex.ru^
||ad.mail.ru^
||top-fwz1.mail.ru^
##.adsbygoogle
##[id^="google_ads_iframe"]
##[id^="div-gpt-ad"]
youtube.com##+js(set, ytInitialPlayerResponse.playerAds, undefined)
youtube.com##+js(set, ytInitialPlayerResponse.adPlacements, undefined)
youtube.com##+js(set, ytInitialPlayerResponse.adSlots, undefined)
youtube.com##+js(json-prune, playerResponse.adPlacements playerResponse.playerAds playerResponse.adSlots adPlacements playerAds adSlots)
youtube.com##ytd-rich-item-renderer:has(ytd-ad-slot-renderer)
youtube.com##ytd-rich-item-renderer:has(ytd-in-feed-ad-layout-renderer)
youtube.com##ytd-rich-item-renderer:has(ytd-display-ad-renderer)
youtube.com##ytd-rich-section-renderer:has(ytd-statement-banner-renderer)
youtube.com##ytd-rich-section-renderer:has(ytd-ad-slot-renderer)
youtube.com##ytd-search-pyv-renderer
youtube.com###masthead-ad
"#;

#[derive(Clone)]
pub struct AdBlocker {
    engine: Arc<RwLock<Arc<Engine>>>,
    enabled: Arc<AtomicBool>,
    popup_hosts: Arc<RwLock<Arc<HashSet<String>>>>,
    /// Сайты, на которых пользователь выключил блокировку.
    disabled_sites: Arc<RwLock<HashSet<String>>>,
}

impl AdBlocker {
    pub fn new(enabled: bool) -> Self {
        let builtin = [(BUILTIN_RULES.to_string(), true)];
        Self {
            engine: Arc::new(RwLock::new(Arc::new(build_engine(&builtin)))),
            enabled: Arc::new(AtomicBool::new(enabled)),
            popup_hosts: Arc::new(RwLock::new(Arc::new(popup_hosts(&builtin)))),
            disabled_sites: Arc::default(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn set_disabled_sites(&self, sites: &[String]) {
        *self.disabled_sites.write().expect("adblock lock") = sites.iter().map(|s| s.to_ascii_lowercase()).collect();
    }

    /// Работает ли блокировка на странице `page_url` (включена и сайт не в исключениях).
    pub fn active_for(&self, page_url: &str) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let host = host_of(page_url).to_ascii_lowercase();
        let host = host.trim_start_matches("www.");
        !self.disabled_sites.read().expect("adblock lock").iter().any(|s| {
            let s = s.trim_start_matches("www.");
            host == s || host.ends_with(&format!(".{s}"))
        })
    }

    fn engine(&self) -> Arc<Engine> {
        self.engine.read().expect("adblock lock").clone()
    }

    fn replace_engine(&self, engine: Engine, popups: HashSet<String>) {
        *self.engine.write().expect("adblock lock") = Arc::new(engine);
        *self.popup_hosts.write().expect("adblock lock") = Arc::new(popups);
    }

    /// Проверка сетевого запроса: пропустить, заблокировать или подменить «пустышкой».
    pub fn check(&self, url: &str, source_url: &str, request_type: &str, method: &str) -> Verdict {
        if !self.active_for(source_url) {
            return Verdict::Allow;
        }
        let Ok(request) = Request::new(url, source_url, request_type, method) else {
            return Verdict::Allow;
        };
        let result = self.engine().check_network_request(&request);
        if !result.should_block() {
            return Verdict::Allow;
        }
        match result.redirect.as_deref().and_then(parse_data_url) {
            Some((mime, body)) => Verdict::Redirect { mime, body },
            None => Verdict::Block,
        }
    }

    #[cfg(test)]
    pub fn should_block(&self, url: &str, source_url: &str, request_type: &str, method: &str) -> bool {
        !matches!(self.check(url, source_url, request_type, method), Verdict::Allow)
    }

    /// Всплывающее окно (`window.open`, target=_blank) на рекламный домен из правил `$popup`.
    pub fn is_ad_popup(&self, url: &str, opener: &str) -> bool {
        if !self.active_for(opener) {
            return false;
        }
        let host = host_of(url).to_ascii_lowercase();
        let hosts = self.popup_hosts.read().expect("adblock lock").clone();
        let mut h = host.as_str();
        loop {
            if hosts.contains(h) {
                return true;
            }
            match h.split_once('.') {
                Some((_, rest)) if rest.contains('.') => h = rest,
                _ => return false,
            }
        }
    }

    /// Адрес без следящих параметров (`utm_*`, `fbclid`… — правила `$removeparam`).
    pub fn clean_url(&self, url: &str) -> Option<String> {
        if !self.active_for(url) || !url.contains('?') {
            return None;
        }
        let request = Request::new(url, url, "document", "GET").ok()?;
        let result = self.engine().check_network_request(&request);
        result.rewritten_url.filter(|u| u != url)
    }

    /// Скрипт для внедрения в начало документа: скриптлеты uBO + CSS скрытия
    /// для конкретного сайта (без «мигания» рекламы).
    pub fn document_start_script(&self, url: &str) -> String {
        if !self.active_for(url) {
            return String::new();
        }
        let res = self.engine().url_cosmetic_resources(url);
        let mut css = selectors_to_css(&res.hide_selectors.iter().cloned().collect::<Vec<_>>());

        // Процедурные правила uBO: то, что выражается CSS (в т.ч. `:has()`), — в стили,
        // остальное (`:has-text`, `:upward`, `:remove()`...) — исполнителю procedural.js.
        let mut procedural = Vec::new();
        for raw in &res.procedural_actions {
            let Ok(filter) = serde_json::from_str::<ProceduralOrActionFilter>(raw) else { continue };
            match filter.as_css() {
                Some((selector, style)) if !selector.contains('{') && !style.contains('}') => {
                    css.push_str(&format!("{selector}{{{style}}}\n"));
                }
                _ => procedural.push(serde_json::to_value(&filter).unwrap_or_default()),
            }
        }

        if res.injected_script.is_empty() && css.is_empty() && procedural.is_empty() {
            return String::new();
        }
        let mut js = String::with_capacity(res.injected_script.len() + css.len() + 256);
        js.push_str("(function(){\n");
        if !res.injected_script.is_empty() {
            js.push_str("try {\n");
            js.push_str(&res.injected_script);
            js.push_str("\n} catch (e) { }\n");
        }
        if !css.is_empty() {
            let css = serde_json::to_string(&css).unwrap_or_default();
            // На момент создания документа <html> ещё может не быть — ждём его.
            js.push_str(&format!(
                "const st=document.createElement('style');st.textContent={css};\
                 const add=()=>{{const p=document.head||document.documentElement;if(p){{p.appendChild(st);return true;}}return false;}};\
                 if(!add()){{const mo=new MutationObserver(()=>{{if(add())mo.disconnect();}});mo.observe(document,{{childList:true,subtree:true}});}}\n"
            ));
        }
        if !procedural.is_empty() {
            let list = serde_json::to_string(&procedural).unwrap_or_else(|_| "[]".into());
            js.push_str(&format!("{{ const filters = {list};\n{}\n}}\n", include_str!("../assets/procedural.js")));
        }
        js.push_str("})();");
        js
    }

    /// Общие (generic) правила скрытия по найденным на странице классам/id.
    pub fn cosmetic_css(&self, url: &str, classes: &[String], ids: &[String]) -> String {
        if !self.active_for(url) {
            return String::new();
        }
        let engine = self.engine();
        let res = engine.url_cosmetic_resources(url);
        if res.generichide {
            return String::new();
        }
        selectors_to_css(&engine.hidden_class_id_selectors(classes, ids, &res.exceptions))
    }
}

/// Селекторы скрытия → CSS. Обычный список `a, b, c {}` отбрасывается ЦЕЛИКОМ, если хотя бы
/// один селектор браузеру непонятен, поэтому пачка оборачивается в `:where(...)` — у него
/// «прощающий» разбор: неверные селекторы пропускаются, остальные работают.
fn selectors_to_css(selectors: &[String]) -> String {
    let mut css = String::new();
    for chunk in selectors.chunks(50) {
        // Псевдоэлементы (::before) внутри :where() недопустимы — им отдельное правило.
        let (pseudo, plain): (Vec<&String>, Vec<&String>) = chunk.iter().partition(|s| s.contains("::"));
        if !plain.is_empty() {
            css.push_str(":where(");
            css.push_str(&plain.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",\n"));
            css.push_str("){display:none!important;}\n");
        }
        for s in pseudo {
            css.push_str(s);
            css.push_str("{display:none!important;}\n");
        }
    }
    css
}

/// `lists` — пары (текст списка, доверенный ли).
fn build_engine(lists: &[(String, bool)]) -> Engine {
    let mut set = FilterSet::new(false);
    for (text, trusted) in lists {
        let opts = ParseOptions {
            permissions: if *trusted { scriptlets::TRUSTED } else { PermissionMask::default() },
            ..ParseOptions::default()
        };
        set.add_filter_list(text.clone(), opts);
    }
    let mut engine = Engine::new_with_filter_set(set);
    let mut resources = scriptlets::resources();
    resources.extend(crate::redirects::resources());
    engine.use_resources(resources);
    engine
}

/// Движок + домены всплывающей рекламы из тех же списков.
fn build_all(lists: &[(String, bool)]) -> (Engine, HashSet<String>) {
    (build_engine(lists), popup_hosts(lists))
}

fn count_rules(lists: &[(String, bool)]) -> usize {
    lists
        .iter()
        .flat_map(|(l, _)| l.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('['))
        .count()
}

pub fn cache_dir() -> PathBuf {
    crate::data_dir().join("filters")
}

fn cache_name(url: &str) -> String {
    url.rsplit('/').next().unwrap_or("list.txt").replace(['+', '?', '&'], "_")
}

#[derive(Debug, Clone)]
pub enum FilterStatus {
    Loading,
    Loaded { rules: usize, from_cache: bool },
    Failed(String),
}

/// Загрузка списков: кеш → движок → (при необходимости) свежие списки → движок.
/// `force` — скачать заново, даже если кеш свежий.
pub async fn load_filters(
    blocker: AdBlocker,
    enabled: Vec<String>,
    force: bool,
    custom: String,
    notify: impl Fn(FilterStatus) + Send + Sync + 'static,
) {
    let dir = cache_dir();
    let selected: Vec<(&'static str, bool)> = FILTER_LISTS
        .iter()
        .filter(|l| enabled.iter().any(|e| e == l.id))
        .flat_map(|l| l.urls.iter().map(move |u| (*u, l.trusted)))
        .collect();

    // 1) кеш с диска
    let (cached, fresh) = {
        let dir = dir.clone();
        let selected = selected.clone();
        tokio::task::spawn_blocking(move || {
            let _ = std::fs::create_dir_all(&dir);
            let mut lists = Vec::new();
            let mut fresh = true;
            for (url, trusted) in selected {
                let path = dir.join(cache_name(url));
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        let age = std::fs::metadata(&path)
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| SystemTime::now().duration_since(t).ok())
                            .unwrap_or(CACHE_MAX_AGE);
                        fresh &= age < CACHE_MAX_AGE;
                        lists.push((text, trusted));
                    }
                    Err(_) => fresh = false,
                }
            }
            (lists, fresh)
        })
        .await
        .unwrap_or_default()
    };

    if !cached.is_empty() || selected.is_empty() {
        let mut lists = cached;
        lists.push((BUILTIN_RULES.to_string(), true));
        lists.push((custom.clone(), false));
        let rules = count_rules(&lists);
        if let Ok((engine, popups)) = tokio::task::spawn_blocking(move || build_all(&lists)).await {
            blocker.replace_engine(engine, popups);
            notify(FilterStatus::Loaded { rules, from_cache: true });
        }
    }
    if fresh && !force {
        return;
    }

    // 2) свежие списки параллельно
    notify(FilterStatus::Loading);
    let client = match reqwest::Client::builder()
        .user_agent("RustBrowser-FilterUpdater/0.3")
        .timeout(Duration::from_secs(60))
        .build()
    {
        Ok(c) => c,
        Err(e) => return notify(FilterStatus::Failed(e.to_string())),
    };

    let tasks: Vec<_> = selected
        .iter()
        .map(|&(url, trusted)| {
            let client = client.clone();
            let path = dir.join(cache_name(url));
            tokio::spawn(async move {
                let text = fetch_with_includes(&client, url).await?;
                let text = tokio::task::spawn_blocking(move || {
                    let _ = std::fs::write(&path, &text);
                    text
                })
                .await
                .unwrap_or_default();
                Ok::<(String, bool), reqwest::Error>((text, trusted))
            })
        })
        .collect();

    let mut lists = Vec::new();
    let mut last_error = None;
    for task in tasks {
        match task.await {
            Ok(Ok(list)) => lists.push(list),
            Ok(Err(e)) => last_error = Some(e.to_string()),
            Err(e) => last_error = Some(e.to_string()),
        }
    }
    if lists.is_empty() {
        return notify(FilterStatus::Failed(last_error.unwrap_or_else(|| "нет сети".into())));
    }
    lists.push((BUILTIN_RULES.to_string(), true));
    // Свои фильтры пользователя — без доверия (не могут включать trusted-скриптлеты).
    lists.push((custom, false));
    let rules = count_rules(&lists);
    if let Ok((engine, popups)) = tokio::task::spawn_blocking(move || build_all(&lists)).await {
        blocker.replace_engine(engine, popups);
        notify(FilterStatus::Loaded { rules, from_cache: false });
    }
}

/// Скачивает список и разворачивает директивы `!#include файл.txt` (uBO делит
/// свои списки на подфайлы). Подключаются только файлы из той же папки.
async fn fetch_with_includes(client: &reqwest::Client, url: &str) -> Result<String, reqwest::Error> {
    let mut text = client.get(url).send().await?.error_for_status()?.text().await?;
    let base = &url[..url.rfind('/').map_or(url.len(), |i| i + 1)];
    let includes: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("!#include "))
        .map(str::trim)
        .filter(|f| !f.contains("..") && !f.contains("://") && !f.is_empty())
        .map(|f| format!("{base}{f}"))
        .collect();
    for inc in includes {
        if let Ok(resp) = client.get(&inc).send().await.and_then(|r| r.error_for_status()) {
            if let Ok(sub) = resp.text().await {
                text.push('\n');
                text.push_str(&sub);
            }
        }
    }
    Ok(text)
}

pub fn sanitize_tokens(values: &[serde_json::Value], limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|s| !s.is_empty() && s.len() < 128)
        .filter(|s| seen.insert(s.to_string()))
        .take(limit)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_filters_reach_the_page() {
        let rules = "example.com##.feed-item:has(.ad-slot)\n\
                     example.com##.card:has-text(/Реклама|Sponsored/)\n\
                     example.com##.promo:upward(2)\n\
                     example.com##.tracker:remove()\n";
        let blocker = AdBlocker::new(true);
        let lists = [(rules.to_string(), true)];
        let (engine, popups) = build_all(&lists);
        blocker.replace_engine(engine, popups);
        let js = blocker.document_start_script("https://example.com/");
        assert!(js.contains(".feed-item:has(.ad-slot)"), "CSS :has() должен попасть в стили");
        assert!(js.contains("has-text") && js.contains("upward") && js.contains("remove"), "{js}");
        assert!(js.contains("const filters = ["), "исполнитель процедурных правил не подключён");
    }

    fn blocker_with(rules: &str, trusted: bool) -> AdBlocker {
        let blocker = AdBlocker::new(true);
        let (engine, popups) = build_all(&[(rules.to_string(), trusted)]);
        blocker.replace_engine(engine, popups);
        blocker
    }

    #[test]
    fn redirect_serves_stub_instead_of_ad_sdk() {
        let b = blocker_with(
            "||imasdk.googleapis.com/js/sdkloader/ima3.js$script,redirect=google-ima.js\n\
             ||ads.example/pixel.gif$image,redirect=1x1.gif\n\
             ||ads.example/x.js$script,redirect=noopjs\n",
            false,
        );
        match b.check("https://imasdk.googleapis.com/js/sdkloader/ima3.js", "https://video.site/", "script", "GET") {
            Verdict::Redirect { mime, body } => {
                assert_eq!(mime, "application/javascript");
                assert!(String::from_utf8_lossy(&body).contains("google.ima"));
            }
            _ => panic!("ожидалась заглушка google-ima.js"),
        }
        assert!(matches!(b.check("https://ads.example/pixel.gif", "https://site.example/", "image", "GET"), Verdict::Redirect { .. }));
        assert!(matches!(b.check("https://ads.example/x.js", "https://site.example/", "script", "GET"), Verdict::Redirect { .. }));
    }

    #[test]
    fn picked_element_rule_hides_on_site() {
        let b = blocker_with("example.com##p:nth-of-type(1)\n", false);
        let js = b.document_start_script("https://www.example.com/page?id=7");
        assert!(js.contains("p:nth-of-type(1)"), "{js}");
        assert!(b.document_start_script("https://other.org/").is_empty());
    }

    #[test]
    fn popups_removeparam_and_site_exceptions() {
        let b = blocker_with(
            "||popads.example^$popup\n||track.example^$popup,third-party\n||only.example^$popup,domain=a.com\n\
             $removeparam=utm_source\n$removeparam=fbclid\n||ads.example^\n",
            false,
        );
        assert!(b.is_ad_popup("https://popads.example/go?x=1", "https://site.example/"));
        assert!(b.is_ad_popup("https://sub.track.example/", "https://site.example/"));
        assert!(!b.is_ad_popup("https://only.example/", "https://site.example/"), "domain= правила не трогаем");
        assert!(!b.is_ad_popup("https://news.example/", "https://site.example/"));
        assert_eq!(
            b.clean_url("https://shop.example/item?id=5&utm_source=mail&fbclid=abc").as_deref(),
            Some("https://shop.example/item?id=5")
        );
        assert_eq!(b.clean_url("https://shop.example/item?id=5"), None);
        // Отключение на сайте: на нём реклама пропускается, на остальных — блокируется.
        assert!(b.should_block("https://ads.example/x", "https://news.example/", "script", "GET"));
        b.set_disabled_sites(&["news.example".to_string()]);
        assert!(!b.should_block("https://ads.example/x", "https://www.news.example/a", "script", "GET"));
        assert!(b.should_block("https://ads.example/x", "https://other.example/", "script", "GET"));
    }

    #[test]
    fn redirect_stubs_are_valid_javascript_and_media() {
        let dir = std::env::temp_dir().join("rb_stub_check");
        let _ = std::fs::create_dir_all(&dir);
        for (name, js) in crate::redirects::scripts_for_test() {
            let path = dir.join(format!("{name}.js"));
            std::fs::write(&path, js).unwrap();
            if let Ok(out) = std::process::Command::new("node").arg("--check").arg(&path).output() {
                assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
    }
}
