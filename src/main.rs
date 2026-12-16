// В release-сборке не показываем консольное окно.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Rust Browser собирается только под Windows: он использует WebView2.");

mod adblocker;
mod browser;
mod config;
mod downloads;
mod glass;
mod passwords;
mod redirects;
mod scriptlets;
mod settings;
mod storage;
mod ui;
mod wallpaper;
mod webview2;

use std::{path::PathBuf, time::Duration};

use adblocker::AdBlocker;
use browser::{Browser, FilterCmd, Launch, UserEvent};
use config::ConfigStore;
use settings::Settings;
use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Icon, Theme as TaoTheme, Window, WindowBuilder},
};

/// Как часто проверять фоновые вкладки (заморозка/выгрузка) и сохранять журнал.
const TICK: Duration = Duration::from_secs(20);

/// Папка данных: %LOCALAPPDATA%\RustBrowser (или RB_DATA_DIR — портативный режим).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("RB_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("RustBrowser")
}

// ------------------------------------------------------------------ запущенные окна

fn instances_dir() -> PathBuf {
    data_dir().join("instances")
}

/// Аргументы движка у уже работающего окна этого профиля (файл instances\<pid>).
fn running_instance_args() -> Option<String> {
    let me = std::process::id();
    for entry in std::fs::read_dir(instances_dir()).ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if pid != me && webview2::process_alive(pid) {
            if let Ok(args) = std::fs::read_to_string(entry.path()) {
                return Some(args);
            }
        } else if pid != me {
            let _ = std::fs::remove_file(entry.path()); // окно давно закрыто
        }
    }
    None
}

fn register_instance(args: &str) {
    let dir = instances_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(std::process::id().to_string()), args);
}

fn unregister_instance() {
    let _ = std::fs::remove_file(instances_dir().join(std::process::id().to_string()));
}

fn show_error(text: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::HSTRING,
    };
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Rust Browser"), MB_OK | MB_ICONERROR);
    }
}

fn build_window(event_loop: &EventLoop<UserEvent>, private: bool) -> Window {
    WindowBuilder::new()
        .with_title(if private { "Rust Browser — приватное окно" } else { "Rust Browser" })
        .with_inner_size(LogicalSize::new(1280.0, 840.0))
        .with_min_inner_size(LogicalSize::new(520.0, 360.0))
        // Без системного заголовка: вкладки сразу сверху, кнопки окна рисует сама панель.
        // Тень и рамка изменения размера (слева, справа, снизу) остаются системными.
        .with_decorations(false)
        .with_undecorated_shadow(true)
        // Иконка окна и панели задач — ресурс ID 1, встроенный build.rs.
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_taskbar_icon(Icon::from_resource(1, Some(PhysicalSize::new(256, 256))).ok())
        .build(event_loop)
        .expect("не удалось создать окно")
}

fn main() -> wry::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let private = args.iter().any(|a| a == "--private");

    // Перезапуск: ждём, пока старый процесс (и его движок WebView2) завершится.
    if let Some(pid) = args.iter().find_map(|a| a.strip_prefix("--restart-wait=")).and_then(|p| p.parse().ok()) {
        webview2::wait_for_process_exit(pid, 8000);
        std::thread::sleep(Duration::from_millis(400));
    }

    let settings = Settings::load();
    let config_store = ConfigStore::load(data_dir().join("config.json"));
    // Миграция старых настроек (settings.json) в единый конфиг.
    {
        let snap = config_store.snapshot();
        if snap.appearance.wallpaper_file.is_empty() && snap.appearance.wallpaper_url.is_empty() && settings.wallpaper == "custom" {
            let patch = serde_json::json!({ "appearance": { "wallpaperFile": settings.wallpaper_file.clone(), "wallpaperUrl": settings.wallpaper_url.clone() } });
            if let Some(next) = config_store.apply_patch(&patch) {
                let _ = config_store.save(&next);
                crate::wallpaper::activate(&next.appearance.wallpaper_file);
            }
        } else if !snap.appearance.wallpaper_file.is_empty() {
            crate::wallpaper::activate(&snap.appearance.wallpaper_file);
        }
        if settings.hide_blocked_count && !snap.privacy.hide_blocked_count {
            let patch = serde_json::json!({ "privacy": { "hideBlockedCount": true } });
            if let Some(next) = config_store.apply_patch(&patch) {
                let _ = config_store.save(&next);
            }
        }
    }

    // Профиль: обычный общий, приватный — свой временный (InPrivate, без следов на диске).
    let profile_dir = if private {
        let base = data_dir().join("private");
        // Убираем хвосты прошлых приватных окон (занятые папки просто не удалятся).
        if let Ok(entries) = std::fs::read_dir(&base) {
            for e in entries.flatten() {
                let alive = e.file_name().to_str().and_then(|n| n.parse().ok()).is_some_and(webview2::process_alive);
                if !alive {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        base.join(std::process::id().to_string())
    } else {
        data_dir().join("profile")
    };

    // Аргументы движка. Все окна одного профиля обязаны использовать ОДИНАКОВЫЕ аргументы,
    // иначе WebView2 не откроет профиль. Поэтому: из родительского окна → у уже запущенного
    // окна (реестр instances) → из настроек.
    // Аргументы из файла/переменной проходят белый список (см. sanitize_browser_args):
    // порт удалённой отладки разрешён только явно через RB_BROWSER_ARGS (для разработки).
    let browser_args = std::env::var("RB_BROWSER_ARGS")
        .ok()
        .filter(|a| !a.is_empty() && !private)
        .map(|a| settings::sanitize_browser_args(&a, true))
        .or_else(|| if private { None } else { running_instance_args().map(|a| settings::sanitize_browser_args(&a, false)) })
        .unwrap_or_else(|| settings.browser_args());
    if !private {
        register_instance(&browser_args);
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = build_window(&event_loop, private);
    {
        let cfg = config_store.snapshot();
        glass::apply(window.hwnd(), &cfg.appearance.glass, cfg.appearance.is_dark(window.theme() == TaoTheme::Dark));
    }
    let blocker = AdBlocker::new(settings.adblock);
    blocker.set_disabled_sites(&settings.adblock_disabled_sites);

    // Фоновый поток tokio: списки фильтров + таймер. Один рабочий поток,
    // тяжёлая сборка движка блокировки уходит в blocking-пул.
    let (filter_tx, mut filter_rx) = tokio::sync::mpsc::unbounded_channel::<FilterCmd>();
    {
        let blocker = blocker.clone();
        let proxy = proxy.clone();
        let lists = settings.filter_lists.clone();
        let custom = settings.custom_filters.clone();
        std::thread::Builder::new()
            .name("background".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .max_blocking_threads(2)
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                rt.block_on(async move {
                    let notify = {
                        let proxy = proxy.clone();
                        move |s| {
                            let _ = proxy.send_event(UserEvent::Filters(s));
                        }
                    };
                    tokio::spawn(adblocker::load_filters(blocker.clone(), lists, false, custom, notify.clone()));
                    let mut interval = tokio::time::interval(TICK);
                    interval.tick().await;
                    loop {
                        tokio::select! {
                            _ = interval.tick() => {
                                if proxy.send_event(UserEvent::Tick).is_err() { break; }
                            }
                            cmd = filter_rx.recv() => match cmd {
                                Some(FilterCmd::Reload { lists, force, custom }) => {
                                    tokio::spawn(adblocker::load_filters(blocker.clone(), lists, force, custom, notify.clone()));
                                }
                                None => break,
                            }
                        }
                    }
                });
            })
            .expect("не удалось запустить фоновый поток");
    }

    // Ссылки/файлы из командной строки (браузер по умолчанию: `rust_browser.exe "https://..."`).
    let open_urls: Vec<String> = args
        .iter()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .filter_map(|a| {
            let a = a.trim();
            if a.starts_with("http://") || a.starts_with("https://") {
                Some(a.to_string())
            } else if std::path::Path::new(a).is_file() {
                std::fs::canonicalize(a).ok().map(|p| format!("file:///{}", p.display().to_string().trim_start_matches(r"\\?\").replace('\\', "/")))
            } else {
                None
            }
        })
        .collect();
    let restore_session = !args.iter().any(|a| a == "--new-window");

    let launch = Launch { private, browser_args, profile_dir: profile_dir.clone(), restore_session, open_urls };
    let mut browser = match Browser::new(window, proxy, blocker, filter_tx, settings, config_store, launch) {
        Ok(b) => b,
        Err(e) => {
            // Раньше окно просто молча закрывалось — теперь объясняем, что случилось.
            unregister_instance();
            show_error(&format!(
                "Не удалось запустить движок WebView2:\n{e}\n\n\
                 Чаще всего это значит, что браузер уже открыт с другими настройками памяти. \
                 Закройте все окна Rust Browser и запустите его снова."
            ));
            return Ok(());
        }
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                browser.on_exit();
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => browser.layout(),
            Event::WindowEvent { event: WindowEvent::Focused(focused), .. } => browser.on_focus_changed(focused),
            Event::UserEvent(e) => {
                if browser.handle(e) {
                    browser.on_exit();
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::MainEventsCleared => browser.flush(),
            Event::LoopDestroyed => {
                unregister_instance();
                if private {
                    let _ = std::fs::remove_dir_all(&profile_dir);
                }
            }
            _ => {}
        }
    });
}
