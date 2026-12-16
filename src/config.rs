//! BrowserConfig — единый конфиг браузера (12 разделов), serde camelCase + defaults.
//! Файл: `%LOCALAPPDATA%\RustBrowser\config.json`. Строки в `Arc<str>`: снимок
//! конфига (`Arc<BrowserConfig>`) и патчи страницы настроек не копируют строки.
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, RwLock}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const CONFIG_VERSION: u16 = 1;
pub const DEFAULT_ACCENT: &str = "#7c6cff";
pub const DEFAULT_FEED_URL: &str = "https://flickerdos.github.io/rust-browser/latest.json";

fn a(s: &str) -> Arc<str> { Arc::from(s) }
fn cap(s: &str, n: usize) -> &str { s.char_indices().nth(n).map(|(i, _)| &s[..i]).unwrap_or(s) }
fn is_hex(s: &str) -> bool { s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) }
fn slug(s: &str, n: usize) -> String { s.trim().to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(n).collect() }
fn clean_list(items: &[Arc<str>], max_items: usize, max_len: usize) -> Vec<Arc<str>> {
    let mut out: Vec<Arc<str>> = Vec::new();
    for item in items {
        let t = cap(item.trim(), max_len);
        if t.is_empty() || out.iter().any(|x| x.as_ref() == t) { continue; }
        out.push(a(t));
        if out.len() == max_items { break; }
    }
    out
}

// ---------------------------------------------------------------- перечисления
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum SyncProvider { #[default] None, WebDav, Custom }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum StartupAction { NewTab, #[default] RestoreSession, OpenUrls }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum NewTabBackground { #[default] Wallpaper, CustomFile, Solid, Glass }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum TrackingLevel { Off, #[default] Standard, Strict, Custom }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum WebRtcPolicy { Disabled, #[default] ProxyOnly, PublicAndPrivate }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum DohProvider { #[default] Off, Cloudflare, Quad9, Google, Adguard, Custom }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum ThemeMode { #[default] Dark, Light, System, Midnight, Forest, Sunset, Ocean, Custom }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum BackdropMode { #[default] Wallpaper, Mica, Acrylic, None }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum TabLayout { #[default] Top, Bottom, Left, Right }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum FontChoice { #[default] System, Inter, JetBrainsMono, Monospace }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "camelCase")]
pub enum ToolbarButton { Back, Forward, Reload, Home, Shield, Passwords, Downloads, History, Menu }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum MemoryProfile { #[default] Balanced, Saver, Max, Custom }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum LinkOpenMode { #[default] NewTab, BackgroundTab, SameTab }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum UiLanguage { #[default] Ru, En, System }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum AssistantProvider { #[default] Local, Ollama, OpenAiCompatible, Anthropic }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum SitePolicy { #[default] Ask, Allow, Block }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] #[serde(rename_all = "camelCase")]
pub enum UpdateChannel { #[default] Stable, Beta }

// ---------------------------------------------------------------- разделы
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfileEntry { pub id: Arc<str>, pub name: Arc<str>, pub color: Arc<str>, pub isolated: bool }
impl Default for ProfileEntry { fn default() -> Self { Self { id: a("default"), name: a("Основной"), color: a(DEFAULT_ACCENT), isolated: false } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncConfig { pub enabled: bool, pub provider: SyncProvider, pub endpoint: Arc<str>, pub interval_min: u16, pub bookmarks: bool, pub history: bool, pub passwords: bool, pub settings: bool }
impl Default for SyncConfig {
    fn default() -> Self { Self { enabled: false, provider: SyncProvider::None, endpoint: a(""), interval_min: 30, bookmarks: true, history: true, passwords: false, settings: true } }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfileConfig { pub active: Arc<str>, pub profiles: Vec<ProfileEntry>, pub sync: SyncConfig }
impl Default for ProfileConfig {
    fn default() -> Self { Self { active: a("default"), profiles: vec![ProfileEntry::default()], sync: SyncConfig::default() } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NewTabConfig { pub search: bool, pub shortcuts: bool, pub shortcut_columns: u8, pub clock: bool, pub stats: bool, pub background: NewTabBackground }
impl Default for NewTabConfig {
    fn default() -> Self { Self { search: true, shortcuts: true, shortcut_columns: 4, clock: true, stats: true, background: NewTabBackground::Wallpaper } }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StartupConfig { pub on_start: StartupAction, pub startup_urls: Vec<Arc<str>>, pub home_url: Arc<str>, pub newtab: NewTabConfig }
impl Default for StartupConfig {
    fn default() -> Self { Self { on_start: StartupAction::RestoreSession, startup_urls: Vec::new(), home_url: a("rb://newtab"), newtab: NewTabConfig::default() } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchEngineEntry { pub id: Arc<str>, pub name: Arc<str>, pub template: Arc<str>, pub suggest_url: Arc<str>, pub keyword: Arc<str>, pub builtin: bool, pub enabled: bool }
impl Default for SearchEngineEntry {
    fn default() -> Self { Self { id: a(""), name: a(""), template: a(""), suggest_url: a(""), keyword: a(""), builtin: false, enabled: true } }
}
pub fn default_engines() -> Vec<SearchEngineEntry> {
    [
        ("duckduckgo", "DuckDuckGo", "https://noai.duckduckgo.com/?q={q}", "https://duckduckgo.com/ac/?q={q}&type=list", "!d"),
        ("google", "Google", "https://www.google.com/search?udm=14&q={q}", "https://suggestqueries.google.com/complete/search?client=firefox&q={q}", "!g"),
        ("bing", "Bing", "https://www.bing.com/search?q={q}", "https://api.bing.com/osjson.aspx?query={q}", "!b"),
        ("yandex", "Яндекс", "https://yandex.ru/search/?text={q}", "https://suggest.yandex.ru/suggest-ff.cgi?part={q}", "!y"),
        ("brave", "Brave", "https://search.brave.com/search?q={q}&summary=0", "https://search.brave.com/api/suggest?q={q}", "!br"),
        ("startpage", "Startpage", "https://www.startpage.com/do/search?q={q}", "https://www.startpage.com/do/suggest?q={q}", "!s"),
    ].into_iter().map(|(id, name, template, suggest_url, keyword)| SearchEngineEntry { id: a(id), name: a(name), template: a(template), suggest_url: a(suggest_url), keyword: a(keyword), builtin: true, enabled: true }).collect()
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchConfig { pub default_engine: Arc<str>, pub engines: Vec<SearchEngineEntry>, pub suggestions: bool, pub suggest_count: u8 }
impl Default for SearchConfig {
    fn default() -> Self { Self { default_engine: a("duckduckgo"), engines: default_engines(), suggestions: true, suggest_count: 6 } }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ClearOnExit { pub cookies: bool, pub cache: bool, pub history: bool, pub downloads: bool }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DohConfig { pub provider: DohProvider, pub custom_url: Arc<str> }
impl Default for DohConfig { fn default() -> Self { Self { provider: DohProvider::Off, custom_url: a("") } } }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrivacyConfig {
    pub tracking_protection: TrackingLevel, pub adblock: bool, pub filter_lists: Vec<Arc<str>>, pub cookie_banners: bool, pub hide_blocked_count: bool,
    pub https_only: bool, pub https_exceptions: Vec<Arc<str>>, pub clear_on_exit: ClearOnExit, pub webrtc: WebRtcPolicy, pub fingerprint_protection: bool,
    pub send_dnt: bool, pub doh: DohConfig, pub strip_tracking_params: bool, pub smartscreen: bool,
}
impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            tracking_protection: TrackingLevel::Standard, adblock: true,
            filter_lists: ["ublock", "easylist", "easyprivacy", "ru", "adguard_base", "adguard_ru", "cookies", "peterlowe", "malware"].into_iter().map(a).collect(),
            cookie_banners: true, hide_blocked_count: false, https_only: true, https_exceptions: Vec::new(), clear_on_exit: ClearOnExit::default(),
            webrtc: WebRtcPolicy::ProxyOnly, fingerprint_protection: true, send_dnt: true, doh: DohConfig::default(), strip_tracking_params: true, smartscreen: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PasswordGenConfig { pub length: u8, pub symbols: bool, pub digits: bool, pub uppercase: bool }
impl Default for PasswordGenConfig { fn default() -> Self { Self { length: 20, symbols: true, digits: true, uppercase: true } } }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PasswordsConfig { pub enabled: bool, pub autofill: bool, pub autofill_addresses: bool, pub save_prompt: bool, pub auto_lock_min: u16, pub generator: PasswordGenConfig }
impl Default for PasswordsConfig {
    fn default() -> Self { Self { enabled: true, autofill: true, autofill_addresses: false, save_prompt: true, auto_lock_min: 15, generator: PasswordGenConfig::default() } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GlassConfig { pub enabled: bool, pub backdrop: BackdropMode, pub blur_radius: u8, pub opacity: u8, pub saturation: u8, pub highlight: u8, pub corner_radius: u8, pub border_alpha: u8 }
impl Default for GlassConfig {
    fn default() -> Self { Self { enabled: true, backdrop: BackdropMode::Wallpaper, blur_radius: 22, opacity: 62, saturation: 140, highlight: 55, corner_radius: 14, border_alpha: 12 } }
}
impl GlassConfig {
    /// Нативная подложка DWM: страницы обязаны быть прозрачными (with_transparent(true)).
    pub fn native_backdrop(&self) -> bool { self.enabled && matches!(self.backdrop, BackdropMode::Mica | BackdropMode::Acrylic) }
    /// CSS-переменные стекла; ползунки blur/opacity/saturation/highlight применяются на лету.
    pub fn css(&self) -> String {
        if !self.enabled {
            return "--glass-blur:0px;--glass-sat:100%;--glass-fill:var(--bg2);--glass-alpha:100%;--glass-hl:0;--glass-radius:10px;--glass-border:var(--border)".into();
        }
        format!("--glass-blur:{}px;--glass-sat:{}%;--glass-alpha:{}%;--glass-hl:{};--glass-radius:{}px;--glass-border:rgba(255,255,255,{:.2})",
            self.blur_radius, self.saturation, self.opacity, self.highlight, self.corner_radius, f32::from(self.border_alpha) / 100.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceConfig {
    pub theme: ThemeMode, pub accent: Arc<str>, pub glass: GlassConfig, pub tabs: TabLayout, pub compact: bool, pub animations: bool,
    pub font: FontChoice, pub font_size: u8, pub ui_scale: u8, pub toolbar_buttons: Vec<ToolbarButton>, pub custom_theme: Arc<str>, pub custom_css: Arc<str>,
    pub wallpaper_url: Arc<str>, pub wallpaper_file: Arc<str>,
}
impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark, accent: a(DEFAULT_ACCENT), glass: GlassConfig::default(), tabs: TabLayout::Top, compact: false, animations: true,
            font: FontChoice::System, font_size: 13, ui_scale: 100,
            toolbar_buttons: vec![ToolbarButton::Back, ToolbarButton::Forward, ToolbarButton::Reload, ToolbarButton::Home, ToolbarButton::Shield, ToolbarButton::Downloads, ToolbarButton::Menu],
            custom_theme: a(""), custom_css: a(""), wallpaper_url: a(""), wallpaper_file: a(""),
        }
    }
}
impl AppearanceConfig {
    pub fn is_dark(&self, os_dark: bool) -> bool { match self.theme { ThemeMode::Light => false, ThemeMode::System => os_dark, _ => true } }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DownloadsConfig { pub default_dir: Arc<str>, pub ask_where_to_save: bool, pub auto_clear_days: u16, pub open_when_done: bool }
impl Default for DownloadsConfig { fn default() -> Self { Self { default_dir: a(""), ask_where_to_save: false, auto_clear_days: 0, open_when_done: false } } }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TabSleepConfig { pub enabled: bool, pub after_min: u16, pub exclude_pinned: bool, pub exclude_audio: bool, pub exclude_forms: bool }
impl Default for TabSleepConfig { fn default() -> Self { Self { enabled: true, after_min: 10, exclude_pinned: true, exclude_audio: true, exclude_forms: true } } }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TabsConfig {
    pub open_links: LinkOpenMode, pub new_tab_after_current: bool, pub tab_sleep: TabSleepConfig, pub smooth_scroll: bool, pub pip: bool,
    pub memory_profile: MemoryProfile, pub renderer_limit: u8, pub low_end_mode: bool, pub disable_gpu: bool, pub js_heap_mb: u16,
    pub process_per_site: bool, pub js_optimize_size: bool,
}
impl Default for TabsConfig {
    fn default() -> Self {
        Self {
            open_links: LinkOpenMode::NewTab, new_tab_after_current: true, tab_sleep: TabSleepConfig::default(), smooth_scroll: true, pip: true,
            memory_profile: MemoryProfile::Balanced, renderer_limit: 0, low_end_mode: false, disable_gpu: false, js_heap_mb: 0, process_per_site: true, js_optimize_size: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AccessibilityConfig { pub language: UiLanguage, pub font_scale: u8, pub spellcheck: bool, pub keyboard_nav: bool, pub reduce_motion: bool, pub high_contrast: bool }
impl Default for AccessibilityConfig {
    fn default() -> Self { Self { language: UiLanguage::Ru, font_scale: 100, spellcheck: true, keyboard_nav: true, reduce_motion: false, high_contrast: false } }
}

pub const DEFAULT_LAB_FLAGS: &[(&str, bool)] = &[
    ("vertical-tabs", true), ("tab-groups", false), ("split-view", false), ("reading-mode", false), ("page-translate", false), ("yt-lite", true), ("custom-theme-json", true),
];
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AssistantConfig { pub enabled: bool, pub provider: AssistantProvider, pub endpoint: Arc<str>, pub model: Arc<str>, pub api_key_id: Arc<str>, pub local_only: bool }
impl Default for AssistantConfig {
    fn default() -> Self { Self { enabled: false, provider: AssistantProvider::Local, endpoint: a(""), model: a(""), api_key_id: a(""), local_only: true } }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabsConfig { pub assistant: AssistantConfig, pub flags: BTreeMap<Arc<str>, bool> }
impl Default for LabsConfig {
    fn default() -> Self { Self { assistant: AssistantConfig::default(), flags: DEFAULT_LAB_FLAGS.iter().map(|(id, on)| (a(id), *on)).collect() } }
}
impl LabsConfig {
    /// Проверка флага без перезапуска: cfg.labs.flag("split-view").
    #[allow(dead_code)]
    pub fn flag(&self, id: &str) -> bool { self.flags.get(id).copied().unwrap_or(false) }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PermissionDefaults { pub camera: SitePolicy, pub microphone: SitePolicy, pub location: SitePolicy, pub notifications: SitePolicy, pub clipboard: SitePolicy }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PermissionsConfig { pub defaults: PermissionDefaults, pub allowed: Vec<Arc<str>>, pub blocked: Vec<Arc<str>> }
impl Default for PermissionsConfig {
    fn default() -> Self { Self { defaults: PermissionDefaults::default(), allowed: Vec::new(), blocked: Vec::new() } }
}
fn clean_permissions(items: &[Arc<str>]) -> Vec<Arc<str>> {
    const KINDS: [&str; 5] = ["camera", "microphone", "location", "notifications", "clipboard"];
    let mut out: Vec<Arc<str>> = Vec::new();
    for item in items {
        let valid = item.len() < 400 && item.split_once('|').is_some_and(|(kind, origin)| {
            KINDS.contains(&kind) && (origin.starts_with("https://") || origin.starts_with("http://")) && !origin.contains(['|', ' ', '\n', '\r'])
        });
        if valid && !out.contains(item) { out.push(item.clone()); if out.len() == 500 { break; } }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateConfig { pub auto_check: bool, pub channel: UpdateChannel, pub feed_url: Arc<str>, pub auto_download: bool }
impl Default for UpdateConfig {
    fn default() -> Self { Self { auto_check: true, channel: UpdateChannel::Stable, feed_url: a(DEFAULT_FEED_URL), auto_download: false } }
}

// ---------------------------------------------------------------- корень
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrowserConfig {
    pub version: u16, pub profile: ProfileConfig, pub startup: StartupConfig, pub search: SearchConfig, pub privacy: PrivacyConfig,
    pub passwords: PasswordsConfig, pub appearance: AppearanceConfig, pub downloads: DownloadsConfig, pub tabs: TabsConfig,
    pub accessibility: AccessibilityConfig, pub labs: LabsConfig, pub permissions: PermissionsConfig, pub updates: UpdateConfig,
}
impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION, profile: ProfileConfig::default(), startup: StartupConfig::default(), search: SearchConfig::default(),
            privacy: PrivacyConfig::default(), passwords: PasswordsConfig::default(), appearance: AppearanceConfig::default(),
            downloads: DownloadsConfig::default(), tabs: TabsConfig::default(), accessibility: AccessibilityConfig::default(),
            labs: LabsConfig::default(), permissions: PermissionsConfig::default(), updates: UpdateConfig::default(),
        }
    }
}

/// Рекурсивное слияние: меняются только ключи, уже присутствующие в базе (иначе патч с мусором не пройдёт).
fn merge_known(base: &mut Value, patch: &Value) {
    if let (Value::Object(b), Value::Object(p)) = (base, patch) {
        for (k, v) in p {
            if let Some(slot) = b.get_mut(k) {
                if slot.is_object() && v.is_object() { merge_known(slot, v); } else { *slot = v.clone(); }
            }
        }
    }
}

impl BrowserConfig {
    /// Патч страницы настроек: неизвестные ключи игнорируются, тип проверяет serde, затем normalize().
    pub fn apply_patch(&mut self, patch: &Value) -> bool {
        if !patch.is_object() { return false; }
        let Ok(mut cur) = serde_json::to_value(&*self) else { return false };
        merge_known(&mut cur, patch);
        let Ok(mut next) = serde_json::from_value::<Self>(cur) else { return false };
        next.normalize();
        *self = next;
        true
    }

    /// Приводит поля в допустимые диапазоны, чистит строки, списки и пресеты памяти.
    pub fn normalize(&mut self) {
        self.version = CONFIG_VERSION;
        // профиль
        let mut profiles: Vec<ProfileEntry> = Vec::new();
        for p in self.profile.profiles.drain(..).take(12) {
            let id = slug(&p.id, 32);
            if id.is_empty() || profiles.iter().any(|x| x.id.as_ref() == id.as_str()) { continue; }
            let name = cap(p.name.trim(), 40);
            let name: Arc<str> = if name.is_empty() { a(&id) } else { a(name) };
            let color = if is_hex(&p.color) { p.color } else { a(DEFAULT_ACCENT) };
            profiles.push(ProfileEntry { id: a(&id), name, color, isolated: p.isolated });
        }
        if profiles.is_empty() { profiles.push(ProfileEntry::default()); }
        if !profiles.iter().any(|p| p.id == self.profile.active) { self.profile.active = profiles[0].id.clone(); }
        self.profile.profiles = profiles;
        self.profile.sync.interval_min = self.profile.sync.interval_min.clamp(5, 1440);
        if self.profile.sync.provider == SyncProvider::None { self.profile.sync.enabled = false; }
        let ep = cap(self.profile.sync.endpoint.trim(), 300);
        self.profile.sync.endpoint = if ep.starts_with("https://") { a(ep) } else { a("") };

        // запуск
        self.startup.startup_urls = clean_list(&self.startup.startup_urls, 20, 2048).into_iter().filter(|u| u.starts_with("https://") || u.starts_with("http://")).collect();
        let h = self.startup.home_url.trim();
        self.startup.home_url = if h.is_empty() || h == "rb://newtab" { a("rb://newtab") }
            else if h.starts_with("https://") || h.starts_with("http://") || h.starts_with("rb://") { a(cap(h, 2048)) }
            else { a(&format!("https://{}", cap(h, 2040))) };
        self.startup.newtab.shortcut_columns = self.startup.newtab.shortcut_columns.clamp(2, 8);

        // поиск
        let mut engines: Vec<SearchEngineEntry> = Vec::new();
        for e in self.search.engines.drain(..).take(24) {
            let id = slug(&e.id, 24);
            let name = cap(e.name.trim(), 60);
            let tpl = e.template.trim();
            if id.is_empty() || name.is_empty() || engines.iter().any(|x| x.id.as_ref() == id.as_str()) { continue; }
            if !(tpl.starts_with("https://") && tpl.contains("{q}")) || tpl.len() > 500 { continue; }
            let sug = e.suggest_url.trim();
            let sug = if sug.starts_with("https://") && sug.contains("{q}") && sug.len() <= 500 { sug } else { "" };
            let kw: String = e.keyword.trim().to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '!' | '-' | '_')).take(12).collect();
            engines.push(SearchEngineEntry { id: a(&id), name: a(name), template: a(tpl), suggest_url: a(sug), keyword: a(&kw), builtin: e.builtin, enabled: e.enabled });
        }
        if !engines.iter().any(|e| e.enabled) { for e in &mut engines { e.enabled = true; } }
        if engines.is_empty() { engines = default_engines(); }
        if !engines.iter().any(|e| e.enabled && e.id == self.search.default_engine) {
            self.search.default_engine = engines.iter().find(|e| e.enabled).map(|e| e.id.clone()).unwrap_or_else(|| a("duckduckgo"));
        }
        self.search.engines = engines;
        self.search.suggest_count = self.search.suggest_count.clamp(1, 10);

        // приватность
        self.privacy.filter_lists = clean_list(&self.privacy.filter_lists, 64, 64).into_iter().filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).collect();
        self.privacy.https_exceptions = clean_list(&self.privacy.https_exceptions, 200, 255).into_iter().filter(|h| !h.contains('/') && !h.contains(' ') && h.contains('.')).collect();
        let doh = cap(self.privacy.doh.custom_url.trim(), 200);
        self.privacy.doh.custom_url = if doh.starts_with("https://") && !doh.bytes().any(|b| b <= b' ' || b == b'"' || b == b'\\') { a(doh) } else { a("") };

        // пароли
        self.passwords.auto_lock_min = self.passwords.auto_lock_min.clamp(1, 240);
        self.passwords.generator.length = self.passwords.generator.length.clamp(8, 64);
        if !self.passwords.generator.digits && !self.passwords.generator.uppercase { self.passwords.generator.digits = true; }

        // внешний вид
        if !is_hex(&self.appearance.accent) { self.appearance.accent = a(DEFAULT_ACCENT); }
        let g = &mut self.appearance.glass;
        g.blur_radius = g.blur_radius.min(48);
        g.opacity = g.opacity.clamp(30, 100);
        g.saturation = g.saturation.clamp(100, 200);
        g.highlight = g.highlight.min(100);
        g.corner_radius = g.corner_radius.clamp(8, 24);
        g.border_alpha = g.border_alpha.min(30);
        self.appearance.font_size = self.appearance.font_size.clamp(11, 18);
        self.appearance.ui_scale = self.appearance.ui_scale.clamp(80, 150);
        let mut btns: Vec<ToolbarButton> = Vec::new();
        for b in self.appearance.toolbar_buttons.drain(..).take(12) { if !btns.contains(&b) { btns.push(b); } }
        if btns.is_empty() { btns = AppearanceConfig::default().toolbar_buttons; }
        self.appearance.toolbar_buttons = btns;
        let theme = cap(self.appearance.custom_theme.trim(), 8192);
        self.appearance.custom_theme = a(theme);
        let css = cap(self.appearance.custom_css.trim(), 16384);
        self.appearance.custom_css = a(css);
        let wf = cap(self.appearance.wallpaper_file.trim(), 128);
        self.appearance.wallpaper_file = if crate::wallpaper::valid_name(&wf) { a(&wf) } else { a("") };
        let wu = cap(self.appearance.wallpaper_url.trim(), 2048);
        self.appearance.wallpaper_url = if safe_wallpaper_url(&wu) { a(wu) } else { a("") };

        // загрузки и вкладки
        self.downloads.default_dir = a(cap(self.downloads.default_dir.trim(), 260));
        self.downloads.auto_clear_days = self.downloads.auto_clear_days.min(365);
        self.tabs.tab_sleep.after_min = self.tabs.tab_sleep.after_min.clamp(1, 240);
        self.tabs.renderer_limit = self.tabs.renderer_limit.min(16);
        if self.tabs.js_heap_mb != 0 { self.tabs.js_heap_mb = self.tabs.js_heap_mb.clamp(256, 8192); }
        match self.tabs.memory_profile {
            MemoryProfile::Balanced => {
                self.tabs.renderer_limit = 0; self.tabs.low_end_mode = false; self.tabs.disable_gpu = false;
                self.tabs.js_heap_mb = 0; self.tabs.js_optimize_size = true; self.tabs.process_per_site = true;
            }
            MemoryProfile::Saver => {
                self.tabs.tab_sleep.enabled = true; self.tabs.tab_sleep.after_min = self.tabs.tab_sleep.after_min.min(5);
                self.tabs.renderer_limit = 4; self.tabs.low_end_mode = true; self.tabs.disable_gpu = false;
                self.tabs.js_heap_mb = 0; self.tabs.js_optimize_size = true; self.tabs.process_per_site = true;
            }
            MemoryProfile::Max => {
                self.tabs.tab_sleep.enabled = true; self.tabs.tab_sleep.after_min = self.tabs.tab_sleep.after_min.min(2);
                self.tabs.renderer_limit = 2; self.tabs.low_end_mode = true; self.tabs.disable_gpu = true;
                self.tabs.js_heap_mb = 1024; self.tabs.js_optimize_size = true; self.tabs.process_per_site = true;
            }
            MemoryProfile::Custom => {}
        }

        // доступность, лаборатория, разрешения, обновления
        self.accessibility.font_scale = self.accessibility.font_scale.clamp(80, 200);
        let mut flags: BTreeMap<Arc<str>, bool> = BTreeMap::new();
        for (id, on) in &self.labs.flags {
            let key = slug(id, 40);
            if !key.is_empty() && flags.len() < 64 { flags.insert(a(&key), *on); }
        }
        for (id, on) in DEFAULT_LAB_FLAGS { flags.entry(a(id)).or_insert(*on); }
        self.labs.flags = flags;
        let assistant = &mut self.labs.assistant;
        let ep = cap(assistant.endpoint.trim(), 300);
        let local_http = ep.starts_with("http://127.0.0.1") || ep.starts_with("http://localhost");
        assistant.endpoint = if ep.starts_with("https://") || local_http { a(ep) } else { a("") };
        assistant.model = a(cap(assistant.model.trim(), 80));
        assistant.api_key_id = a(&slug(&assistant.api_key_id, 64));
        self.permissions.allowed = clean_permissions(&self.permissions.allowed);
        self.permissions.blocked = clean_permissions(&self.permissions.blocked);
        let feed = cap(self.updates.feed_url.trim(), 300);
        self.updates.feed_url = if feed.starts_with("https://") { a(feed) } else { a(DEFAULT_FEED_URL) };
    }
    /// CSS-переменные, палитра и glass-параметры для инъекции в страницы.
    /// Собирается один раз на изменение конфига (не на кадр); отдаётся в JS через `window.__theme(t)`.
    pub fn theme_vars(&self, os_dark: bool) -> Value {
        let ap = &self.appearance;
        let dark = ap.is_dark(os_dark);
        let [mut bg, mut bg2, mut bg3, mut fg, mut dim, mut border] = palette(ap.theme, os_dark).map(a);
        let mut wallpaper = wallpaper_css(ap.theme, &ap.accent);
        if ap.theme == ThemeMode::Custom {
            if let Ok(c) = serde_json::from_str::<CustomTheme>(&ap.custom_theme) {
                let pick = |hex: &Option<Arc<str>>, fallback: &Arc<str>| -> Arc<str> { match hex { Some(v) if is_hex(v) => v.clone(), _ => fallback.clone() } };
                bg = pick(&c.bg, &bg); bg2 = pick(&c.bg2, &bg2); bg3 = pick(&c.bg3, &bg3);
                fg = pick(&c.fg, &fg); dim = pick(&c.dim, &dim); border = pick(&c.border, &border);
                if let Some(w) = &c.wallpaper { if !w.is_empty() && safe_css_value(w) { wallpaper = w.clone(); } }
            }
        }
        let native = ap.glass.native_backdrop();
        // Своя картинка (файл из профиля или https-ссылка) перекрывает тематический фон.
        let custom_wall = if !self.appearance.wallpaper_url.trim().is_empty() && safe_wallpaper_url(self.appearance.wallpaper_url.trim()) {
            Some(format!("center/cover no-repeat url({})", serde_json::to_string(self.appearance.wallpaper_url.trim()).unwrap_or_default()))
        } else if !self.appearance.wallpaper_file.is_empty() {
            crate::wallpaper::url().map(|u| format!("center/cover no-repeat url(\"{u}\")"))
        } else {
            None
        };
        let wallpaper = match self.startup.newtab.background {
            NewTabBackground::Solid | NewTabBackground::Glass => a("none"),
            NewTabBackground::CustomFile => a(custom_wall.as_deref().unwrap_or("url('/wallpaper')")),
            NewTabBackground::Wallpaper => a(custom_wall.as_deref().unwrap_or(&wallpaper)),
        };
        let font = match ap.font {
            FontChoice::System => "'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif",
            FontChoice::Inter => "'Inter', 'Segoe UI', system-ui, sans-serif",
            FontChoice::JetBrainsMono => "'JetBrains Mono', Consolas, monospace",
            FontChoice::Monospace => "Consolas, 'Cascadia Mono', monospace",
        };
        let css = format!("--bg:{};--bg2:{};--bg3:{};--fg:{};--dim:{};--border:{};--accent:{};--wallpaper:{};{};--font:{};--font-size:{}px;--ui-scale:{:.2};--page-bg:{}",
            bg, bg2, bg3, fg, dim, border, ap.accent, wallpaper, ap.glass.css(), font, ap.font_size, f32::from(ap.ui_scale) / 100.0, if native { "transparent" } else { bg.as_ref() });
        json!({
            "bg": bg, "bg2": bg2, "bg3": bg3, "fg": fg, "dim": dim, "border": border, "accent": ap.accent, "wallpaper": wallpaper,
            "dark": dark, "animations": ap.animations && !self.accessibility.reduce_motion, "compact": ap.compact,
            "nativeBackdrop": native, "glass": ap.glass, "css": css, "customCss": ap.custom_css,
        })
    }
}

fn palette(theme: ThemeMode, os_dark: bool) -> [&'static str; 6] {
    match theme {
        ThemeMode::Light => ["#eef1f7", "#ffffff", "#e1e6f0", "#111420", "#5b6378", "#d3d9e6"],
        ThemeMode::System if !os_dark => ["#eef1f7", "#ffffff", "#e1e6f0", "#111420", "#5b6378", "#d3d9e6"],
        ThemeMode::Midnight => ["#0a0e22", "#121838", "#1e2652", "#e9ecfb", "#8d95c4", "#28305e"],
        ThemeMode::Forest => ["#0c1511", "#13221b", "#1e352a", "#e3f3e9", "#8ba899", "#264538"],
        ThemeMode::Sunset => ["#1a1016", "#281720", "#3f2432", "#fdeef2", "#bf939f", "#4c2c3d"],
        ThemeMode::Ocean => ["#08141f", "#0f2130", "#183549", "#e2f3fc", "#84a6bd", "#1e4157"],
        _ => ["#0e1016", "#171a24", "#242938", "#f1f3fb", "#9aa2b8", "#2d3347"],
    }
}
fn wallpaper_css(theme: ThemeMode, accent: &str) -> Arc<str> {
    let w = match theme {
        ThemeMode::Light => "radial-gradient(1100px 600px at 12% 8%, #c7d2fe99, transparent 60%), radial-gradient(900px 600px at 92% 18%, #fbcfe899, transparent 60%), radial-gradient(900px 700px at 50% 100%, #bfdbfe99, transparent 60%)".to_string(),
        ThemeMode::Midnight => "radial-gradient(1100px 600px at 10% 10%, #4338ca66, transparent 60%), radial-gradient(900px 600px at 90% 20%, #0ea5e955, transparent 60%), radial-gradient(900px 700px at 50% 100%, #7c3aed55, transparent 60%)".to_string(),
        ThemeMode::Forest => "radial-gradient(1100px 600px at 15% 10%, #10b98155, transparent 60%), radial-gradient(900px 600px at 90% 25%, #14b8a655, transparent 60%), radial-gradient(900px 700px at 45% 100%, #84cc1644, transparent 60%)".to_string(),
        ThemeMode::Sunset => "radial-gradient(1100px 600px at 12% 10%, #f9731666, transparent 60%), radial-gradient(900px 600px at 88% 20%, #ec489955, transparent 60%), radial-gradient(900px 700px at 50% 100%, #8b5cf655, transparent 60%)".to_string(),
        ThemeMode::Ocean => "radial-gradient(1100px 600px at 15% 10%, #0ea5e955, transparent 60%), radial-gradient(900px 600px at 88% 22%, #06b6d455, transparent 60%), radial-gradient(900px 700px at 50% 100%, #2563eb66, transparent 60%)".to_string(),
        ThemeMode::Custom => format!("radial-gradient(1100px 600px at 12% 8%, {accent}55, transparent 60%), radial-gradient(900px 600px at 90% 20%, {accent}33, transparent 60%), radial-gradient(900px 700px at 50% 100%, #00000055, transparent 60%)"),
        _ => "radial-gradient(1100px 600px at 12% 8%, #6d5cff55, transparent 60%), radial-gradient(900px 600px at 90% 18%, #22d3ee40, transparent 60%), radial-gradient(900px 700px at 50% 100%, #a855f744, transparent 60%)".to_string(),
    };
    a(&w)
}
fn safe_wallpaper_url(v: &str) -> bool {
    v.starts_with("https://") && v.len() <= 2048
        && v.bytes().all(|b| b > 0x20 && !matches!(b, b'"' | b'\'' | b'\\' | b'(' | b')' | b';' | b'{' | b'}' | b'<' | b'>'))
}
fn safe_css_value(v: &str) -> bool {
    v.len() <= 512 && v.chars().all(|c| !matches!(c, ';' | '{' | '}' | '<' | '>' | '"' | '\'' | '\\')) && !v.to_ascii_lowercase().contains("url(")
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CustomTheme { bg: Option<Arc<str>>, bg2: Option<Arc<str>>, bg3: Option<Arc<str>>, fg: Option<Arc<str>>, dim: Option<Arc<str>>, border: Option<Arc<str>>, wallpaper: Option<Arc<str>> }

// ---------------------------------------------------------------- хранилище
/// Один снимок конфига на процесс: чтение — клон Arc, запись — под RwLock.
pub struct ConfigStore { path: PathBuf, current: RwLock<Arc<BrowserConfig>> }
impl ConfigStore {
    pub fn load(path: PathBuf) -> Arc<Self> {
        let mut cfg: BrowserConfig = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        cfg.normalize();
        Arc::new(Self { path, current: RwLock::new(Arc::new(cfg)) })
    }
    pub fn snapshot(&self) -> Arc<BrowserConfig> { self.current.read().map(|g| g.clone()).unwrap_or_else(|e| e.into_inner().clone()) }
    /// Патч из UI: применяет и подменяет снимок. None — патч битый/неверного типа, текущий конфиг не тронут.
    pub fn apply_patch(&self, patch: &Value) -> Option<Arc<BrowserConfig>> {
        let mut next = (*self.snapshot()).clone();
        if !next.apply_patch(patch) { return None; }
        let next = Arc::new(next);
        if let Ok(mut g) = self.current.write() { *g = next.clone(); }
        Some(next)
    }
    /// Атомарная запись: tmp + rename, чтобы обрыв не оставил полфайла.
    pub fn save(&self, cfg: &BrowserConfig) -> bool {
        let Some(dir) = self.path.parent() else { return false };
        if std::fs::create_dir_all(dir).is_err() { return false; }
        let tmp = self.path.with_extension("json.tmp");
        let Ok(bytes) = serde_json::to_vec(cfg) else { return false };
        if std::fs::write(&tmp, bytes).is_err() { return false; }
        std::fs::rename(&tmp, &self.path).is_ok()
    }
    #[allow(dead_code)]
    pub fn path(&self) -> &Path { &self.path }
}


