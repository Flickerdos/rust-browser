//! Окно браузера: вкладки, панель, меню, внутренние страницы и экономия памяти.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopProxy,
    platform::windows::WindowExtWindows,
    window::{Fullscreen, Theme as WinTheme, Window},
};
use tokio::sync::mpsc::UnboundedSender;
use wry::{
    BackgroundThrottlingPolicy, MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Rect, Theme, WebContext,
    WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
    dpi::{LogicalPosition, LogicalSize as WryLogicalSize},
};

use crate::{
    adblocker::{AdBlocker, FilterStatus},
    config::{BrowserConfig, ConfigStore},
    downloads::{Downloads, Snapshot as DownloadSnapshot},
    passwords::{SaveCheck, Vault, origin_of},
    settings::{Settings, SharedFlag},
    storage::{Library, Site},
    ui,
    webview2::{self as wv2, ClearKind, ScriptSlot},
};

/// Как долго скрытая вкладка должна простоять, прежде чем её «заморозить».
const SUSPEND_AFTER: Duration = Duration::from_secs(30);
const ZOOM_STEPS: &[f64] = &[0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
const MENU_W: f64 = 300.0;
const MENU_H: f64 = 702.0;
const DL_W: f64 = 348.0;
const DL_H: f64 = 430.0;

/// Откуда пришло IPC-сообщение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Toolbar,
    Menu,
    /// Всплывающее окно «Сохранить пароль?».
    Popup,
    /// Панель загрузок справа под панелью инструментов.
    Downloads,
    Tab(u32),
}

#[derive(Debug)]
pub enum UserEvent {
    Ipc { source: Source, page: String, body: String },
    TitleChanged { tab: u32, title: String },
    PageLoad { tab: u32, url: String, finished: bool },
    /// Начало перехода: самое время зарегистрировать скриптлеты для нового сайта.
    NavStarting { tab: u32, url: String },
    Navigate { tab: u32, url: String },
    OpenInNewTab { tab: u32, url: String },
    Blocked { tab: u32 },
    Fullscreen { tab: u32, on: bool },
    /// Настоящее нажатие горячей клавиши во вкладке (от движка, не от страницы).
    Shortcut { tab: u32, key: &'static str },
    /// Сайт просит разрешение (камера, микрофон, геолокация…).
    PermissionRequested { tab: u32, id: u32, origin: String, kind: String },
    /// Ошибка сертификата: показать предупреждение вместо подключения.
    CertError { tab: u32, id: u32, url: String, origin: String, error: String },
    /// Выбор своей картинки для фона завершён (имя файла в профиле или текст ошибки).
    WallpaperPicked(Result<String, String>),
    /// Снимок состояния загрузки из WebView2.
    Download(DownloadSnapshot),
    Filters(FilterStatus),
    Tick,
}

/// Команды фоновому потоку (загрузка фильтров).
pub enum FilterCmd {
    Reload { lists: Vec<String>, force: bool, custom: String },
}

/// Параметры, которые фиксируются при запуске процесса.
pub struct Launch {
    pub private: bool,
    /// Аргументы движка WebView2, с которыми он реально запущен.
    pub browser_args: String,
    pub profile_dir: PathBuf,
    /// Восстанавливать вкладки прошлого сеанса (нет для «Нового окна» и приватного).
    pub restore_session: bool,
    /// Адреса из командной строки (браузер открыт по ссылке).
    pub open_urls: Vec<String>,
}

/// Логин, отправленный на сайте и ожидающий решения «Сохранить?».
struct PendingPassword {
    origin: String,
    username: String,
    password: String,
}

/// Запрос разрешения, ожидающий ответа пользователя во всплывающем окне.
struct PendingPerm {
    id: u32,
    tab: u32,
    origin: String,
    kind: String,
}

/// Предупреждение о неверном сертификате в вкладке (отложенный переход).
struct CertPending {
    id: u32,
}

struct Tab {
    id: u32,
    /// `None` — вкладка выгружена из памяти (или закреплённая ещё не открывалась).
    webview: Option<WebView>,
    title: String,
    url: String,
    favicon: String,
    loading: bool,
    blocked: u64,
    last_active: Instant,
    pinned: bool,
    zoom: f64,
    script: ScriptSlot,
    /// WebView переведён в MemoryUsageLevel::Low.
    low_mem: bool,
    /// WebView сейчас показан (set_visible(true)).
    shown: bool,
}

pub struct Browser {
    window: Window,
    web_context: WebContext,
    launch: Launch,
    toolbar: WebView,
    menu: Option<WebView>,
    menu_closed_at: Instant,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u32,
    proxy: EventLoopProxy<UserEvent>,
    blocker: AdBlocker,
    filters: UnboundedSender<FilterCmd>,
    settings: Settings,
    config_store: Arc<ConfigStore>,
    config: Arc<BrowserConfig>,
    library: Library,
    force_https: SharedFlag,
    total_blocked: u64,
    filter_status: String,
    element_fullscreen: bool,
    window_fullscreen: bool,
    state_dirty: bool,
    /// Когда окно потеряло фокус (None — окно активно).
    unfocused_since: Option<Instant>,
    /// Активная вкладка сейчас в режиме MemoryUsageLevel::Low.
    trimmed: bool,
    minimized: bool,
    vault: Vault,
    /// Всплывающее окно «Сохранить пароль?».
    popup: Option<WebView>,
    pending_pw: Option<PendingPassword>,
    popup_data: Value,
    /// Время последнего «перетаскивания» окна — два подряд считаются двойным щелчком.
    last_drag: Instant,
    /// Вкладки с формой входа, для которых есть сохранённые пароли: вкладка → сайт.
    pw_forms: std::collections::HashMap<u32, String>,
    /// Счётчик сообщений от страниц: вкладка → (начало секунды, сколько пришло).
    page_msgs: std::collections::HashMap<u32, (Instant, u32)>,
    /// Когда сайты открывали новые вкладки (защита от «засыпания» вкладками).
    site_tab_opens: std::collections::VecDeque<Instant>,
    /// Идёт выбор элемента для блокировки: (вкладка, одноразовый ключ).
    picker: Option<(u32, String)>,
    /// Фильтры уже загружались хотя бы раз (до этого страницы открываются без блокировки).
    filters_ready: bool,
    /// Вкладки, чья страница начала загружаться до готовности фильтров.
    stale_tabs: std::collections::HashSet<u32>,
    /// Введённые, но ещё не отправленные логины по вкладкам: (сайт, логин, пароль, когда).
    pw_drafts: std::collections::HashMap<u32, (String, String, String, Instant)>,
    /// Постоянные разрешения сайтов ("kind|origin") — общий набор с обработчиком WebView2.
    perm_allow: Arc<RwLock<HashSet<String>>>,
    /// Слать ли DNT/GPC заголовки (читается сетевым фильтром вкладок).
    dnt_flag: SharedFlag,
    /// Открытый запрос разрешения.
    pending_perm: Option<PendingPerm>,
    /// Вкладки с предупреждением о сертификате: id вкладки → отложенный переход.
    certs: HashMap<u32, CertPending>,
    /// Системный диалог выбора картинки для фона уже открыт.
    wallpaper_picking: bool,
    /// История и текущие загрузки.
    downloads: Downloads,
    /// Открытая панель загрузок.
    downloads_panel: Option<WebView>,
}

/// Через сколько после потери фокуса окна «поджать» память активной вкладки.
const TRIM_AFTER_UNFOCUS: Duration = Duration::from_secs(60);

fn hex_rgba(hex: &str) -> (u8, u8, u8, u8) {
    let p = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    (p(1), p(3), p(5), 255)
}

/// Старые якоря страницы настроек → разделы нового 12-раздельного UI.
fn settings_section(section: &str) -> &str {
    match section {
        "memory" => "tabs",
        "general" => "startup",
        "adblock" => "privacy",
        other => other,
    }
}

impl Browser {
    pub fn new(
        window: Window,
        proxy: EventLoopProxy<UserEvent>,
        blocker: AdBlocker,
        filters: UnboundedSender<FilterCmd>,
        settings: Settings,
        config_store: Arc<ConfigStore>,
        launch: Launch,
    ) -> wry::Result<Self> {
        let config = config_store.snapshot();
        let mut web_context = WebContext::new(Some(launch.profile_dir.clone()));
        let library = Library::load(launch.private);
        let downloads = if launch.private {
            Downloads::ephemeral()
        } else {
            Downloads::load(crate::data_dir().join("downloads.json"))
        };

        let toolbar = {
            let proxy = proxy.clone();
            let bounds = Self::toolbar_rect(&window, settings.toolbar_height());
            Self::builder(&mut web_context, &launch, &settings, &config, &window)
                .with_url(ui::internal_url("toolbar"))
                .with_bounds(bounds)
                .with_ipc_handler(move |req| {
                    let _ = proxy.send_event(UserEvent::Ipc {
                        source: Source::Toolbar,
                        page: req.uri().to_string(),
                        body: req.into_body(),
                    });
                })
                .build_as_child(&window)?
        };

        let perm_allow = Arc::new(RwLock::new(settings.permission_allow.iter().cloned().collect()));
        let mut b = Self {
            window,
            web_context,
            launch,
            toolbar,
            menu: None,
            menu_closed_at: Instant::now() - Duration::from_secs(10),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            proxy,
            blocker,
            filters,
            force_https: SharedFlag::new(settings.force_https),
            dnt_flag: SharedFlag::new(settings.dnt_active()),
            settings,
            config_store,
            config,
            library,
            total_blocked: 0,
            filter_status: "встроенные правила".into(),
            element_fullscreen: false,
            window_fullscreen: false,
            state_dirty: true,
            unfocused_since: None,
            trimmed: false,
            minimized: false,
            vault: Vault::load(false),
            popup: None,
            pending_pw: None,
            popup_data: Value::Null,
            last_drag: Instant::now() - Duration::from_secs(10),
            pw_forms: Default::default(),
            page_msgs: Default::default(),
            site_tab_opens: Default::default(),
            picker: None,
            filters_ready: false,
            stale_tabs: Default::default(),
            pw_drafts: Default::default(),
            perm_allow,
            pending_perm: None,
            certs: HashMap::new(),
            wallpaper_picking: false,
            downloads,
            downloads_panel: None,
        };
        b.apply_window_theme();
        // Сеансовые cookie прошлого запуска — до того, как вкладки начнут грузиться.
        if b.keeps_session() {
            let restored = b.load_session_cookies();
            if restored > 0 {
                eprintln!("восстановлено сеансовых cookie: {restored}");
            }
        }

        // Закреплённые вкладки восстанавливаются «спящими» — память не тратится, пока их не откроют.
        for site in b.library.pinned.clone() {
            let id = b.alloc_id();
            b.tabs.push(Tab {
                id,
                webview: None,
                title: site.title,
                url: site.url,
                favicon: site.favicon,
                loading: false,
                blocked: 0,
                last_active: Instant::now(),
                pinned: true,
                zoom: 1.0,
                script: ScriptSlot::default(),
                low_mem: false,
                shown: false,
            });
        }
        // Вкладки прошлого сеанса тоже восстанавливаются «спящими»: загружается только активная.
        let mut restored = 0;
        if b.launch.restore_session && b.settings.startup == "restore" && !b.launch.private {
            for site in b.library.session.clone() {
                let id = b.alloc_id();
                b.tabs.push(Tab {
                    id,
                    webview: None,
                    title: site.title,
                    url: site.url,
                    favicon: site.favicon,
                    loading: false,
                    blocked: 0,
                    last_active: Instant::now(),
                    pinned: false,
                    zoom: 1.0,
                    script: ScriptSlot::default(),
                    low_mem: false,
                    shown: false,
                });
                restored += 1;
            }
        }
        let urls = std::mem::take(&mut b.launch.open_urls);
        if !urls.is_empty() {
            b.active = b.tabs.len().saturating_sub(1);
            for url in urls {
                b.open_tab(&url);
            }
        } else if restored > 0 {
            let pinned = b.pinned_count();
            let i = (pinned + b.library.session_active).min(b.tabs.len() - 1);
            b.activate(i);
        } else {
            let home = b.home_url();
            b.active = b.tabs.len().saturating_sub(1);
            b.open_tab(&home);
        }
        Ok(b)
    }

    /// Общий билдер: один профиль, одинаковые аргументы движка, протокол rb://, тема.
    fn builder<'a>(ctx: &'a mut WebContext, launch: &Launch, s: &Settings, cfg: &BrowserConfig, window: &Window) -> WebViewBuilder<'a> {
        let os_dark = window.theme() == WinTheme::Dark;
        let bg = cfg.theme_vars(os_dark)["bg"].as_str().unwrap_or("#1c1b22").to_string();
        let page_theme = match s.page_theme.as_str() {
            "dark" => Theme::Dark,
            "light" => Theme::Light,
            _ => Theme::Auto,
        };
        WebViewBuilder::new_with_web_context(ctx)
            .with_additional_browser_args(&launch.browser_args)
            .with_https_scheme(true)
            .with_theme(page_theme)
            .with_transparent(true)
            .with_background_color(hex_rgba(&bg))
            .with_incognito(launch.private)
            .with_custom_protocol("rb".into(), |_id, req| ui::serve(req))
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn home_url(&self) -> String {
        let h = &self.settings.home_url;
        match h.strip_prefix("rb://") {
            Some(page) => ui::internal_url(page),
            None => h.clone(),
        }
    }

    fn os_dark(&self) -> bool {
        self.window.theme() == WinTheme::Dark
    }

    fn theme_js(&self) -> String {
        format!("window.__theme && window.__theme({})", self.config.theme_vars(self.os_dark()))
    }

    fn apply_window_theme(&self) {
        let dark = self.config.appearance.is_dark(self.os_dark());
        self.window.set_theme(Some(if dark { WinTheme::Dark } else { WinTheme::Light }));
        crate::glass::apply(self.window.hwnd(), &self.config.appearance.glass, dark);
    }

    // ================================================================ вкладки

    fn build_tab_webview(&mut self, id: u32, url: &str) -> Option<WebView> {
        let bounds = self.content_rect();
        let proxy = self.proxy.clone();
        let force_https = self.force_https.clone();
        let cleaner = self.blocker.clone();
        let script = ui::content_script(&self.settings);
        let throttling = if self.settings.memory_saver {
            BackgroundThrottlingPolicy::Suspend
        } else {
            BackgroundThrottlingPolicy::Throttle
        };

        let built = Self::builder(&mut self.web_context, &self.launch, &self.settings, &self.config, &self.window)
            .with_url(url)
            .with_bounds(bounds)
            .with_visible(false)
            .with_devtools(true)
            .with_hotkeys_zoom(true)
            .with_autoplay(true)
            .with_background_throttling(throttling)
            .with_initialization_script(script)
            .with_ipc_handler({
                let proxy = proxy.clone();
                move |req| {
                    let _ = proxy.send_event(UserEvent::Ipc {
                        source: Source::Tab(id),
                        page: req.uri().to_string(),
                        body: req.into_body(),
                    });
                }
            })
            .with_document_title_changed_handler({
                let proxy = proxy.clone();
                move |title| {
                    let _ = proxy.send_event(UserEvent::TitleChanged { tab: id, title });
                }
            })
            .with_on_page_load_handler({
                let proxy = proxy.clone();
                move |event, url| {
                    let finished = matches!(event, PageLoadEvent::Finished);
                    let _ = proxy.send_event(UserEvent::PageLoad { tab: id, url, finished });
                }
            })
            .with_navigation_handler({
                let proxy = proxy.clone();
                move |url| {
                    if force_https.get() {
                        if let Some(secure) = ui::https_upgrade(&url) {
                            let _ = proxy.send_event(UserEvent::Navigate { tab: id, url: secure });
                            return false;
                        }
                    }
                    // `$removeparam`: убрать из адреса следящие параметры (utm_*, fbclid, gclid…).
                    if let Some(clean) = cleaner.clean_url(&url) {
                        let _ = proxy.send_event(UserEvent::Navigate { tab: id, url: clean });
                        return false;
                    }
                    let _ = proxy.send_event(UserEvent::NavStarting { tab: id, url });
                    true
                }
            })
            .with_new_window_req_handler({
                let proxy = proxy.clone();
                move |url, _features| {
                    let _ = proxy.send_event(UserEvent::OpenInNewTab { tab: id, url });
                    NewWindowResponse::Deny
                }
            })
            .build_as_child(&self.window);

        let webview = match built {
            Ok(w) => w,
            Err(e) => {
                eprintln!("не удалось создать вкладку: {e}");
                return None;
            }
        };

        {
            let proxy = proxy.clone();
            if let Err(e) = wv2::install_request_filter(&webview, self.blocker.clone(), self.dnt_flag.clone(), move || {
                let _ = proxy.send_event(UserEvent::Blocked { tab: id });
            }) {
                eprintln!("[adblock] сетевой фильтр не подключён: {e}");
            }
        }
        {
            let proxy = proxy.clone();
            let _ = wv2::on_fullscreen_changed(&webview, move |on| {
                let _ = proxy.send_event(UserEvent::Fullscreen { tab: id, on });
            });
        }
        {
            let proxy = proxy.clone();
            let _ = wv2::on_accelerator(&webview, move |key| {
                let _ = proxy.send_event(UserEvent::Shortcut { tab: id, key });
            });
        }
        wv2::set_smartscreen(&webview, self.settings.smartscreen);
        // Пароли ведёт собственный менеджер (passwords.rs) — встроенное сохранение WebView2
        // выключаем, иначе будет два предложения «Сохранить пароль». Автозаполнение адресов оставляем.
        wv2::configure_autofill(&webview, false, self.settings.autofill);
        // Как в Firefox: сайт не получит камеру/микрофон/геолокацию без согласия пользователя.
        {
            let proxy = proxy.clone();
            let allow = self.perm_allow.clone();
            if let Err(e) = wv2::on_permission_requested(&webview, allow, move |pid, origin, kind| {
                let _ = proxy.send_event(UserEvent::PermissionRequested {
                    tab: id,
                    id: pid,
                    origin,
                    kind: kind.to_string(),
                });
            }) {
                eprintln!("[security] обработчик разрешений не подключён: {e}");
            }
        }
        // Неверный сертификат — предупреждение вместо молчаливого подключения.
        {
            let proxy = proxy.clone();
            if let Err(e) = wv2::on_certificate_error(&webview, move |pid, url, origin, error| {
                let _ = proxy.send_event(UserEvent::CertError { tab: id, id: pid, url, origin, error });
            }) {
                eprintln!("[security] обработчик сертификатов не подключён: {e}");
            }
        }
        // Загрузки: своё окно WebView2 не показываем, прогресс идёт в панель браузера.
        {
            let proxy = proxy.clone();
            if let Err(e) = wv2::on_download_starting(&webview, move |snap| {
                let _ = proxy.send_event(UserEvent::Download(snap));
            }) {
                eprintln!("[downloads] обработчик загрузок не подключён: {e}");
            }
        }
        Some(webview)
    }

    fn open_tab(&mut self, url: &str) {
        // Новая WebView-вкладка создаётся поверх соседних дочерних окон и перекрыла бы панель.
        self.close_downloads_panel();
        let id = self.alloc_id();
        let url = if self.settings.force_https { ui::force_https_url(url) } else { url.to_string() };
        let webview = self.build_tab_webview(id, &url);
        // Новая вкладка открывается справа от текущей (но после закреплённых).
        let pos = (self.active + 1).max(self.pinned_count()).min(self.tabs.len());
        self.tabs.insert(pos, Tab {
            id,
            webview,
            title: if ui::internal_page(&url) == Some("newtab") { "Новая вкладка".into() } else { ui::display_url(&url) },
            url,
            favicon: String::new(),
            loading: true,
            blocked: 0,
            last_active: Instant::now(),
            pinned: false,
            zoom: 1.0,
            script: ScriptSlot::default(),
            low_mem: false,
            shown: false,
        });
        self.activate(pos);
    }

    fn pinned_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.pinned).count()
    }

    fn activate(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.close_popup();
        if self.element_fullscreen {
            self.set_element_fullscreen(false);
        }
        let now = Instant::now();
        if let Some(prev) = self.tabs.get_mut(self.active) {
            prev.last_active = now;
        }
        self.active = index;

        if self.tabs[index].webview.is_none() {
            // Спящая вкладка создаёт WebView заново — она оказалась бы поверх панели загрузок.
            self.close_downloads_panel();
            let (id, url, zoom) = (self.tabs[index].id, self.tabs[index].url.clone(), self.tabs[index].zoom);
            let webview = self.build_tab_webview(id, &url);
            if let Some(w) = &webview {
                if (zoom - 1.0).abs() > f64::EPSILON {
                    let _ = w.zoom(zoom);
                }
            }
            let tab = &mut self.tabs[index];
            tab.webview = webview;
            tab.low_mem = false;
            tab.shown = false;
            tab.loading = true;
        }
        self.tabs[index].last_active = now;

        // Меняем состояние WebView только там, где оно действительно меняется:
        // повторный перевод в Low заставляет WebView2 сбрасывать кеши, и у вкладки,
        // где играет музыка, на мгновение пропадает звук (например, при закрытии другой вкладки).
        let saver = self.settings.memory_saver;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let Some(w) = &tab.webview else { continue };
            if i == index {
                if tab.low_mem {
                    wv2::resume(w);
                    let _ = w.set_memory_usage_level(MemoryUsageLevel::Normal);
                    tab.low_mem = false;
                }
                if !tab.shown {
                    let _ = w.set_visible(true);
                    tab.shown = true;
                }
                let _ = w.focus();
            } else {
                if tab.shown {
                    let _ = w.set_visible(false);
                    tab.shown = false;
                }
                let want_low = saver && !wv2::is_playing_audio(w);
                if want_low != tab.low_mem {
                    let level = if want_low { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal };
                    let _ = w.set_memory_usage_level(level);
                    tab.low_mem = want_low;
                }
            }
        }
        self.update_title();
        self.state_dirty = true;
    }

    fn close_tab(&mut self, id: Option<u32>) {
        let index = match id {
            Some(id) => match self.index_of(id) {
                Some(i) => i,
                None => return,
            },
            None => self.active,
        };
        if index >= self.tabs.len() {
            return;
        }
        if let Some(c) = self.certs.remove(&self.tabs[index].id) {
            wv2::resolve_certificate(c.id, false);
        }
        let was_pinned = self.tabs[index].pinned;
        self.tabs.remove(index);
        if was_pinned {
            self.sync_pinned();
        }
        if self.tabs.iter().all(|t| t.pinned) {
            let home = self.home_url();
            self.active = self.tabs.len().saturating_sub(1);
            self.open_tab(&home);
            return;
        }
        let next = if self.active > index || self.active >= self.tabs.len() { self.active.saturating_sub(1) } else { self.active };
        self.active = next.min(self.tabs.len() - 1);
        let a = self.active;
        self.activate(a);
    }

    fn toggle_pin(&mut self, id: u32) {
        let Some(i) = self.index_of(id) else { return };
        let active_id = self.tabs[self.active].id;
        let mut tab = self.tabs.remove(i);
        tab.pinned = !tab.pinned;
        let pos = if tab.pinned { self.pinned_count() } else { self.pinned_count() };
        self.tabs.insert(pos, tab);
        self.active = self.index_of(active_id).unwrap_or(0);
        self.sync_pinned();
        self.state_dirty = true;
    }

    fn sync_pinned(&mut self) {
        let pinned = self
            .tabs
            .iter()
            .filter(|t| t.pinned && !ui::is_internal(&t.url))
            .map(|t| Site { url: t.url.clone(), title: t.title.clone(), favicon: t.favicon.clone() })
            .collect();
        self.library.set_pinned(pinned);

        // Сеанс: обычные вкладки (кроме пустых «Новая вкладка»), чтобы вернуть их при запуске.
        if self.launch.private {
            return;
        }
        let mut session = Vec::new();
        let mut active = 0;
        for (i, t) in self.tabs.iter().enumerate() {
            if t.pinned || ui::internal_page(&t.url) == Some("newtab") || t.url.is_empty() || t.url == "about:blank" {
                continue;
            }
            if i == self.active {
                active = session.len();
            }
            session.push(Site { url: t.url.clone(), title: t.title.clone(), favicon: t.favicon.clone() });
        }
        self.library.set_session(session, active);
    }

    /// Периодически: заморозка скрытых вкладок и выгрузка давно неактивных.
    fn manage_memory(&mut self) {
        if !self.settings.memory_saver {
            return;
        }
        let discard_after = Duration::from_secs(u64::from(self.settings.discard_after_min) * 60);
        let mut changed = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == self.active {
                continue;
            }
            let Some(w) = &tab.webview else { continue };
            if wv2::is_playing_audio(w) {
                continue; // музыку и видео в фоне не трогаем
            }
            let idle = tab.last_active.elapsed();
            if idle >= discard_after {
                if let Ok(url) = w.url() {
                    tab.url = url;
                }
                tab.webview = None;
                tab.loading = false;
                changed = true;
            } else if idle >= SUSPEND_AFTER {
                wv2::try_suspend(w);
            }
        }
        if changed {
            self.state_dirty = true;
        }
    }

    fn index_of(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn tab_view(&self, id: u32) -> Option<&WebView> {
        self.tabs.iter().find(|t| t.id == id).and_then(|t| t.webview.as_ref())
    }

    fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn current(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn current_view(&self) -> Option<&WebView> {
        self.current().and_then(|t| t.webview.as_ref())
    }

    fn navigate_current(&mut self, url: String) {
        let i = self.active;
        let Some(tab) = self.tabs.get_mut(i) else { return };
        tab.url = url.clone();
        match &tab.webview {
            Some(w) => {
                let _ = w.load_url(&url);
                let _ = w.focus();
            }
            None => self.activate(i),
        }
    }

    /// Открыть внутреннюю страницу (настройки, журнал) — переиспользует уже открытую.
    fn open_internal(&mut self, page: &str, section: Option<&str>) {
        let section = section.map(|s| if page == "settings" { settings_section(s) } else { s });
        let url = match section {
            Some(s) if !s.is_empty() => format!("{}#{s}", ui::internal_url(page)),
            _ => ui::internal_url(page),
        };
        if let Some(i) = self.tabs.iter().position(|t| ui::internal_page(&t.url) == Some(page)) {
            self.activate(i);
            if section.is_some() {
                if let Some(w) = &self.tabs[i].webview {
                    let _ = w.load_url(&url);
                }
            }
        } else {
            self.open_tab(&url);
        }
    }

    // ================================================================ звук сайтов

    /// Выключить/включить звук сайта вкладки — запоминается для этого сайта навсегда.
    fn toggle_site_mute(&mut self, id: u32) {
        let Some(host) = self.tabs.iter().find(|t| t.id == id).map(|t| host_of(&t.url).to_string()) else { return };
        if host.is_empty() || ui::is_internal(&format!("https://{host}")) {
            return;
        }
        let muted = self.library.toggle_muted(&host);
        for t in &self.tabs {
            if host_of(&t.url) == host {
                if let Some(w) = &t.webview {
                    wv2::set_muted(w, muted);
                }
            }
        }
        self.state_dirty = true;
    }

    // ================================================================ пароли

    /// Страница сообщила, что на ней форма входа. Пароль НЕ подставляется сам:
    /// в адресной строке появляется кнопка-ключ, и пароль попадает на страницу только
    /// после клика пользователя по ней (в интерфейсе браузера, который страница не может
    /// «нажать» сама). Только для https — по http пароль перехватил бы любой в сети.
    fn on_password_query(&mut self, tab: u32, page: &str) {
        let Some(origin) = origin_of(page) else { return };
        if !origin.starts_with("https://") || !self.settings.autofill || self.vault.for_origin(&origin).is_empty() {
            return;
        }
        self.pw_forms.insert(tab, origin);
        self.state_dirty = true;
    }

    /// Клик по кнопке-ключу: один аккаунт — подставить, несколько — показать список.
    fn on_password_fill_request(&mut self) {
        let Some(tab) = self.current().map(|t| t.id) else { return };
        let Some(origin) = self.pw_forms.get(&tab).cloned() else { return };
        let accounts: Vec<String> = self.vault.for_origin(&origin).iter().map(|c| c.username.clone()).collect();
        match accounts.len() {
            0 => {}
            1 => self.fill_password(tab, &origin, &accounts[0]),
            n => {
                let data = json!({ "mode": "pick", "site": origin.trim_start_matches("https://"), "accounts": accounts });
                self.show_popup("pwprompt", data, 380.0, (96.0 + 40.0 * n.min(6) as f64).min(340.0));
            }
        }
    }

    /// Подставить пароль — только в страницу того же сайта, для которого он сохранён.
    fn fill_password(&mut self, tab: u32, origin: &str, username: &str) {
        // Вкладка за это время могла уйти на другой сайт.
        let current = self.tabs.iter().find(|t| t.id == tab).and_then(|t| origin_of(&t.url));
        if current.as_deref() != Some(origin) {
            return;
        }
        let Some(cred) = self.vault.get(origin, username) else { return };
        let (u, p) = (serde_json::to_string(&cred.username).unwrap_or_default(), serde_json::to_string(&cred.password).unwrap_or_default());
        let Some(w) = self.tab_view(tab) else { return };
        // Повторная проверка сайта уже внутри страницы — на случай, если она успела перейти.
        let origin_js = serde_json::to_string(&origin).unwrap_or_default();
        let _ = w.evaluate_script(&format!("if (location.origin === {origin_js} && window.__rbFill) window.__rbFill({u}, {p})"));
        self.vault.touch(&origin, username);
    }

    fn on_password_submit(&mut self, page: &str, username: &str, password: &str) {
        if !self.settings.save_passwords || self.launch.private || password.is_empty() || password.len() > 1024 {
            return;
        }
        let Some(origin) = origin_of(page) else { return };
        let update = match self.vault.check(&origin, username, password) {
            SaveCheck::Known | SaveCheck::Never => return,
            SaveCheck::Changed => true,
            SaveCheck::New => false,
        };
        self.pending_pw = Some(PendingPassword { origin: origin.clone(), username: username.into(), password: password.into() });
        let data = json!({ "mode": "save", "site": origin.trim_start_matches("https://"), "username": username, "update": update });
        self.show_popup("pwprompt", data, 380.0, 178.0);
    }

    /// Ответ пользователя на запрос разрешения сайта.
    fn decide_permission(&mut self, allow: bool) {
        self.popup = None;
        let Some(p) = self.pending_perm.take() else { return };
        if allow {
            let key = format!("{}|{}", p.kind, p.origin);
            if !self.settings.permission_allow.iter().any(|k| *k == key) {
                let mut list = self.settings.permission_allow.clone();
                list.push(key);
                self.apply_settings_patch(&json!({ "permissionAllow": list }));
            }
        }
        wv2::resolve_permission(p.id, allow);
        let _ = p.tab;
    }

    /// Ответ пользователя на предупреждение о сертификате.
    fn decide_cert(&mut self, allow: bool) {
        self.popup = None;
        let Some(tab) = self.current().map(|t| t.id) else { return };
        let Some(c) = self.certs.remove(&tab) else { return };
        wv2::resolve_certificate(c.id, allow);
        self.state_dirty = true;
    }

    /// Отменить все отложенные переходы с неверным сертификатом.
    fn cancel_certs(&mut self) {
        for (_, c) in self.certs.drain() {
            wv2::resolve_certificate(c.id, false);
        }
    }

    /// Закрыть всплывающее окно и отказать во всех ожидающих запросах.
    fn close_popup(&mut self) {
        self.popup = None;
        self.decide_permission(false);
        self.cancel_certs();
    }

    /// Небольшое окно под адресной строкой (сохранение пароля, выбор аккаунта).
    fn show_popup(&mut self, page: &str, data: Value, width: f64, height: f64) {
        self.close_downloads_panel();
        if page != "permission" {
            self.decide_permission(false);
        }
        if page != "certwarning" {
            self.cancel_certs();
        }
        self.popup = None;
        let (w, _) = Self::logical_size(&self.window);
        let rect = Rect {
            position: LogicalPosition::new((w - width - 60.0).max(0.0), self.toolbar_h() - 1.0).into(),
            size: WryLogicalSize::new(width, height).into(),
        };
        let proxy = self.proxy.clone();
        let built = Self::builder(&mut self.web_context, &self.launch, &self.settings, &self.config, &self.window)
            .with_url(ui::internal_url(page))
            .with_bounds(rect)
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(UserEvent::Ipc { source: Source::Popup, page: req.uri().to_string(), body: req.into_body() });
            })
            .build_as_child(&self.window);
        if let Ok(p) = built {
            self.popup_data = data;
            self.popup = Some(p);
        }
    }

    // ================================================================ загрузки

    fn downloads_rect(&self) -> Rect {
        let (w, h) = Self::logical_size(&self.window);
        let top = self.toolbar_h() - 1.0;
        let height = DL_H.min(h - top - 8.0).max(140.0);
        Rect {
            position: LogicalPosition::new((w - DL_W - 6.0).max(0.0), top).into(),
            size: WryLogicalSize::new(DL_W, height).into(),
        }
    }

    fn toggle_downloads_panel(&mut self) {
        if self.downloads_panel.is_some() {
            self.close_downloads_panel();
            return;
        }
        self.close_menu();
        if self.popup.is_some() {
            self.close_popup();
        }
        let proxy = self.proxy.clone();
        let rect = self.downloads_rect();
        let built = Self::builder(&mut self.web_context, &self.launch, &self.settings, &self.config, &self.window)
            .with_url(ui::internal_url("downloads"))
            .with_bounds(rect)
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(UserEvent::Ipc {
                    source: Source::Downloads,
                    page: req.uri().to_string(),
                    body: req.into_body(),
                });
            })
            .build_as_child(&self.window);
        match built {
            Ok(p) => {
                let _ = p.focus();
                self.downloads_panel = Some(p);
            }
            Err(e) => eprintln!("панель загрузок: {e}"),
        }
        self.state_dirty = true;
    }

    fn close_downloads_panel(&mut self) {
        if self.downloads_panel.take().is_some() {
            self.state_dirty = true;
        }
    }

    fn push_downloads_panel(&self) {
        let Some(p) = &self.downloads_panel else { return };
        let data = self.downloads.data();
        let _ = p.evaluate_script(&format!("window.__prompt && window.__prompt({data})"));
    }

    fn on_download_action(&mut self, cmd: &str, msg: &Value) {
        let id = msg["id"].as_u64();
        match cmd {
            "downloadCancel" => {
                if let Some(id) = id {
                    wv2::cancel_download(id);
                }
            }
            "downloadOpen" => {
                let Some(id) = id else { return };
                let Some(d) = self.downloads.get(id) else { return };
                if d.state != "done" || d.path.is_empty() {
                    return;
                }
                let path = std::path::Path::new(&d.path);
                if path.exists() {
                    shell_open(path);
                } else if let Some(dir) = dirs::download_dir() {
                    // Файл уже удалили — показываем папку, чтобы было видно, куда он скачался.
                    shell_open(&dir);
                }
            }
            "downloadFolder" => {
                if let Some(dir) = dirs::download_dir() {
                    if !dir.exists() {
                        let _ = std::fs::create_dir_all(&dir);
                    }
                    shell_open(&dir);
                }
            }
            "downloadRemove" => {
                if let Some(id) = id {
                    if self.downloads.remove(id) {
                        self.downloads.save();
                        self.push_downloads_panel();
                        self.state_dirty = true;
                    }
                }
            }
            "downloadClear" => {
                if self.downloads.clear_finished() {
                    self.downloads.save();
                    self.push_downloads_panel();
                    self.state_dirty = true;
                }
            }
            _ => {}
        }
    }

    fn on_password_manager(&mut self, cmd: &str, msg: &Value, from_tab: Option<u32>) {
        let Some(id) = from_tab else { return };
        let origin = msg["origin"].as_str().unwrap_or("");
        let username = msg["username"].as_str().unwrap_or("");
        let reply = match cmd {
            "pwReveal" => {
                let Some(c) = self.vault.get(origin, username) else { return };
                let d = json!({ "origin": c.origin, "username": c.username, "password": c.password, "purpose": msg["purpose"] });
                format!("window.__revealed({d})")
            }
            "pwDelete" => {
                self.vault.remove(origin, username);
                String::new()
            }
            "pwImport" => match self.vault.import_csv(msg["csv"].as_str().unwrap_or("")) {
                Ok((a, u, s)) => {
                    let t = format!("Импорт завершён: добавлено {a}, обновлено {u}, пропущено {s}. Не забудьте удалить CSV-файл.");
                    format!("window.__toast({})", serde_json::to_string(&t).unwrap_or_default())
                }
                Err(e) => format!("window.__toast({})", serde_json::to_string(&format!("Ошибка импорта: {e}")).unwrap_or_default()),
            },
            "pwExport" => {
                let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
                let path = dir.join("rustbrowser-passwords.csv");
                let t = match std::fs::write(&path, self.vault.export_csv()) {
                    Ok(()) => format!("Сохранено: {}", path.display()),
                    Err(e) => format!("Не удалось сохранить: {e}"),
                };
                format!("window.__toast({})", serde_json::to_string(&t).unwrap_or_default())
            }
            _ => return,
        };
        let data = self.page_data("passwords", None);
        if let Some(w) = self.tab_view(id) {
            let _ = w.evaluate_script(&format!("window.__init({data});{reply}"));
        }
    }

    fn on_password_decision(&mut self, decision: &str) {
        self.close_popup();
        let Some(p) = self.pending_pw.take() else { return };
        match decision {
            "save" => self.vault.upsert(&p.origin, &p.username, &p.password),
            "never" => self.vault.never_for(&p.origin),
            _ => {}
        }
        self.refresh_internal_pages();
    }

    // ================================================================ меню

    fn toggle_menu(&mut self) {
        if self.menu.is_some() {
            self.close_menu();
            return;
        }
        // Клик по кнопке меню сначала снимает фокус с меню (оно закрывается) —
        // не открываем его тут же снова.
        if self.menu_closed_at.elapsed() < Duration::from_millis(300) {
            return;
        }
        self.close_downloads_panel();
        let proxy = self.proxy.clone();
        let rect = self.menu_rect();
        let built = Self::builder(&mut self.web_context, &self.launch, &self.settings, &self.config, &self.window)
            .with_url(ui::internal_url("menu"))
            .with_bounds(rect)
            .with_ipc_handler(move |req| {
                let _ = proxy.send_event(UserEvent::Ipc { source: Source::Menu, page: req.uri().to_string(), body: req.into_body() });
            })
            .build_as_child(&self.window);
        match built {
            Ok(m) => {
                let _ = m.focus();
                self.menu = Some(m);
            }
            Err(e) => eprintln!("меню: {e}"),
        }
        self.state_dirty = true;
    }

    fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.menu_closed_at = Instant::now();
            self.state_dirty = true;
        }
    }

    fn push_menu_state(&self) {
        let Some(menu) = &self.menu else { return };
        let (mb, procs) = wv2::memory_usage(&self.toolbar);
        let cur = self.current();
        let data = json!({
            "zoom": cur.map(|t| t.zoom).unwrap_or(1.0),
            "favorite": cur.map(|t| self.library.is_favorite(&t.url)).unwrap_or(false),
            "pinned": cur.map(|t| t.pinned).unwrap_or(false),
            "muted": cur.map(|t| self.library.is_muted(host_of(&t.url))).unwrap_or(false),
            "memoryMb": mb,
            "processes": procs,
        });
        let _ = menu.evaluate_script(&format!("{};window.__menu({data})", self.theme_js()));
    }

    fn menu_action(&mut self, name: &str) {
        self.close_menu();
        match name {
            "newTab" => {
                let home = self.home_url();
                self.open_tab(&home);
            }
            "newWindow" => self.spawn_window(false),
            "privateWindow" => self.spawn_window(true),
            "history" => self.open_internal("history", None),
            "favorite" => self.toggle_favorite(),
            "pin" => {
                if let Some(id) = self.current().map(|t| t.id) {
                    self.toggle_pin(id);
                }
            }
            "downloads" => self.toggle_downloads_panel(),
            "passwords" => self.open_internal("passwords", None),
            "mute" => {
                if let Some(id) = self.current().map(|t| t.id) {
                    self.toggle_site_mute(id);
                }
            }
            "memory" => self.open_internal("settings", Some("memory")),
            "print" => {
                if let Some(w) = self.current_view() {
                    let _ = w.print();
                }
            }
            "translate" => {
                if let Some(url) = self.current().map(|t| t.url.clone()).filter(|u| u.starts_with("http") && !ui::is_internal(u)) {
                    let t = format!("https://translate.google.com/translate?sl=auto&tl=ru&u={}", ui::url_encode(&url));
                    self.open_tab(&t);
                }
            }
            "find" => self.open_find(),
            "fullscreen" => self.toggle_window_fullscreen(),
            "settings" => self.open_internal("settings", None),
            "devtools" => {
                if let Some(w) = self.current_view() {
                    w.open_devtools();
                }
            }
            "exit" => self.proxy_exit(),
            _ => {}
        }
    }

    fn proxy_exit(&self) {
        // Закрытие окна обрабатывается в main (CloseRequested) — эмулируем его.
        let _ = self.proxy.send_event(UserEvent::Ipc {
            source: Source::Toolbar,
            page: String::new(),
            body: r#"{"cmd":"__exit"}"#.into(),
        });
    }

    fn open_find(&self) {
        let _ = self.toolbar.focus();
        let _ = self.toolbar.evaluate_script("window.__openFind && window.__openFind()");
    }

    fn set_zoom(&mut self, delta: i32) {
        let i = self.active;
        let Some(tab) = self.tabs.get_mut(i) else { return };
        let cur = ZOOM_STEPS.iter().position(|z| (*z - tab.zoom).abs() < 0.01).unwrap_or(5) as i32;
        tab.zoom = if delta == 0 { 1.0 } else { ZOOM_STEPS[(cur + delta).clamp(0, ZOOM_STEPS.len() as i32 - 1) as usize] };
        if let Some(w) = &tab.webview {
            let _ = w.zoom(tab.zoom);
        }
        self.push_menu_state();
    }

    fn toggle_favorite(&mut self) {
        let Some(tab) = self.current() else { return };
        if ui::is_internal(&tab.url) || !tab.url.starts_with("http") {
            return;
        }
        let site = Site { url: tab.url.clone(), title: tab.title.clone(), favicon: tab.favicon.clone() };
        self.library.toggle_favorite(site);
        self.refresh_internal_pages();
        self.state_dirty = true;
    }

    fn spawn_window(&self, private: bool) {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new(exe);
        if private {
            cmd.arg("--private");
        } else {
            // Тот же профиль => движок обязан стартовать с теми же аргументами.
            cmd.env("RB_BROWSER_ARGS", &self.launch.browser_args);
            // Новое окно открывается со стартовой страницей, без восстановления вкладок.
            cmd.arg("--new-window");
        }
        let _ = cmd.spawn();
    }

    pub fn restart(&mut self) {
        self.on_exit();
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg(format!("--restart-wait={}", std::process::id()));
            // Новые аргументы движка берутся из настроек, а не от старого процесса.
            cmd.env_remove("RB_BROWSER_ARGS");
            if self.launch.private {
                cmd.arg("--private");
            }
            let _ = cmd.spawn();
        }
        std::process::exit(0);
    }

    // ================================================================ полноэкранный режим

    fn set_element_fullscreen(&mut self, on: bool) {
        if self.element_fullscreen == on {
            return;
        }
        self.element_fullscreen = on;
        self.close_menu();
        self.close_downloads_panel();
        if !self.window_fullscreen {
            self.window.set_fullscreen(if on { Some(Fullscreen::Borderless(None)) } else { None });
        }
        let _ = self.toolbar.set_visible(!on);
        self.layout();
    }

    fn toggle_window_fullscreen(&mut self) {
        self.window_fullscreen = !self.window_fullscreen;
        self.window.set_fullscreen(if self.window_fullscreen { Some(Fullscreen::Borderless(None)) } else { None });
        self.layout();
    }

    // ================================================================ геометрия

    fn toolbar_h(&self) -> f64 {
        if self.element_fullscreen { 0.0 } else { self.settings.toolbar_height() }
    }

    fn logical_size(window: &Window) -> (f64, f64) {
        let s: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
        (s.width, s.height)
    }

    fn toolbar_rect(window: &Window, h: f64) -> Rect {
        let (w, _) = Self::logical_size(window);
        Rect { position: LogicalPosition::new(0.0, 0.0).into(), size: WryLogicalSize::new(w, h).into() }
    }

    fn content_rect(&self) -> Rect {
        let (w, h) = Self::logical_size(&self.window);
        let top = self.toolbar_h();
        Rect { position: LogicalPosition::new(0.0, top).into(), size: WryLogicalSize::new(w, (h - top).max(0.0)).into() }
    }

    fn menu_rect(&self) -> Rect {
        let (w, h) = Self::logical_size(&self.window);
        let top = self.toolbar_h() - 1.0;
        let height = MENU_H.min(h - top - 8.0).max(120.0);
        Rect {
            position: LogicalPosition::new((w - MENU_W - 6.0).max(0.0), top).into(),
            size: WryLogicalSize::new(MENU_W, height).into(),
        }
    }

    pub fn layout(&mut self) {
        // Кнопка «развернуть/восстановить» меняет иконку при изменении размера окна.
        self.state_dirty = true;
        // Свёрнутое окно: явно скрываем активную вкладку (как Edge). Страница получает
        // visibilityState=hidden — YouTube Lite снижает качество, звук продолжает играть.
        let minimized = self.window.is_minimized();
        if minimized != self.minimized {
            self.minimized = minimized;
            if let Some(w) = self.current_view() {
                let _ = w.set_visible(!minimized);
            }
            if minimized {
                self.set_trimmed(true);
                return;
            }
        }
        if minimized {
            return;
        }
        let _ = self.toolbar.set_bounds(Self::toolbar_rect(&self.window, self.settings.toolbar_height()));
        let content = self.content_rect();
        for w in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
            let _ = w.set_bounds(content);
        }
        if let Some(p) = &self.downloads_panel {
            let _ = p.set_bounds(self.downloads_rect());
        }
        self.close_menu();
    }

    fn update_title(&self) {
        if let Some(tab) = self.current() {
            let suffix = if self.launch.private { "Rust Browser — приватное окно" } else { "Rust Browser" };
            self.window.set_title(&format!("{} — {suffix}", tab.title));
        }
    }

    // ================================================================ состояние панели

    /// Вызывается после пачки событий: перерисовать панель один раз, а не на каждое событие.
    pub fn flush(&mut self) {
        if self.state_dirty {
            self.state_dirty = false;
            self.push_state();
        }
    }

    fn push_state(&self) {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({
                    "id": t.id, "title": t.title, "favicon": t.favicon,
                    "loading": t.loading && t.webview.is_some(),
                    "active": i == self.active, "sleeping": t.webview.is_none(), "pinned": t.pinned,
                    "audio": t.webview.as_ref().is_some_and(wv2::is_playing_audio),
                    "muted": self.library.is_muted(host_of(&t.url)),
                })
            })
            .collect();
        let cur = self.current();
        let url = cur.map(|t| t.url.as_str()).unwrap_or("");
        let (can_back, can_fwd) = self.current_view().map(wv2::can_go).unwrap_or((false, false));
        let state = json!({
            "tabs": tabs,
            "url": url,
            "displayUrl": ui::display_url(url),
            "internal": ui::is_internal(url),
            "secure": url.starts_with("https://") && !ui::is_internal(url),
            "loading": cur.is_some_and(|t| t.loading && t.webview.is_some()),
            "canBack": can_back,
            "canForward": can_fwd,
            "favorite": self.library.is_favorite(url),
            "tabBlocked": cur.map(|t| t.blocked).unwrap_or(0),
            "totalBlocked": self.total_blocked,
            "hideBlocked": self.config.privacy.hide_blocked_count,
            "toolbar": self.config.appearance.toolbar_buttons,
            "enabled": cur.is_some_and(|t| self.blocker.active_for(&t.url) || ui::is_internal(&t.url)) && self.blocker.is_enabled(),
            "siteOff": cur.is_some_and(|t| self.blocker.is_enabled() && !ui::is_internal(&t.url) && !self.blocker.active_for(&t.url)),
            "filters": self.filter_status,
            "menuOpen": self.menu.is_some(),
            "maximized": self.window.is_maximized() || self.window_fullscreen,
            "pwAvailable": cur.is_some_and(|t| self.pw_forms.contains_key(&t.id)),
            "certError": cur.is_some_and(|t| self.certs.contains_key(&t.id)),
            "private": self.launch.private,
            "downloads": self.downloads.summary(),
            "downloadsOpen": self.downloads_panel.is_some(),
        });
        let _ = self.toolbar.evaluate_script(&format!("window.__update && window.__update({state})"));
    }

    /// Обновить тему/данные всех открытых внутренних страниц.
    fn refresh_internal_pages(&self) {
        let theme = self.theme_js();
        let _ = self.toolbar.evaluate_script(&theme);
        if let Some(p) = &self.downloads_panel {
            let _ = p.evaluate_script(&format!("{theme};window.__prompt && window.__prompt({})", self.downloads.data()));
        }
        for tab in &self.tabs {
            let (Some(w), Some(page)) = (&tab.webview, ui::internal_page(&tab.url)) else { continue };
            let data = self.page_data(page, None);
            let _ = w.evaluate_script(&format!("{theme};window.__init && window.__init({data})"));
        }
    }

    fn page_data(&self, page: &str, section: Option<&str>) -> Value {
        let engine_name = match self.settings.search_engine {
            crate::settings::SearchEngine::DuckDuckGo => "DuckDuckGo",
            crate::settings::SearchEngine::Google => "Google",
            crate::settings::SearchEngine::Bing => "Bing",
            crate::settings::SearchEngine::Yandex => "Яндекс",
            crate::settings::SearchEngine::Brave => "Brave",
            crate::settings::SearchEngine::Startpage => "Startpage",
        };
        match page {
            "settings" => json!({
                "config": self.config,
                "theme": self.config.theme_vars(self.os_dark()),
                "status": self.settings_status(),
                "version": env!("CARGO_PKG_VERSION"),
                "section": section,
            }),
            "history" => json!({ "history": self.library.history }),
            // Список без самих паролей: пароль отдаётся по отдельному запросу «показать/копировать».
            "passwords" => json!({
                "passwords": self.vault.all().iter().map(|c| json!({ "origin": c.origin, "username": c.username })).collect::<Vec<_>>(),
            }),
            _ => json!({
                "favorites": self.library.favorites,
                "engine": engine_name,
                "showClock": self.settings.show_clock,
            }),
        }
    }

    fn settings_status(&self) -> Value {
        let (mb, procs) = wv2::memory_usage(&self.toolbar);
        json!({
            "filters": self.filter_status,
            "totalBlocked": self.total_blocked,
            "needsRestart": self.settings.browser_args() != self.launch.browser_args && !self.launch.private,
            "memoryMb": mb,
            "processes": procs,
            "tabs": self.tabs.len(),
            "sleeping": self.tabs.iter().filter(|t| t.webview.is_none()).count(),
        })
    }

    // ================================================================ настройки

    fn apply_settings_patch(&mut self, patch: &Value) {
        let old = self.settings.clone();
        self.settings.apply_patch(patch);
        let s = self.settings.clone();
        s.save();
        self.blocker.set_enabled(s.adblock);
        self.force_https.set(s.force_https);
        self.dnt_flag.set(s.dnt_active());

        if old.adblock_disabled_sites != s.adblock_disabled_sites {
            self.blocker.set_disabled_sites(&s.adblock_disabled_sites);
        }
        if old.permission_allow != s.permission_allow {
            if let Ok(mut set) = self.perm_allow.write() {
                *set = s.permission_allow.iter().cloned().collect();
            }
        }
        if old.tracking_protection != s.tracking_protection
            || old.fingerprint_protection != s.fingerprint_protection
            || old.send_dnt != s.send_dnt
        {
            // Content-скрипт защиты от слежки внедряется при создании документа.
            if let Some(w) = self.current_view() {
                let _ = w.reload();
            }
        }
        if old.filter_lists != s.filter_lists || old.custom_filters != s.custom_filters {
            let _ = self.filters.send(FilterCmd::Reload { lists: s.filter_lists.clone(), force: false, custom: s.custom_filters.clone() });
        }
        if old.save_passwords != s.save_passwords || old.autofill != s.autofill {
            for w in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                wv2::configure_autofill(w, false, s.autofill);
            }
        }
        if old.smartscreen != s.smartscreen {
            for w in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                wv2::set_smartscreen(w, s.smartscreen);
            }
        }
        if old.page_theme != s.page_theme {
            let t = match s.page_theme.as_str() {
                "dark" => Theme::Dark,
                "light" => Theme::Light,
                _ => Theme::Auto,
            };
            let _ = self.toolbar.set_theme(t);
        }
        if old.compact != s.compact {
            self.layout();
        }
        if old.wallpaper != s.wallpaper || old.wallpaper_file != s.wallpaper_file || old.wallpaper_url != s.wallpaper_url {
            let url_custom = s.wallpaper == "custom" && {
                let u = s.wallpaper_url.trim();
                u.starts_with("https://") || u.starts_with("data:image/")
            };
            if s.wallpaper == "custom" && !url_custom && !s.wallpaper_file.is_empty() {
                if !crate::wallpaper::activate(&s.wallpaper_file) {
                    crate::wallpaper::clear();
                }
            } else {
                crate::wallpaper::clear();
            }
        }
        if old.memory_saver != s.memory_saver {
            let a = self.active;
            self.activate(a);
        }
        self.apply_window_theme();
        self.refresh_internal_pages();
        self.state_dirty = true;
    }

    /// Открывает системный диалог выбора картинки в отдельном потоке: диалог
    /// блокирует свой поток, а цикл событий окна должен оставаться отзывчивым.
    fn pick_wallpaper(&mut self) {
        if self.wallpaper_picking {
            return;
        }
        let proxy = self.proxy.clone();
        let owner = self.window.hwnd();
        self.wallpaper_picking = true;
        let spawned = std::thread::Builder::new().name("wallpaper-pick".into()).spawn(move || {
            let res = match crate::wallpaper::pick_file(owner) {
                Ok(Some(path)) => crate::wallpaper::import(&path),
                Ok(None) => Err(String::new()),
                Err(e) => Err(e),
            };
            let _ = proxy.send_event(UserEvent::WallpaperPicked(res));
        });
        if spawned.is_err() {
            self.wallpaper_picking = false;
        }
    }

    /// Короткое сообщение внизу страницы настроек (если она открыта).
    fn toast_settings(&self, text: &str) {
        let text = serde_json::to_string(text).unwrap_or_default();
        for tab in &self.tabs {
            if ui::internal_page(&tab.url) == Some("settings") {
                if let Some(w) = &tab.webview {
                    let _ = w.evaluate_script(&format!("window.__toast && window.__toast({text})"));
                }
            }
        }
    }

    /// Окно получило/потеряло фокус или свёрнуто.
    pub fn on_focus_changed(&mut self, focused: bool) {
        if focused {
            self.unfocused_since = None;
            self.set_trimmed(false);
        } else {
            self.unfocused_since.get_or_insert_with(Instant::now);
            if self.window.is_minimized() {
                self.set_trimmed(true);
            }
        }
    }

    /// Свёрнутое или давно неактивное окно: просим WebView2 сбросить кеши и
    /// отдать память и для активной вкладки (видео/музыка продолжают играть).
    fn set_trimmed(&mut self, on: bool) {
        if self.trimmed == on || (on && !self.settings.memory_saver) {
            return;
        }
        self.trimmed = on;
        let level = if on { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal };
        if let Some(w) = self.current_view() {
            // Вкладку, где играет звук, не трогаем — иначе музыка на миг прерывается.
            if !(on && wv2::is_playing_audio(w)) {
                let _ = w.set_memory_usage_level(level);
            }
        }
        let _ = self.toolbar.set_memory_usage_level(level);
    }

    /// Сохранять ли сеанс (вкладки + сеансовые cookie) между запусками.
    fn keeps_session(&self) -> bool {
        !self.launch.private && !self.settings.clear_on_exit && self.settings.startup == "restore"
    }

    fn session_cookie_file() -> PathBuf {
        crate::data_dir().join("session.dat")
    }

    fn save_session_cookies(&self) {
        let path = Self::session_cookie_file();
        if !self.keeps_session() {
            let _ = std::fs::remove_file(path);
            return;
        }
        let cookies = wv2::session_cookies(&self.toolbar);
        let Ok(plain) = serde_json::to_vec(&cookies) else { return };
        // Зашифровано DPAPI, как и пароли: внутри — токены входа на сайты.
        if let Some(enc) = crate::passwords::dpapi(&plain, true) {
            let _ = std::fs::write(path, enc);
        }
    }

    fn load_session_cookies(&self) -> usize {
        let cookies: Vec<wv2::SessionCookie> = std::fs::read(Self::session_cookie_file())
            .ok()
            .and_then(|enc| crate::passwords::dpapi(&enc, false))
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default();
        wv2::restore_session_cookies(&self.toolbar, &cookies)
    }

    pub fn on_exit(&mut self) {
        self.save_session_cookies();
        self.sync_pinned();
        self.library.save_if_dirty();
        if !self.launch.private {
            self.downloads.save();
        }
        if self.settings.clear_on_exit && !self.launch.private {
            // Дожидаемся очистки (пароли не трогаем).
            wv2::clear_data(&self.toolbar, ClearKind::SiteData, true);
        }
    }

    // ================================================================ события

    /// Возвращает `true`, если браузер нужно закрыть.
    pub fn handle(&mut self, event: UserEvent) -> bool {
        match event {
            UserEvent::Ipc { source, page, body } => return self.on_ipc(source, &page, &body),
            UserEvent::TitleChanged { tab, title } => {
                if let Some(t) = self.tab_mut(tab) {
                    t.title = if title.trim().is_empty() { ui::display_url(&t.url) } else { title };
                    if let Some(Ok(url)) = t.webview.as_ref().map(|w| w.url()) {
                        t.url = url;
                    }
                    let (url, title) = (t.url.clone(), t.title.clone());
                    self.library.update_title(&url, &title);
                }
                self.update_title();
                self.state_dirty = true;
            }
            UserEvent::PageLoad { tab, url, finished } => {
                let mut visit = None;
                if let Some(t) = self.tab_mut(tab) {
                    if !finished {
                        t.blocked = 0;
                        if let Some(w) = &t.webview {
                            wv2::ensure_document_start_script(w, &t.script);
                        }
                        if host_of(&t.url) != host_of(&url) {
                            t.favicon.clear();
                        }
                    } else {
                        visit = Some((url.clone(), t.title.clone()));
                    }
                    t.loading = !finished;
                    t.url = url;
                }
                if let Some((url, title)) = visit {
                    self.library.record_visit(&url, &title);
                }
                if finished && self.filters_ready && self.stale_tabs.remove(&tab) {
                    if let Some(w) = self.tab_view(tab) {
                        let _ = w.reload();
                    }
                }
                self.state_dirty = true;
            }
            UserEvent::NavStarting { tab, url } => {
                // Новая страница — кнопка-ключ прежней формы входа больше не действует.
                if self.pw_forms.remove(&tab).is_some() {
                    self.state_dirty = true;
                }
                // Вкладка уходит со страницы, где только что ввели пароль, — значит, форму отправили.
                if let Some((origin, user, pass, at)) = self.pw_drafts.remove(&tab) {
                    if at.elapsed() < Duration::from_secs(120) {
                        self.on_password_submit(&format!("{origin}/"), &user, &pass);
                    }
                }
                if !self.filters_ready && url.starts_with("http") && !ui::is_internal(&url) && self.blocker.active_for(&url) {
                    self.stale_tabs.insert(tab);
                }
                let mut js = if ui::is_internal(&url) { String::new() } else { self.blocker.document_start_script(&url) };
                if is_youtube(host_of(&url)) {
                    js.push('\n');
                    js.push_str(&self.settings.youtube_lite_script());
                }
                let js = if js.trim().is_empty() {
                    String::new()
                } else {
                    // Скрипт привязан к сайту: при переходе на другой сайт его заменит новый.
                    // Метка не даёт выполнить скрипт дважды (см. `ensure_document_start_script`).
                    let host = serde_json::to_string(host_of(&url)).unwrap_or_default();
                    let mark = doc_script_mark(&js);
                    format!(
                        "if (location.host === {host} && !Object.prototype.hasOwnProperty.call(window, '{mark}')) {{\n\
                         Object.defineProperty(window, '{mark}', {{ value: 1 }});\n{js}\n}}"
                    )
                };
                if let Some(t) = self.tabs.iter().find(|t| t.id == tab) {
                    if let Some(w) = &t.webview {
                        wv2::set_document_start_script(w, &t.script, &js);
                        // Звук сайта: выключен ли он пользователем раньше.
                        wv2::set_muted(w, self.library.is_muted(host_of(&url)));
                    }
                }
            }
            UserEvent::Navigate { tab, url } => {
                if let Some(Some(w)) = self.tab_mut(tab).map(|t| t.webview.as_ref()) {
                    let _ = w.load_url(&url);
                }
            }
            UserEvent::OpenInNewTab { tab, url } => {
                // Всплывающая реклама (popunder) по правилам `$popup` — не открываем.
                let opener = self.tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone()).unwrap_or_default();
                if self.blocker.is_ad_popup(&url, &opener) {
                    self.total_blocked += 1;
                    if let Some(t) = self.tab_mut(tab) {
                        t.blocked += 1;
                    }
                    self.state_dirty = true;
                } else if self.allow_site_tab_open() {
                    // Сайт не может «засыпать» браузер вкладками.
                    self.open_tab(&url);
                }
            }
            UserEvent::Shortcut { tab, key } => return self.on_shortcut(tab, key),
            UserEvent::Blocked { tab } => {
                self.total_blocked += 1;
                if let Some(t) = self.tab_mut(tab) {
                    t.blocked += 1;
                }
                if self.current().map(|t| t.id) == Some(tab) {
                    self.state_dirty = true;
                }
            }
            UserEvent::Fullscreen { tab, on } => {
                if self.current().map(|t| t.id) == Some(tab) {
                    self.set_element_fullscreen(on);
                }
            }
            UserEvent::PermissionRequested { tab, id, origin, kind } => {
                // Запрос из фоновой вкладки не показываем — отказ.
                if self.current().map(|t| t.id) != Some(tab) {
                    wv2::resolve_permission(id, false);
                } else {
                    if let Some(prev) = self.pending_perm.take() {
                        wv2::resolve_permission(prev.id, false);
                    }
                    self.pending_perm = Some(PendingPerm { id, tab, origin: origin.clone(), kind: kind.clone() });
                    self.show_popup("permission", json!({ "mode": "permission", "origin": origin, "kind": kind }), 380.0, 172.0);
                }
            }
            UserEvent::CertError { tab, id, url, origin, error } => {
                if self.current().map(|t| t.id) != Some(tab) {
                    wv2::resolve_certificate(id, false);
                } else {
                    if let Some(old) = self.certs.insert(tab, CertPending { id }) {
                        wv2::resolve_certificate(old.id, false);
                    }
                    self.show_popup(
                        "certwarning",
                        json!({ "mode": "cert", "url": url, "origin": origin, "error": error }),
                        400.0,
                        196.0,
                    );
                }
                self.state_dirty = true;
            }
            UserEvent::WallpaperPicked(res) => {
                self.wallpaper_picking = false;
                match res {
                    Ok(name) => {
                        self.settings.wallpaper = "custom".into();
                        self.settings.wallpaper_file = name.clone();
                        self.settings.wallpaper_url.clear();
                        self.settings.save();
                        let patch = json!({ "appearance": { "wallpaperFile": name, "wallpaperUrl": "" }, "startup": { "newtab": { "background": "wallpaper" } } });
                        if let Some(next) = self.config_store.apply_patch(&patch) {
                            self.config_store.save(&next);
                            self.config = next;
                        }
                        crate::wallpaper::activate(&self.settings.wallpaper_file);
                        self.apply_window_theme();
                        self.refresh_internal_pages();
                        self.state_dirty = true;
                        self.toast_settings("Картинка выбрана");
                    }
                    Err(e) if !e.is_empty() => self.toast_settings(&e),
                    Err(_) => {}
                }
            }
            UserEvent::Download(snapshot) => {
                let applied = self.downloads.apply(snapshot);
                // Прогресс приходит десятки раз в секунду — на диск пишем только
                // появление и завершение загрузки, а не каждый байт.
                if (applied.new || applied.finished) && !self.launch.private {
                    self.downloads.save();
                }
                self.push_downloads_panel();
                self.state_dirty = true;
            }
            UserEvent::Filters(status) => {
                self.filter_status = match status {
                    FilterStatus::Loading => "обновление списков…".into(),
                    FilterStatus::Loaded { rules, from_cache } => {
                        // Вкладки, открытые при запуске раньше фильтров, загрузились без блокировки —
                        // перезагружаем их один раз.
                        // Страницы, начавшие загрузку раньше фильтров, открылись без блокировки —
                        // перезагружаем их (ещё грузящиеся — по окончании загрузки, см. PageLoad).
                        if !std::mem::replace(&mut self.filters_ready, true) {
                            for t in &self.tabs {
                                // Ещё не начавшая грузиться вкладка (about:blank) дождётся PageLoad.
                                if !t.loading && t.url.starts_with("http") && self.stale_tabs.remove(&t.id) {
                                    if let Some(w) = &t.webview {
                                        let _ = w.reload();
                                    }
                                }
                            }
                        }
                        format!("{} правил{}", format_thousands(rules), if from_cache { "" } else { " · обновлено" })
                    }
                    FilterStatus::Failed(e) => {
                        eprintln!("[adblock] {e}");
                        "ошибка загрузки списков".into()
                    }
                };
                self.state_dirty = true;
            }
            UserEvent::Tick => {
                let minimized = self.window.is_minimized();
                if minimized || self.unfocused_since.is_some_and(|t| t.elapsed() >= TRIM_AFTER_UNFOCUS) {
                    self.set_trimmed(true);
                }
                self.manage_memory();
                self.sync_pinned();
                self.library.save_if_dirty();
            }
        }
        false
    }

    // ================================================================ щит блокировщика

    fn show_shield_panel(&mut self) {
        let Some(tab) = self.current() else { return };
        let host = ui::host_for_rules(&tab.url);
        let data = json!({
            "mode": "shield",
            "site": host,
            "internal": ui::is_internal(&tab.url) || host.is_empty(),
            "globalOn": self.blocker.is_enabled(),
            "siteOn": self.blocker.active_for(&tab.url),
            "tabBlocked": tab.blocked,
            "totalBlocked": self.total_blocked,
            "hideBlocked": self.config.privacy.hide_blocked_count,
            "filters": self.filter_status,
        });
        self.show_popup("shield", data, 320.0, 268.0);
    }

    /// «Заблокировать элемент»: в страницу внедряется выбор элемента мышью.
    fn start_picker(&mut self) {
        let Some(tab) = self.current() else { return };
        if ui::is_internal(&tab.url) || !tab.url.starts_with("http") {
            return;
        }
        let Some(w) = tab.webview.as_ref() else { return };
        // Одноразовый ключ: принимается только результат этого запуска выбора.
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        let nonce = format!("{:016x}", h.finish());
        let js = include_str!("../assets/picker.js").replace("__RB_NONCE__", &nonce);
        let _ = w.evaluate_script(&js);
        let _ = w.focus();
        self.picker = Some((tab.id, nonce));
    }

    fn on_picker_result(&mut self, tab: u32, cmd: &str, msg: &Value) {
        let Some((ptab, nonce)) = self.picker.take() else { return };
        if ptab != tab || msg["nonce"].as_str() != Some(nonce.as_str()) || cmd == "pickerCancel" {
            return;
        }
        let selector = msg["selector"].as_str().unwrap_or("").trim().to_string();
        // Селектор попадёт в CSS и список фильтров — никаких переводов строк и фигурных скобок.
        if selector.is_empty() || selector.len() > 500 || selector.contains(['{', '}', '\n', '\r']) {
            return;
        }
        let Some(url) = self.tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone()) else { return };
        let host = ui::host_for_rules(&url);
        if host.is_empty() {
            return;
        }
        // Правило только для этого сайта — сразу скрываем элемент и пересобираем движок.
        let rule = format!("{host}##{selector}");
        let mut custom = self.settings.custom_filters.clone();
        if !custom.lines().any(|l| l.trim() == rule) {
            if !custom.is_empty() && !custom.ends_with('\n') {
                custom.push('\n');
            }
            custom.push_str(&rule);
            custom.push('\n');
            self.apply_settings_patch(&json!({ "customFilters": custom }));
        }
        if let Some(w) = self.tab_view(tab) {
            let css = serde_json::to_string(&format!("{selector}{{display:none!important}}")).unwrap_or_default();
            let _ = w.evaluate_script(&format!(
                "(()=>{{const s=document.createElement('style');s.textContent={css};(document.head||document.documentElement).appendChild(s);}})()"
            ));
        }
    }

    /// Не больше 40 сообщений в секунду от одной вкладки (остальные отбрасываются).
    fn allow_page_message(&mut self, tab: u32) -> bool {
        let now = Instant::now();
        let entry = self.page_msgs.entry(tab).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(1) {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= 40
    }

    /// Сайты (target=_blank, window.open) могут открыть не больше 4 вкладок за 10 секунд.
    fn allow_site_tab_open(&mut self) -> bool {
        let now = Instant::now();
        while self.site_tab_opens.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(10)) {
            self.site_tab_opens.pop_front();
        }
        if self.site_tab_opens.len() >= 4 {
            return false;
        }
        self.site_tab_opens.push_back(now);
        true
    }

    /// Горячие клавиши (настоящие нажатия, пойманные движком). Возвращает `true` для выхода.
    fn on_shortcut(&mut self, tab: u32, key: &str) -> bool {
        match key {
            "newTab" => {
                let home = self.home_url();
                self.open_tab(&home);
                if !ui::is_internal(&home) {
                    let _ = self.toolbar.focus();
                    let _ = self.toolbar.evaluate_script("window.__focusAddress()");
                }
            }
            "closeTab" => self.close_tab(Some(tab)),
            "focusAddress" => {
                let _ = self.toolbar.focus();
                let _ = self.toolbar.evaluate_script("window.__focusAddress()");
            }
            "find" => self.open_find(),
            "newWindow" => self.spawn_window(false),
            "privateWindow" => self.spawn_window(true),
            "history" => self.open_internal("history", None),
            "favorite" => self.toggle_favorite(),
            "downloads" => self.menu_action("downloads"),
            "fullscreen" => self.toggle_window_fullscreen(),
            "nextTab" | "prevTab" => {
                let n = self.tabs.len() as i64;
                if n > 0 {
                    let dir = if key == "nextTab" { 1 } else { -1 };
                    self.activate((self.active as i64 + dir).rem_euclid(n) as usize);
                }
            }
            "exit" => return true,
            _ => {}
        }
        false
    }

    fn on_ipc(&mut self, source: Source, page: &str, body: &str) -> bool {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return false };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        let from_tab = match source {
            Source::Tab(id) => Some(id),
            _ => None,
        };
        // Доверяем панели, меню, всплывающим окнам и своим страницам rb://. Обычные сайты
        // могут только сообщать о косметике, фавиконке и формах входа — никаких действий.
        let trusted = from_tab.is_none() || ui::is_internal(page);
        if !trusted {
            if !matches!(cmd, "cosmetic" | "favicon" | "pwQuery" | "pwSubmit" | "pwDraft" | "pickerResult" | "pickerCancel") {
                return false;
            }
            // Защита от «завала» браузера сообщениями: не больше 40 в секунду и 512 КБ на сообщение.
            if body.len() > 512 * 1024 || !self.allow_page_message(from_tab.unwrap_or(0)) {
                return false;
            }
        }

        match cmd {
            "__exit" if source == Source::Toolbar && page.is_empty() => return true,
            "ready" => match source {
                Source::Toolbar => {
                    let _ = self.toolbar.evaluate_script(&self.theme_js());
                    self.state_dirty = true;
                }
                Source::Menu => self.push_menu_state(),
                Source::Popup => {
                    if let Some(p) = &self.popup {
                        let _ = p.evaluate_script(&format!("{};window.__prompt({})", self.theme_js(), self.popup_data));
                        let _ = p.focus();
                    }
                }
                Source::Downloads => {
                    if let Some(p) = &self.downloads_panel {
                        let _ = p.evaluate_script(&format!("{};window.__prompt({})", self.theme_js(), self.downloads.data()));
                        let _ = p.focus();
                    }
                }
                Source::Tab(_) => {}
            },
            // ---- пароли со страниц сайтов (сайт определяется по адресу самой страницы)
            "pwQuery" => {
                if let Some(id) = from_tab {
                    self.on_password_query(id, page);
                }
            }
            // Кнопка-ключ в адресной строке (панель) и выбор аккаунта во всплывающем окне.
            "pwFillRequest" if source == Source::Toolbar => self.on_password_fill_request(),
            "pwPick" if source == Source::Popup => {
                self.close_popup();
                if let Some(tab) = self.current().map(|t| t.id) {
                    if let Some(origin) = self.pw_forms.get(&tab).cloned() {
                        let user = msg["username"].as_str().unwrap_or("").to_string();
                        self.fill_password(tab, &origin, &user);
                    }
                }
            }
            "pwSubmit" => {
                if let Some(id) = from_tab {
                    self.pw_drafts.remove(&id);
                }
                let (u, p) = (msg["username"].as_str().unwrap_or(""), msg["password"].as_str().unwrap_or(""));
                self.on_password_submit(page, u, p);
            }
            "pwDraft" => {
                let (Some(id), Some(origin)) = (from_tab, origin_of(page)) else { return false };
                let (u, p) = (msg["username"].as_str().unwrap_or(""), msg["password"].as_str().unwrap_or(""));
                if !p.is_empty() && p.len() <= 1024 {
                    self.pw_drafts.insert(id, (origin, u.to_string(), p.to_string(), Instant::now()));
                }
            }
            "pwDecision" if source == Source::Popup => self.on_password_decision(msg["decision"].as_str().unwrap_or("")),
            "toggleMute" => {
                if let Some(id) = msg["id"].as_u64() {
                    self.toggle_site_mute(id as u32);
                }
            }
            // ---- менеджер паролей (только со страницы rb://passwords)
            "pwReveal" | "pwDelete" | "pwImport" | "pwExport" if ui::internal_page(page) == Some("passwords") => {
                self.on_password_manager(cmd, &msg, from_tab);
            }
            "init" => {
                let (Some(id), Some(p)) = (from_tab, ui::internal_page(page)) else { return false };
                let section = msg["section"].as_str().map(|s| if p == "settings" { settings_section(s) } else { s });
                let data = self.page_data(p, section);
                let status = if p == "settings" { format!(";window.__status({})", self.settings_status()) } else { String::new() };
                if let Some(w) = self.tab_view(id) {
                    let _ = w.evaluate_script(&format!("{};window.__init({data}){status}", self.theme_js()));
                }
            }
            "cfgPatch" if ui::internal_page(page) == Some("settings") => {
                let old_file = self.config.appearance.wallpaper_file.clone();
                let old_url = self.config.appearance.wallpaper_url.clone();
                if let Some(next) = self.config_store.apply_patch(&msg["patch"]) {
                    if self.config_store.save(&next) {
                        self.config = next;
                        if self.settings.hide_blocked_count != self.config.privacy.hide_blocked_count {
                            self.settings.hide_blocked_count = self.config.privacy.hide_blocked_count;
                            self.settings.save();
                        }
                        let cfg = &self.config;
                        let file = cfg.appearance.wallpaper_file.clone();
                        let url = cfg.appearance.wallpaper_url.clone();
                        if old_file != file || old_url != url {
                            if file.is_empty() {
                                crate::wallpaper::clear();
                            } else if old_file != file || old_url != url {
                                crate::wallpaper::activate(&file);
                            }
                            if file.is_empty() && url.is_empty() {
                                self.settings.wallpaper = "aurora".into();
                                self.settings.wallpaper_file.clear();
                                self.settings.wallpaper_url.clear();
                            } else {
                                self.settings.wallpaper = "custom".into();
                                self.settings.wallpaper_file = file.to_string();
                                self.settings.wallpaper_url = url.to_string();
                            }
                            self.settings.save();
                        }
                        self.apply_window_theme();
                        self.refresh_internal_pages();
                        self.state_dirty = true;
                    }
                }
            }
            "status" => {
                if let Some(w) = from_tab.and_then(|id| self.tab_view(id)) {
                    let _ = w.evaluate_script(&format!("window.__status({})", self.settings_status()));
                }
            }
            "navigate" => {
                let Some(url) = ui::normalize_input(msg["url"].as_str().unwrap_or(""), self.settings.search_engine, self.settings.force_https)
                else {
                    return false;
                };
                if msg["newTab"].as_bool() == Some(true) {
                    self.open_tab(&url);
                } else if let Some(i) = from_tab.and_then(|id| self.index_of(id)) {
                    self.active = i;
                    self.navigate_current(url);
                } else {
                    self.navigate_current(url);
                }
            }
            "back" => self.eval_current("history.back()"),
            "forward" => self.eval_current("history.forward()"),
            "reload" => {
                if let Some(w) = self.current_view() {
                    let _ = w.reload();
                }
            }
            "stop" => {
                if let Some(w) = self.current_view() {
                    wv2::stop(w);
                }
            }
            "home" => {
                let home = self.home_url();
                self.navigate_current(home);
            }
            "newTab" => {
                let home = self.home_url();
                self.open_tab(&home);
                if !ui::is_internal(&home) {
                    let _ = self.toolbar.focus();
                    let _ = self.toolbar.evaluate_script("window.__focusAddress()");
                }
            }
            "closeTab" => {
                let id = from_tab.or_else(|| msg["id"].as_u64().map(|v| v as u32));
                self.close_tab(id);
            }
            "switchTab" => {
                self.close_menu();
                if let Some(i) = msg["id"].as_u64().and_then(|id| self.index_of(id as u32)) {
                    self.activate(i);
                }
            }
            "cycleTab" => {
                let n = self.tabs.len() as i64;
                if n > 0 {
                    let dir = msg["dir"].as_i64().unwrap_or(1);
                    self.activate((self.active as i64 + dir).rem_euclid(n) as usize);
                }
            }
            "togglePin" => {
                if let Some(id) = msg["id"].as_u64() {
                    self.toggle_pin(id as u32);
                }
            }
            "focusContent" => {
                if let Some(w) = self.current_view() {
                    let _ = w.focus();
                }
            }
            "focusAddress" => {
                let _ = self.toolbar.focus();
                let _ = self.toolbar.evaluate_script("window.__focusAddress()");
            }
            "openFind" => self.open_find(),
            "find" => {
                let q = serde_json::to_string(msg["q"].as_str().unwrap_or("")).unwrap_or_default();
                let back = msg["back"].as_bool().unwrap_or(false);
                self.eval_current(&format!("window.find({q}, false, {back}, true, false, false, false)"));
            }
            "findClose" => {
                self.eval_current("window.getSelection && window.getSelection().removeAllRanges()");
                if let Some(w) = self.current_view() {
                    let _ = w.focus();
                }
            }
            // ---- загрузки: панель справа и действия с записями
            "downloadsPanel" if source == Source::Toolbar => self.toggle_downloads_panel(),
            "downloadsClose" if source == Source::Downloads => self.close_downloads_panel(),
            "downloadCancel" | "downloadOpen" | "downloadFolder" | "downloadRemove" | "downloadClear"
                if source == Source::Downloads =>
            {
                self.on_download_action(cmd, &msg);
            }
            // ---- щит блокировщика: окно с действиями для текущего сайта
            "shield" if source == Source::Toolbar => self.show_shield_panel(),
            "siteToggle" if source == Source::Popup => {
                self.close_popup();
                if let Some(url) = self.current().map(|t| t.url.clone()) {
                    let host = ui::host_for_rules(&url);
                    if !host.is_empty() {
                        let mut sites = self.settings.adblock_disabled_sites.clone();
                        if let Some(i) = sites.iter().position(|s| *s == host) {
                            sites.remove(i);
                        } else {
                            sites.push(host);
                        }
                        self.apply_settings_patch(&json!({ "adblockDisabledSites": sites }));
                        if let Some(w) = self.current_view() {
                            let _ = w.reload();
                        }
                    }
                }
            }
            "pickElement" if source == Source::Popup => {
                self.close_popup();
                self.start_picker();
            }
            "openAdblockSettings" if source == Source::Popup => {
                self.close_popup();
                self.open_internal("settings", Some("adblock"));
            }
            "permDecision" if source == Source::Popup => self.decide_permission(msg["allow"].as_bool().unwrap_or(false)),
            "certDecision" if source == Source::Popup => self.decide_cert(msg["allow"].as_bool().unwrap_or(false)),
            "pickerResult" | "pickerCancel" => {
                if let Some(tab) = from_tab {
                    self.on_picker_result(tab, cmd, &msg);
                }
            }
            "toggleAdblock" => {
                self.apply_settings_patch(&json!({ "adblock": !self.settings.adblock }));
                if let Some(w) = self.current_view() {
                    let _ = w.reload();
                }
            }
            "favorite" => self.toggle_favorite(),
            "menu" => self.toggle_menu(),
            // ---- окно без системного заголовка: перетаскивание, размер, кнопки
            "dragWindow" if source == Source::Toolbar => {
                self.close_menu();
                // Двойной щелчок по пустому месту панели вкладок — развернуть/восстановить.
                if msg["double"].as_bool() == Some(true) || self.last_drag.elapsed() < Duration::from_millis(400) {
                    self.last_drag = Instant::now() - Duration::from_secs(10);
                    self.window.set_maximized(!self.window.is_maximized());
                } else {
                    self.last_drag = Instant::now();
                    let _ = self.window.drag_window();
                }
            }
            "resizeWindow" if source == Source::Toolbar => {
                use tao::window::ResizeDirection as D;
                let dir = match msg["dir"].as_str().unwrap_or("") {
                    "nw" => D::NorthWest,
                    "ne" => D::NorthEast,
                    _ => D::North,
                };
                let _ = self.window.drag_resize_window(dir);
            }
            "winMinimize" if source == Source::Toolbar => self.window.set_minimized(true),
            "winMaximize" if source == Source::Toolbar => {
                if self.window_fullscreen {
                    self.toggle_window_fullscreen();
                } else {
                    self.window.set_maximized(!self.window.is_maximized());
                }
            }
            "winClose" if source == Source::Toolbar => return true,
            "close" if source == Source::Menu => self.close_menu(),
            "action" if source == Source::Menu => {
                let name = msg["name"].as_str().unwrap_or("").to_string();
                if name == "exit" {
                    self.close_menu();
                    return true;
                }
                self.menu_action(&name);
            }
            "action" if ui::internal_page(page) == Some("settings") => {
                if msg["action"].as_str() == Some("openReleases") {
                    self.open_tab("https://github.com/Flickerdos/rust-browser/releases/latest");
                }
            }
            "zoom" => self.set_zoom(msg["delta"].as_i64().unwrap_or(0) as i32),
            "shortcut" => match msg["key"].as_str().unwrap_or("") {
                "n" => self.spawn_window(false),
                "shift+p" => self.spawn_window(true),
                "h" => self.open_internal("history", None),
                "d" => self.toggle_favorite(),
                "j" => self.menu_action("downloads"),
                "f11" => self.toggle_window_fullscreen(),
                "shift+q" => return true,
                _ => {}
            },
            "favicon" => {
                let Some(id) = from_tab else { return false };
                let href = msg["href"].as_str().unwrap_or("");
                let ok = href.starts_with("https://") || href.starts_with("http://") || href.starts_with("data:image/");
                let href = if ok && href.len() <= 4096 { href.to_string() } else { String::new() };
                if let Some(t) = self.tab_mut(id) {
                    if t.favicon != href {
                        t.favicon = href;
                        self.state_dirty = true;
                    }
                }
            }
            "cosmetic" => {
                let Some(id) = from_tab else { return false };
                let url = msg["url"].as_str().unwrap_or("");
                let empty = Vec::new();
                let classes = crate::adblocker::sanitize_tokens(msg["classes"].as_array().unwrap_or(&empty), 3000);
                let ids = crate::adblocker::sanitize_tokens(msg["ids"].as_array().unwrap_or(&empty), 2000);
                let css = self.blocker.cosmetic_css(url, &classes, &ids);
                if !css.is_empty() {
                    if let Some(w) = self.tab_view(id) {
                        let css = serde_json::to_string(&css).unwrap_or_default();
                        let _ = w.evaluate_script(&format!("window.__rbApplyCss && window.__rbApplyCss({css})"));
                    }
                }
            }
            // ---- стартовая страница
            "addFavorite" => {
                let url = msg["url"].as_str().unwrap_or("");
                if url.starts_with("https://") || url.starts_with("http://") {
                    let title = msg["title"].as_str().unwrap_or(url).to_string();
                    self.library.add_favorite(Site { url: url.into(), title, favicon: String::new() });
                    self.refresh_internal_pages();
                }
            }
            "removeFavorite" => {
                self.library.remove_favorite(msg["url"].as_str().unwrap_or(""));
                self.refresh_internal_pages();
                self.state_dirty = true;
            }
            "moveFavorite" => {
                let (from, to) = (msg["from"].as_u64().unwrap_or(0) as usize, msg["to"].as_u64().unwrap_or(0) as usize);
                self.library.move_favorite(from, to);
                self.refresh_internal_pages();
            }
            "openSettings" => {
                let section = msg["section"].as_str().map(str::to_string);
                self.open_internal("settings", section.as_deref());
            }
            // ---- журнал
            "removeVisit" => self.library.remove_visit(msg["url"].as_str().unwrap_or(""), msg["time"].as_u64().unwrap_or(0)),
            "clearHistory" => self.library.clear_history(),
            // ---- настройки
            "save" => self.apply_settings_patch(&msg["settings"]),
            "restart" => self.restart(),
            "updateFilters" => {
                let _ = self.filters.send(FilterCmd::Reload { lists: self.settings.filter_lists.clone(), force: true, custom: self.settings.custom_filters.clone() });
            }
            "clearData" => {
                wv2::clear_data(&self.toolbar, ClearKind::SiteData, false);
            }
            "clearPasswords" => {
                wv2::clear_data(&self.toolbar, ClearKind::Passwords, false);
                self.vault.clear();
            }
            "openPasswords" => self.open_internal("passwords", None),
            "pickWallpaper" if ui::internal_page(page) == Some("settings") => self.pick_wallpaper(),
            _ => {}
        }
        false
    }

    fn eval_current(&self, js: &str) {
        if let Some(w) = self.current_view() {
            let _ = w.evaluate_script(js);
        }
    }
}

fn is_youtube(host: &str) -> bool {
    matches!(host, "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com")
}

fn host_of(url: &str) -> &str {
    url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("")
}

fn format_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Случайное (на запуск) имя метки «скрипт начала документа уже выполнен».
/// Имя метки зависит и от содержимого скрипта: другой набор правил выполнится и после старого.
/// Открыть файл или папку ассоциированной программой (проводник для каталогов).
fn shell_open(path: &std::path::Path) {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR},
    };
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let file = HSTRING::from_wide(&wide);
    unsafe {
        let _ = ShellExecuteW(None, windows::core::w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn doc_script_mark(js: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    static SEED: std::sync::OnceLock<std::collections::hash_map::RandomState> = std::sync::OnceLock::new();
    let mut h = SEED.get_or_init(Default::default).build_hasher();
    h.write(js.as_bytes());
    format!("__rb{:012x}", h.finish() & 0xffff_ffff_ffff)
}

