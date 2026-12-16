//! Настройки браузера: %LOCALAPPDATA%\RustBrowser\settings.json.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchEngine {
    /// DuckDuckGo без ИИ-функций (noai.duckduckgo.com).
    DuckDuckGo,
    /// Google, вкладка «Веб» — без ИИ-обзоров (udm=14).
    Google,
    Bing,
    Yandex,
    Brave,
    Startpage,
}

impl SearchEngine {
    pub fn query_url(self, encoded: &str) -> String {
        match self {
            Self::DuckDuckGo => format!("https://noai.duckduckgo.com/?q={encoded}"),
            Self::Google => format!("https://www.google.com/search?udm=14&q={encoded}"),
            Self::Bing => format!("https://www.bing.com/search?q={encoded}"),
            Self::Yandex => format!("https://yandex.ru/search/?text={encoded}"),
            Self::Brave => format!("https://search.brave.com/search?q={encoded}&summary=0"),
            Self::Startpage => format!("https://www.startpage.com/do/search?q={encoded}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    // ---- основные
    /// Домашняя страница: `rb://newtab` — своя стартовая страница.
    pub home_url: String,
    pub search_engine: SearchEngine,
    /// При запуске: restore — восстановить вкладки, home — домашняя страница.
    pub startup: String,

    // ---- приватность
    pub adblock: bool,
    pub filter_lists: Vec<String>,
    /// Версия набора списков: при её росте новые списки по умолчанию включаются и у старых настроек.
    #[serde(default)]
    pub lists_version: u32,
    /// Свои правила в синтаксисе uBlock Origin / Adblock Plus (в т.ч. от «Заблокировать элемент»).
    pub custom_filters: String,
    /// Сайты, на которых блокировка выключена.
    pub adblock_disabled_sites: Vec<String>,
    pub cookie_banners: bool,
    /// Не показывать, сколько рекламы заблокировано (щит без счётчика).
    pub hide_blocked_count: bool,
    pub force_https: bool,
    pub clear_on_exit: bool,
    /// Microsoft Defender SmartScreen: защита от фишинга и вредоносных загрузок.
    pub smartscreen: bool,
    /// Уровень защиты от слежки (как в Firefox): standard | strict | off.
    pub tracking_protection: String,
    /// Защита от цифровых отпечатков: canvas/WebGL/navigator.
    pub fingerprint_protection: bool,
    /// Сигналы Do Not Track и Global Privacy Control сайтам.
    pub send_dnt: bool,
    /// DNS-over-HTTPS: off | cloudflare | quad9 | google | adguard | custom.
    pub doh_provider: String,
    pub doh_custom_url: String,
    /// Постоянно разрешённые сайтам разрешения: "kind|origin".
    pub permission_allow: Vec<String>,

    // ---- пароли
    pub save_passwords: bool,
    pub autofill: bool,

    // ---- внешний вид
    /// dark | light | system | midnight | forest | sunset | ocean
    pub theme: String,
    pub accent: String,
    /// aurora | sunset | ocean | forest | mono | none | custom
    pub wallpaper: String,
    pub wallpaper_url: String,
    /// Своя картинка из папки на компьютере: имя файла в `wallpapers\` профиля.
    pub wallpaper_file: String,
    pub animations: bool,
    pub compact: bool,
    pub show_clock: bool,
    /// Тема для сайтов (prefers-color-scheme): auto | dark | light
    pub page_theme: String,

    // ---- память и производительность
    pub memory_saver: bool,
    pub discard_after_min: u32,
    /// balanced | saver | max | custom
    pub memory_profile: String,
    /// Максимум процессов отрисовки (0 — автоматически).
    pub renderer_limit: u32,
    pub low_end_mode: bool,
    pub disable_gpu: bool,
    /// Ограничение памяти JS на вкладку, МБ (0 — без ограничения).
    pub js_heap_mb: u32,
    pub process_per_site: bool,
    /// V8 `--optimize-for-size`: JS-движок экономит память ценой скорости.
    pub js_optimize_size: bool,

    // ---- YouTube Lite
    pub yt_lite: bool,
    /// hw — только кодеки с аппаратным декодированием (лучшее качество при минимуме памяти),
    /// h264 — всегда H.264 (до 1080p), auto — как решит YouTube.
    pub yt_codec: String,
    /// max | auto | 2160 | 1440 | 1080 | 720 | 480 | 360
    pub yt_max_quality: String,
    pub yt_no60fps: bool,
    pub yt_no_ambient: bool,
    pub yt_no_previews: bool,
    pub yt_hide_shorts: bool,
    /// Запоминать громкость и «без звука» YouTube между перезапусками.
    pub yt_remember_volume: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            home_url: "rb://newtab".into(),
            search_engine: SearchEngine::DuckDuckGo,
            startup: "restore".into(),
            adblock: true,
            filter_lists: crate::adblocker::default_lists(),
            lists_version: LISTS_VERSION,
            custom_filters: String::new(),
            adblock_disabled_sites: Vec::new(),
            cookie_banners: true,
            hide_blocked_count: false,
            force_https: true,
            clear_on_exit: false,
            smartscreen: true,
            tracking_protection: "standard".into(),
            fingerprint_protection: true,
            send_dnt: true,
            doh_provider: "off".into(),
            doh_custom_url: String::new(),
            permission_allow: Vec::new(),
            save_passwords: true,
            autofill: true,
            theme: "dark".into(),
            accent: "#7c6cff".into(),
            wallpaper: "aurora".into(),
            wallpaper_url: String::new(),
            wallpaper_file: String::new(),
            animations: true,
            compact: false,
            show_clock: true,
            page_theme: "auto".into(),
            memory_saver: true,
            discard_after_min: 10,
            memory_profile: "balanced".into(),
            renderer_limit: 0,
            low_end_mode: false,
            disable_gpu: false,
            js_heap_mb: 0,
            process_per_site: true,
            js_optimize_size: true,
            yt_lite: true,
            yt_codec: "hw".into(),
            yt_max_quality: "max".into(),
            yt_no60fps: false,
            yt_no_ambient: true,
            yt_no_previews: true,
            yt_hide_shorts: false,
            yt_remember_volume: true,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        crate::data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let mut s: Settings = std::fs::read(Self::path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        s.normalize();
        s
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(path, bytes);
        }
    }

    fn normalize(&mut self) {
        // Новые списки фильтров включаются и у тех, кто ставил браузер раньше.
        if self.lists_version < LISTS_VERSION {
            // В версии 3 добавлены списки AdGuard (базовый и русский).
            for id in ["peterlowe", "malware", "adguard_base", "adguard_ru"] {
                if !self.filter_lists.iter().any(|l| l == id) {
                    self.filter_lists.push(id.to_string());
                }
            }
            self.lists_version = LISTS_VERSION;
        }
        if self.custom_filters.len() > 200_000 {
            self.custom_filters.truncate(200_000);
        }
        self.adblock_disabled_sites.retain(|s| !s.trim().is_empty());
        self.adblock_disabled_sites.dedup();
        if !matches!(self.tracking_protection.as_str(), "standard" | "strict" | "off") {
            self.tracking_protection = "standard".into();
        }
        if !matches!(self.doh_provider.as_str(), "off" | "cloudflare" | "quad9" | "google" | "adguard" | "custom") {
            self.doh_provider = "off".into();
        }
        let doh = self.doh_custom_url.trim().to_string();
        self.doh_custom_url = if doh.len() <= 200 && doh.starts_with("https://") && !doh.contains([' ', '"', '\'', '\n', '\r']) {
            doh
        } else {
            String::new()
        };
        self.permission_allow.retain(|p| {
            let valid = p.len() < 400 && p.split_once('|').is_some_and(|(kind, origin)| {
                !kind.is_empty() && (origin.starts_with("https://") || origin.starts_with("http://")) && !origin.contains(['|', ' ', '\n', '\r'])
            });
            valid
        });
        self.permission_allow.dedup();
        self.permission_allow.truncate(500);
        self.discard_after_min = self.discard_after_min.clamp(1, 240);
        self.renderer_limit = self.renderer_limit.min(16);
        if self.js_heap_mb != 0 {
            self.js_heap_mb = self.js_heap_mb.clamp(256, 8192);
        }
        let h = self.home_url.trim();
        // Миграция с версии 0.2, где домашней страницей был DuckDuckGo.
        let h = if h == "https://duckduckgo.com/" { "" } else { h };
        self.home_url = if h.is_empty() || h == "rb://newtab" {
            "rb://newtab".into()
        } else if h.starts_with("https://") || h.starts_with("http://") || h.starts_with("rb://") {
            h.to_string()
        } else {
            format!("https://{h}")
        };
        if !is_hex_color(&self.accent) {
            self.accent = Settings::default().accent;
        }
        if !self.wallpaper_file.is_empty() && !crate::wallpaper::valid_name(&self.wallpaper_file) {
            self.wallpaper_file.clear();
        }
        // Профиль памяти задаёт набор параметров; custom — пользователь выставил сам.
        match self.memory_profile.as_str() {
            "balanced" => {
                self.renderer_limit = 0;
                self.low_end_mode = false;
                self.disable_gpu = false;
                self.js_heap_mb = 0;
                self.js_optimize_size = true;
                self.process_per_site = true;
            }
            "saver" => {
                self.memory_saver = true;
                self.renderer_limit = 4;
                self.low_end_mode = true;
                self.disable_gpu = false;
                self.js_heap_mb = 0;
                self.js_optimize_size = true;
                self.process_per_site = true;
                self.discard_after_min = self.discard_after_min.min(5);
            }
            "max" => {
                self.memory_saver = true;
                self.renderer_limit = 2;
                self.low_end_mode = true;
                self.disable_gpu = true;
                self.js_heap_mb = 1024;
                self.js_optimize_size = true;
                self.process_per_site = true;
                self.discard_after_min = self.discard_after_min.min(2);
            }
            _ => self.memory_profile = "custom".into(),
        }
    }

    /// Частичное обновление из JSON (из страницы настроек).
    pub fn apply_patch(&mut self, patch: &Value) {
        let mut current = serde_json::to_value(&*self).unwrap_or_default();
        if let (Some(cur), Some(p)) = (current.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                if cur.contains_key(k) {
                    cur.insert(k.clone(), v.clone());
                }
            }
        }
        if let Ok(mut updated) = serde_json::from_value::<Settings>(current) {
            updated.normalize();
            *self = updated;
        }
    }

    /// Аргументы процесса WebView2. Применяются только при запуске (нужен перезапуск).
    pub fn browser_args(&self) -> String {
        // Фичи, которые только тратят память/сеть: «запасной» renderer, подсказки
        // оптимизации, Media Router (Cast) и т.п. Первые три — значения wry по умолчанию.
        let mut disabled = vec![
            "msWebOOUI",
            "msPdfOOUI",
            "SpareRendererForSitePerProcess",
            "OptimizationHints",
            "MediaRouter",
            "DialMediaRouteProvider",
            "msEdgeTranslate",
        ];
        if self.low_end_mode {
            disabled.push("BackForwardCache");
        }
        // SmartScreen (wry выключает его по умолчанию) — включён, если пользователь не отказался.
        if !self.smartscreen {
            disabled.push("msSmartScreenProtection");
        }
        let mut args = vec![format!("--disable-features={}", disabled.join(","))];
        if self.process_per_site {
            args.push("--process-per-site".into());
        }
        if self.renderer_limit > 0 {
            args.push(format!("--renderer-process-limit={}", self.renderer_limit));
        }
        if self.low_end_mode {
            args.push("--enable-low-end-device-mode".into());
            args.push("--disable-background-networking".into());
        }
        if self.disable_gpu {
            args.push("--disable-gpu".into());
        }
        let mut js = Vec::new();
        if self.js_optimize_size {
            js.push("--optimize-for-size".to_string());
        }
        if self.js_heap_mb > 0 {
            js.push(format!("--max-old-space-size={}", self.js_heap_mb));
        }
        if !js.is_empty() {
            args.push(format!("--js-flags=\"{}\"", js.join(" ")));
        }
        // DNS-over-HTTPS: Chromium включает DoH фичей и шаблоном DoH-сервера.
        if let Some(url) = self.doh_url() {
            // Chromium ждёт URI-шаблон с подстановкой запроса `{?dns}`.
            let template = if url.contains("{?dns}") { url } else { format!("{url}{{?dns}}") };
            args.push("--enable-features=DnsOverHttps".into());
            args.push(format!("--dns-over-https-templates={template}"));
        }
        args.join(" ")
    }

    /// Адрес DoH-сервера для аргументов движка (None — DoH выключен).
    pub fn doh_url(&self) -> Option<String> {
        match self.doh_provider.as_str() {
            "cloudflare" => Some("https://cloudflare-dns.com/dns-query".into()),
            "quad9" => Some("https://dns.quad9.net/dns-query".into()),
            "google" => Some("https://dns.google/dns-query".into()),
            "adguard" => Some("https://dns.adguard-dns.com/dns-query".into()),
            "custom" if self.doh_custom_url.starts_with("https://") && !self.doh_custom_url.contains(' ') => {
                Some(self.doh_custom_url.clone())
            }
            _ => None,
        }
    }

    /// Уровень защиты от цифровых отпечатков для content.js: "off" | "standard" | "strict".
    pub fn fp_level(&self) -> &'static str {
        if self.tracking_protection == "off" || !self.fingerprint_protection {
            "off"
        } else if self.tracking_protection == "strict" {
            "strict"
        } else {
            "standard"
        }
    }

    /// Передавать ли сайтам DNT/GPC.
    pub fn dnt_active(&self) -> bool {
        self.send_dnt && self.tracking_protection != "off"
    }

    /// Скрипт YouTube Lite с текущими настройками (пустой, если режим выключен).
    pub fn youtube_lite_script(&self) -> String {
        if !self.yt_lite {
            return String::new();
        }
        let cfg = json!({
            "codec": self.yt_codec,
            "maxQuality": self.yt_max_quality,
            "no60fps": self.yt_no60fps,
            "noAmbient": self.yt_no_ambient,
            "noPreviews": self.yt_no_previews,
            "hideShorts": self.yt_hide_shorts,
            "rememberVolume": self.yt_remember_volume,
        });
        format!("{{ const cfg = {cfg};\n{}\n}}", include_str!("../assets/youtube_lite.js"))
    }

    /// Тёмная ли итоговая тема интерфейса.
    #[allow(dead_code)]
    pub fn is_dark(&self, os_dark: bool) -> bool {
        match self.theme.as_str() {
            "light" => false,
            "system" => os_dark,
            _ => true,
        }
    }

    /// CSS-переменные темы для всех внутренних страниц.
    #[allow(dead_code)]
    pub fn theme_vars(&self, os_dark: bool) -> Value {
        // (bg, bg2, bg3, fg, dim, border)
        let p = match self.theme.as_str() {
            "light" => ["#eef1f7", "#ffffff", "#e1e6f0", "#111420", "#5b6378", "#d3d9e6"],
            "system" if !os_dark => ["#eef1f7", "#ffffff", "#e1e6f0", "#111420", "#5b6378", "#d3d9e6"],
            "midnight" => ["#0a0e22", "#121838", "#1e2652", "#e9ecfb", "#8d95c4", "#28305e"],
            "forest" => ["#0c1511", "#13221b", "#1e352a", "#e3f3e9", "#8ba899", "#264538"],
            "sunset" => ["#1a1016", "#281720", "#3f2432", "#fdeef2", "#bf939f", "#4c2c3d"],
            "ocean" => ["#08141f", "#0f2130", "#183549", "#e2f3fc", "#84a6bd", "#1e4157"],
            _ => ["#0e1016", "#171a24", "#242938", "#f1f3fb", "#9aa2b8", "#2d3347"],
        };
        let wallpaper = match self.wallpaper.as_str() {
            "aurora" => "radial-gradient(1200px 600px at 10% 10%, #4f46e566, transparent 60%), radial-gradient(900px 600px at 90% 20%, #06b6d455, transparent 60%), radial-gradient(900px 700px at 50% 100%, #a855f744, transparent 60%)".to_string(),
            "sunset" => "radial-gradient(1000px 600px at 20% 0%, #f9731666, transparent 60%), radial-gradient(1000px 700px at 90% 90%, #db277755, transparent 60%)".to_string(),
            "ocean" => "radial-gradient(1000px 700px at 0% 100%, #0ea5e966, transparent 60%), radial-gradient(900px 600px at 100% 0%, #14b8a655, transparent 60%)".to_string(),
            "forest" => "radial-gradient(1000px 700px at 10% 90%, #22c55e55, transparent 60%), radial-gradient(900px 600px at 90% 10%, #84cc1644, transparent 60%)".to_string(),
            "mono" => format!("radial-gradient(1200px 700px at 50% 0%, {}33, transparent 65%)", self.accent),
            "custom" if {
                let u = self.wallpaper_url.trim();
                u.starts_with("https://") || u.starts_with("data:image/")
            } => {
                format!("center / cover no-repeat url({})", serde_json::to_string(self.wallpaper_url.trim()).unwrap_or_default())
            }
            "custom" if !self.wallpaper_file.is_empty() => match crate::wallpaper::url() {
                Some(url) => format!("center / cover no-repeat url(\"{url}\")"),
                None => "none".to_string(),
            },
            _ => "none".to_string(),
        };
        json!({
            "bg": p[0], "bg2": p[1], "bg3": p[2], "fg": p[3], "dim": p[4], "border": p[5],
            "accent": self.accent,
            "dark": self.is_dark(os_dark),
            "wallpaper": wallpaper,
            "animations": self.animations,
            "compact": self.compact,
            "showClock": self.show_clock,
        })
    }

    /// Высота панели инструментов (логические пиксели).
    pub fn toolbar_height(&self) -> f64 {
        if self.compact { 72.0 } else { 82.0 }
    }
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Текущая версия набора списков фильтров (см. `Settings::lists_version`).
pub const LISTS_VERSION: u32 = 3;

/// Оставляет в аргументах движка только известные безопасные флаги.
///
/// Безопасность: аргументы для WebView2 читаются из файла `instances\<pid>` (и переменной
/// RB_BROWSER_ARGS). Без проверки туда можно было бы подложить, например,
/// `--remote-debugging-port` (полный удалённый доступ к браузеру: cookie, пароли на страницах)
/// или `--renderer-cmd-prefix=` (запуск чужой программы).
pub fn sanitize_browser_args(args: &str, allow_debug: bool) -> String {
    const ALLOWED: &[&str] = &[
        "--disable-features=",
        "--process-per-site",
        "--renderer-process-limit=",
        "--enable-low-end-device-mode",
        "--disable-background-networking",
        "--disable-gpu",
        "--js-flags=",
        "--enable-features=DnsOverHttps",
        "--dns-over-https-templates=",
    ];
    let mut out = Vec::new();
    // Разбиение по пробелам с учётом кавычек: --js-flags="--a --b"
    let (mut cur, mut quoted) = (String::new(), false);
    for c in args.chars().chain(std::iter::once(' ')) {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    out.into_iter()
        .filter(|a| {
            let ok = ALLOWED.iter().any(|p| if p.ends_with('=') { a.starts_with(p) } else { a == p });
            let js_ok = !a.starts_with("--js-flags=")
                || a.trim_start_matches("--js-flags=").trim_matches('"').split(' ').all(|f| {
                    f == "--optimize-for-size" || f.starts_with("--max-old-space-size=")
                });
            let doh_ok = !a.starts_with("--dns-over-https-templates=") || {
                let u = a.trim_start_matches("--dns-over-https-templates=");
                u.starts_with("https://")
                    && u.len() <= 210
                    && u.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\'))
            };
            (ok && js_ok && doh_ok) || (allow_debug && a.starts_with("--remote-debugging-port="))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Флаг, который читают обработчики навигации вкладок (они живут в замыканиях WebView).
#[derive(Clone, Default)]
pub struct SharedFlag(Arc<AtomicBool>);

impl SharedFlag {
    pub fn new(v: bool) -> Self {
        Self(Arc::new(AtomicBool::new(v)))
    }
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    pub fn set(&self, v: bool) {
        self.0.store(v, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_profiles() {
        let mut s = Settings::default();
        assert!(!s.browser_args().contains("--disable-gpu"));
        s.apply_patch(&json!({ "memoryProfile": "max" }));
        let args = s.browser_args();
        assert!(args.contains("--renderer-process-limit=2"));
        assert!(args.contains("--disable-gpu"));
        assert!(args.contains("--enable-low-end-device-mode"));
        assert!(args.contains("--js-flags=\"--optimize-for-size --max-old-space-size=1024\""));
        s.apply_patch(&json!({ "memoryProfile": "custom", "disableGpu": false }));
        assert!(!s.browser_args().contains("--disable-gpu"));
        // Собственные аргументы проходят проверку без потерь.
        assert_eq!(sanitize_browser_args(&s.browser_args(), false), s.browser_args());
        // SmartScreen включён по умолчанию.
        assert!(!Settings::default().browser_args().contains("msSmartScreenProtection"));
    }

    #[test]
    fn security_defaults_and_doh() {
        let mut s = Settings::default();
        assert_eq!(s.fp_level(), "standard");
        assert!(s.dnt_active());
        assert!(s.doh_url().is_none());
        s.apply_patch(&json!({ "trackingProtection": "strict" }));
        assert_eq!(s.fp_level(), "strict");
        s.apply_patch(&json!({ "trackingProtection": "off" }));
        assert_eq!(s.fp_level(), "off");
        assert!(!s.dnt_active());
        s.apply_patch(&json!({ "trackingProtection": "standard", "dohProvider": "cloudflare" }));
        let args = s.browser_args();
        assert!(args.contains("--enable-features=DnsOverHttps"));
        assert!(args.contains("--dns-over-https-templates=https://cloudflare-dns.com/dns-query{?dns}"));
        assert_eq!(sanitize_browser_args(&args, false), args);
        // Свой DoH-сервер принимается только по https.
        s.apply_patch(&json!({ "dohProvider": "custom", "dohCustomUrl": "http://evil.example/dns" }));
        assert!(s.doh_url().is_none());
        s.apply_patch(&json!({ "dohCustomUrl": "https://dns.example/dns-query" }));
        assert_eq!(s.doh_url().as_deref(), Some("https://dns.example/dns-query"));
        assert_eq!(sanitize_browser_args(&s.browser_args(), false), s.browser_args());
        // Посторонний шаблон DoH из RB_BROWSER_ARGS не проходит.
        assert_eq!(sanitize_browser_args("--dns-over-https-templates=http://evil/dns", false), "");
        // Разрешения сайтов: мусор отбрасывается.
        s.apply_patch(&json!({ "permissionAllow": ["camera|https://meet.example", "bad", "mic|javascript:alert(1)"] }));
        assert_eq!(s.permission_allow, vec!["camera|https://meet.example".to_string()]);
    }

    #[test]
    fn custom_wallpaper_file_is_validated() {
        let mut s = Settings::default();
        s.apply_patch(&json!({ "wallpaper": "custom", "wallpaperFile": "../../secret.png" }));
        assert!(s.wallpaper_file.is_empty());
        s.apply_patch(&json!({ "wallpaper": "custom", "wallpaperFile": "custom-0123456789abcdef.png" }));
        assert_eq!(s.wallpaper_file, "custom-0123456789abcdef.png");
        assert_eq!(s.theme_vars(true)["wallpaper"], "none");
        s.apply_patch(&json!({ "wallpaperFile": "", "wallpaperUrl": "https://example.com/a.jpg" }));
        assert!(s.theme_vars(true)["wallpaper"].as_str().unwrap().contains("https://example.com/a.jpg"));
        s.apply_patch(&json!({ "wallpaperUrl": "javascript:alert(1)" }));
        assert_eq!(s.theme_vars(true)["wallpaper"], "none");
    }

    #[test]
    fn injected_engine_args_are_dropped() {
        let evil = r#"--process-per-site --remote-debugging-port=9222 --renderer-cmd-prefix="calc.exe" --no-sandbox --js-flags="--allow-natives-syntax" --disable-gpu"#;
        assert_eq!(sanitize_browser_args(evil, false), "--process-per-site --disable-gpu");
        assert!(sanitize_browser_args(evil, true).contains("--remote-debugging-port=9222"));
    }
}
