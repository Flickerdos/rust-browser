//! Установщик Rust Browser.
//!
//! * `RustBrowserSetup.exe` — окно установки (WebView2): папка, ярлыки, регистрация браузера.
//! * `uninstall.exe` (копия установщика в папке программы) или `--uninstall` — удаление.
//!
//! Установка выполняется для текущего пользователя (без прав администратора):
//! `%LOCALAPPDATA%\Programs\Rust Browser`, реестр — только HKCU.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, WindowBuilder},
};
use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile},
        UI::{
            Shell::{IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellLink},
            WindowsAndMessaging::{
                IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_RETRYCANCEL,
                MB_YESNO, IDRETRY, MESSAGEBOX_STYLE, MessageBoxW,
            },
        },
    },
    core::{HSTRING, Interface},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};
use wry::{WebContext, WebViewBuilder};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_NAME: &str = "Rust Browser";
const APP_ID: &str = "RustBrowser";
const PROG_ID: &str = "RustBrowserHTML";
const EXE_NAME: &str = "rust_browser.exe";
/// Готовый браузер, встроенный в установщик при сборке (см. build.rs).
const BROWSER_EXE: &[u8] = include_bytes!(env!("RB_BROWSER_EXE"));

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustBrowser";
const APP_PATHS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\rust_browser.exe";
const CLIENT_KEY: &str = r"Software\Clients\StartMenuInternet\RustBrowser";
const CLASS_KEY: &str = r"Software\Classes\RustBrowserHTML";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn message(text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(format!("{APP_NAME} — установка")), style).0 }
}

fn default_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("Programs").join(APP_NAME)
}

fn installed_dir() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
    key.get_value::<String, _>("InstallLocation").ok().map(PathBuf::from)
}

fn start_menu_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join(r"Microsoft\Windows\Start Menu\Programs")
}

fn webview2_installed() -> bool {
    const GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let check = |root: winreg::HKEY, path: String| {
        RegKey::predef(root)
            .open_subkey(path)
            .and_then(|k| k.get_value::<String, _>("pv"))
            .is_ok_and(|v| !v.is_empty() && v != "0.0.0.0")
    };
    check(winreg::enums::HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{GUID}"))
        || check(winreg::enums::HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{GUID}"))
        || check(HKEY_CURRENT_USER, format!(r"Software\Microsoft\EdgeUpdate\Clients\{GUID}"))
}

// ------------------------------------------------------------------ ярлыки

fn create_shortcut(lnk: &Path, target: &Path, args: &str, description: &str) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        link.SetArguments(&HSTRING::from(args))?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        link.SetDescription(&HSTRING::from(description))?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

// ------------------------------------------------------------------ установка

struct Options {
    dir: PathBuf,
    desktop: bool,
    register: bool,
}

/// Папка установки — всегда отдельная подпапка «Rust Browser».
///
/// Безопасность: удаление программы стирает папку установки. Если бы пользователь
/// выбрал, например, «Документы», удаление стёрло бы их. Поэтому программа живёт
/// только в своей подпапке, а удаление трогает только свои файлы.
fn program_dir(chosen: &Path) -> PathBuf {
    if chosen.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(APP_NAME)) {
        chosen.to_path_buf()
    } else {
        chosen.join(APP_NAME)
    }
}

fn install(opts: &Options, progress: &dyn Fn(u32, &str)) -> Result<(), String> {
    let dir = &opts.dir;
    let exe = dir.join(EXE_NAME);

    progress(8, "Создаю папку программы…");
    std::fs::create_dir_all(dir).map_err(|e| format!("Не удалось создать папку {}:\n{e}", dir.display()))?;

    progress(25, "Копирую файлы браузера…");
    if let Err(e) = std::fs::write(&exe, BROWSER_EXE) {
        return Err(if e.raw_os_error() == Some(32) || e.kind() == std::io::ErrorKind::PermissionDenied {
            "Rust Browser сейчас запущен. Закройте все его окна и нажмите «Повторить».".into()
        } else {
            format!("Не удалось записать {}:\n{e}", exe.display())
        });
    }

    progress(45, "Копирую программу удаления…");
    let uninstaller = dir.join("uninstall.exe");
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me != uninstaller {
        std::fs::copy(&me, &uninstaller).map_err(|e| format!("Не удалось скопировать uninstall.exe:\n{e}"))?;
    }

    progress(60, "Создаю ярлыки…");
    let start_lnk = start_menu_dir().join(format!("{APP_NAME}.lnk"));
    create_shortcut(&start_lnk, &exe, "", "Быстрый браузер с блокировщиком рекламы")
        .map_err(|e| format!("Не удалось создать ярлык в меню «Пуск»:\n{e}"))?;
    if opts.desktop {
        if let Some(desktop) = dirs::desktop_dir() {
            let _ = create_shortcut(&desktop.join(format!("{APP_NAME}.lnk")), &exe, "", "Rust Browser");
        }
    }

    progress(75, "Регистрирую программу в Windows…");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let reg = |e: std::io::Error| format!("Ошибка реестра: {e}");
    let (un, _) = hkcu.create_subkey(UNINSTALL_KEY).map_err(reg)?;
    let exe_s = exe.display().to_string();
    let un_s = uninstaller.display().to_string();
    un.set_value("DisplayName", &APP_NAME).map_err(reg)?;
    un.set_value("DisplayVersion", &VERSION).map_err(reg)?;
    un.set_value("Publisher", &"Rust Browser").map_err(reg)?;
    un.set_value("DisplayIcon", &format!("{exe_s},0")).map_err(reg)?;
    un.set_value("InstallLocation", &dir.display().to_string()).map_err(reg)?;
    un.set_value("UninstallString", &format!("\"{un_s}\" --uninstall")).map_err(reg)?;
    un.set_value("QuietUninstallString", &format!("\"{un_s}\" --uninstall --quiet")).map_err(reg)?;
    un.set_value("EstimatedSize", &((BROWSER_EXE.len() as u32 * 2) / 1024)).map_err(reg)?;
    un.set_value("NoModify", &1u32).map_err(reg)?;
    un.set_value("NoRepair", &1u32).map_err(reg)?;
    let (ap, _) = hkcu.create_subkey(APP_PATHS_KEY).map_err(reg)?;
    ap.set_value("", &exe_s).map_err(reg)?;
    ap.set_value("Path", &dir.display().to_string()).map_err(reg)?;

    if opts.register {
        progress(88, "Регистрирую как браузер…");
        register_browser(&hkcu, &exe_s).map_err(reg)?;
    }

    progress(100, "Готово");
    Ok(())
}

/// Регистрация в «Приложения по умолчанию» (http/https/.html) — только HKCU.
fn register_browser(hkcu: &RegKey, exe: &str) -> std::io::Result<()> {
    let open = format!("\"{exe}\" \"%1\"");
    let icon = format!("{exe},0");

    let (class, _) = hkcu.create_subkey(CLASS_KEY)?;
    class.set_value("", &format!("{APP_NAME} HTML Document"))?;
    class.set_value("FriendlyTypeName", &format!("{APP_NAME} HTML Document"))?;
    hkcu.create_subkey(format!(r"{CLASS_KEY}\DefaultIcon"))?.0.set_value("", &icon)?;
    hkcu.create_subkey(format!(r"{CLASS_KEY}\shell\open\command"))?.0.set_value("", &open)?;
    let (app, _) = hkcu.create_subkey(format!(r"{CLASS_KEY}\Application"))?;
    app.set_value("ApplicationName", &APP_NAME)?;
    app.set_value("ApplicationIcon", &icon)?;
    app.set_value("ApplicationDescription", &"Быстрый браузер с блокировщиком рекламы")?;

    let (client, _) = hkcu.create_subkey(CLIENT_KEY)?;
    client.set_value("", &APP_NAME)?;
    hkcu.create_subkey(format!(r"{CLIENT_KEY}\DefaultIcon"))?.0.set_value("", &icon)?;
    hkcu.create_subkey(format!(r"{CLIENT_KEY}\shell\open\command"))?.0.set_value("", &format!("\"{exe}\""))?;
    let (caps, _) = hkcu.create_subkey(format!(r"{CLIENT_KEY}\Capabilities"))?;
    caps.set_value("ApplicationName", &APP_NAME)?;
    caps.set_value("ApplicationIcon", &icon)?;
    caps.set_value("ApplicationDescription", &"Быстрый браузер с блокировщиком рекламы")?;
    let (urls, _) = hkcu.create_subkey(format!(r"{CLIENT_KEY}\Capabilities\URLAssociations"))?;
    urls.set_value("http", &PROG_ID)?;
    urls.set_value("https", &PROG_ID)?;
    let (files, _) = hkcu.create_subkey(format!(r"{CLIENT_KEY}\Capabilities\FileAssociations"))?;
    for ext in [".htm", ".html", ".shtml", ".xhtml", ".svg", ".pdf"] {
        files.set_value(ext, &PROG_ID)?;
    }
    hkcu.create_subkey(format!(r"{CLIENT_KEY}\Capabilities\StartMenu"))?.0.set_value("StartMenuInternet", &APP_ID)?;
    let (registered, _) = hkcu.create_subkey(r"Software\RegisteredApplications")?;
    registered.set_value(APP_ID, &format!(r"{CLIENT_KEY}\Capabilities"))?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

// ------------------------------------------------------------------ удаление

fn uninstall(quiet: bool) {
    // Папка из реестра принимается, только если там действительно лежат файлы браузера.
    let ours = |d: &Path| d.join(EXE_NAME).exists() || d.join("uninstall.exe").exists();
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let Some(dir) = installed_dir().filter(|d| ours(d)).or(here.filter(|d| ours(d))) else {
        if !quiet {
            message("Не найдена папка с установленным Rust Browser.", MB_OK | MB_ICONWARNING);
        }
        return;
    };
    if !quiet && message(&format!("Удалить {APP_NAME} с этого компьютера?"), MB_YESNO | MB_ICONQUESTION) != IDYES.0 {
        return;
    }
    // Браузер должен быть закрыт, иначе файл не удалить.
    let exe = dir.join(EXE_NAME);
    loop {
        match std::fs::remove_file(&exe) {
            Ok(()) => break,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) if !quiet => {
                if message("Rust Browser сейчас запущен. Закройте все его окна и нажмите «Повторить».", MB_RETRYCANCEL | MB_ICONWARNING) != IDRETRY.0 {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    let delete_data = !quiet
        && message(
            "Удалить также ваши данные: пароли, вкладки, журнал, закладки и настройки?\n\nНажмите «Нет», чтобы сохранить их для повторной установки.",
            MB_YESNO | MB_ICONQUESTION,
        ) == IDYES.0;

    let _ = std::fs::remove_file(start_menu_dir().join(format!("{APP_NAME}.lnk")));
    if let Some(desktop) = dirs::desktop_dir() {
        let _ = std::fs::remove_file(desktop.join(format!("{APP_NAME}.lnk")));
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for key in [UNINSTALL_KEY, APP_PATHS_KEY, CLIENT_KEY, CLASS_KEY] {
        let _ = hkcu.delete_subkey_all(key);
    }
    if let Ok(reg) = hkcu.open_subkey_with_flags(r"Software\RegisteredApplications", winreg::enums::KEY_SET_VALUE) {
        let _ = reg.delete_value(APP_ID);
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };

    if delete_data {
        if let Some(data) = dirs::data_local_dir().map(|d| d.join("RustBrowser")) {
            let _ = std::fs::remove_dir_all(data);
        }
    }
    if !quiet {
        message(&format!("{APP_NAME} удалён."), MB_OK | MB_ICONINFORMATION);
    }
    // uninstall.exe нельзя удалить, пока он работает: его удалит cmd через пару секунд после
    // выхода. Удаляются ТОЛЬКО файлы браузера; папка — только если в ней больше ничего нет
    // (rmdir без /s), чтобы никогда не стереть чужие файлы.
    let _ = Command::new("cmd.exe")
        .raw_arg(format!(
            "/C ping 127.0.0.1 -n 3 > nul & del /f /q \"{0}\\uninstall.exe\" & rmdir \"{0}\"",
            dir.display()
        ))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

// ------------------------------------------------------------------ окно установки

enum Msg {
    Ipc(String),
    Progress(u32, String),
    Done(Value),
    Error(String),
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let is_uninstaller = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().eq_ignore_ascii_case("uninstall")))
        .unwrap_or(false);
    if is_uninstaller || args.iter().any(|a| a == "--uninstall") {
        uninstall(args.iter().any(|a| a == "--quiet"));
        return;
    }
    // Тихая установка/обновление без окна: RustBrowserSetup.exe --silent [--desktop] [--no-register]
    if args.iter().any(|a| a == "--silent") {
        let opts = Options {
            dir: program_dir(&installed_dir().unwrap_or_else(default_dir)),
            desktop: args.iter().any(|a| a == "--desktop"),
            register: !args.iter().any(|a| a == "--no-register"),
        };
        if let Err(e) = install(&opts, &|_, _| {}) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if !webview2_installed() {
        let answer = message(
            "Для работы Rust Browser нужен компонент Microsoft Edge WebView2 Runtime (в Windows 11 он уже есть).\n\nОткрыть страницу загрузки Microsoft?",
            MB_YESNO | MB_ICONWARNING,
        );
        if answer == IDYES.0 {
            let _ = Command::new("explorer.exe").arg("https://go.microsoft.com/fwlink/p/?LinkId=2124703").spawn();
        }
        return;
    }

    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy: EventLoopProxy<Msg> = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title(format!("Установка {APP_NAME}"))
        .with_inner_size(LogicalSize::new(640.0, 560.0))
        .with_resizable(false)
        .with_maximizable(false)
        .with_theme(Some(tao::window::Theme::Dark))
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_taskbar_icon(Icon::from_resource(1, None).ok())
        .build(&event_loop)
        .expect("окно");

    // Данные WebView2 установщика — во временной папке, а не рядом с exe.
    let mut ctx = WebContext::new(Some(std::env::temp_dir().join("RustBrowserSetup")));
    let ipc_proxy = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_html(include_str!("ui.html"))
        .with_background_color((28, 27, 34, 255))
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(Msg::Ipc(req.into_body()));
        })
        .build(&window)
        .expect("WebView2");

    let mut finished: Option<Value> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            Event::UserEvent(Msg::Progress(pct, text)) => {
                let text = serde_json::to_string(&text).unwrap_or_default();
                let _ = webview.evaluate_script(&format!("window.__progress({pct}, {text})"));
            }
            Event::UserEvent(Msg::Error(text)) => {
                let text = serde_json::to_string(&text).unwrap_or_default();
                let _ = webview.evaluate_script(&format!("window.__error({text})"));
            }
            Event::UserEvent(Msg::Done(d)) => {
                let _ = webview.evaluate_script(&format!("window.__done({d})"));
                finished = Some(d);
            }
            Event::UserEvent(Msg::Ipc(body)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&body) else { return };
                match msg["cmd"].as_str().unwrap_or("") {
                    "ready" => {
                        let installed = installed_dir();
                        let dir = installed.clone().unwrap_or_else(default_dir);
                        let d = json!({ "version": VERSION, "dir": dir.display().to_string(), "installed": installed.is_some() });
                        let _ = webview.evaluate_script(&format!("window.__init({d})"));
                    }
                    "install" => {
                        let dir = msg["dir"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(default_dir);
                        let opts = Options {
                            dir: program_dir(&dir),
                            desktop: msg["desktop"].as_bool().unwrap_or(true),
                            register: msg["register"].as_bool().unwrap_or(true),
                        };
                        let launch = msg["launch"].as_bool().unwrap_or(true);
                        let proxy = proxy.clone();
                        // Установка — в отдельном потоке, чтобы окно и анимация не «замирали».
                        std::thread::spawn(move || {
                            let p = proxy.clone();
                            let progress = move |pct: u32, text: &str| {
                                let _ = p.send_event(Msg::Progress(pct, text.to_string()));
                                std::thread::sleep(std::time::Duration::from_millis(120));
                            };
                            match install(&opts, &progress) {
                                Ok(()) => {
                                    let d = json!({
                                        "dir": opts.dir.display().to_string(),
                                        "exe": opts.dir.join(EXE_NAME).display().to_string(),
                                        "desktop": opts.desktop, "register": opts.register, "launch": launch,
                                    });
                                    let _ = proxy.send_event(Msg::Done(d));
                                }
                                Err(e) => {
                                    let _ = proxy.send_event(Msg::Error(e));
                                }
                            }
                        });
                    }
                    "defaultBrowser" => {
                        // Windows не даёт программам менять браузер по умолчанию — открываем нужную страницу настроек.
                        let _ = Command::new("explorer.exe").arg("ms-settings:defaultapps?registeredAppUser=RustBrowser").spawn();
                    }
                    "finish" => {
                        if let Some(d) = &finished {
                            if d["launch"].as_bool() == Some(true) {
                                if let Some(exe) = d["exe"].as_str() {
                                    let _ = Command::new(exe).spawn();
                                }
                            }
                        }
                        *control_flow = ControlFlow::Exit;
                    }
                    "close" => *control_flow = ControlFlow::Exit,
                    _ => {}
                }
            }
            _ => {}
        }
    });
}

