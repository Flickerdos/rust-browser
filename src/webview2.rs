//! Прямая работа с WebView2 (COM) там, где wry не даёт нужного API:
//! * сетевой фильтр рекламы (`WebResourceRequested`);
//! * внедрение скриптлетов uBO до скриптов страницы;
//! * полноэкранный режим для видео;
//! * сохранение паролей и автозаполнение;
//! * очистка данных без удаления паролей;
//! * подсчёт памяти всех процессов WebView2.
//! * запросы разрешений (камера, микрофон, геолокация…) и предупреждение о неверных сертификатах.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, RwLock},
};

use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler, BytesReceivedChangedEventHandler,
    ClearBrowsingDataCompletedHandler, ContainsFullScreenElementChangedEventHandler, DownloadStartingEventHandler,
    GetCookiesCompletedHandler, Microsoft::Web::WebView2::Win32::*, PermissionRequestedEventHandler,
    ServerCertificateErrorDetectedEventHandler, StateChangedEventHandler, TrySuspendCompletedHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT},
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                WaitForSingleObject,
            },
        },
    },
    core::{BOOL, HSTRING, Interface, PWSTR},
};
use wry::{WebView, WebViewExtWindows};

use crate::adblocker::{AdBlocker, Verdict};

fn request_type(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "fetch",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_CSP_VIOLATION_REPORT => "csp_report",
        _ => "other",
    }
}

fn read_pwstr(f: impl FnOnce(&mut PWSTR) -> windows::core::Result<()>) -> windows::core::Result<String> {
    let mut p = PWSTR::null();
    f(&mut p)?;
    Ok(take_pwstr(p))
}

/// Сетевой фильтр: блокирует рекламу/трекеры до того, как запрос уйдёт в сеть.
///
/// Заодно при включённом `dnt` добавляет к каждому http(s)-запросу заголовки
/// `DNT: 1` и `Sec-GPC: 1` (как «Сигнал «не отслеживать»» в Firefox).
pub fn install_request_filter(
    webview: &WebView,
    blocker: AdBlocker,
    dnt: crate::settings::SharedFlag,
    on_block: impl Fn() + 'static,
) -> windows::core::Result<()> {
    let core = webview.webview();
    let env = webview.environment();
    unsafe {
        let filter = HSTRING::from("*");
        match core.cast::<ICoreWebView2_22>() {
            Ok(core22) => core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => core.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
        }

        let mut token = 0i64;
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else { return Ok(()) };
                let request = args.Request()?;
                let url = read_pwstr(|p| request.Uri(p))?;
                if !(url.starts_with("http") || url.starts_with("ws")) || crate::ui::is_internal(&url) {
                    return Ok(());
                }
                if url.starts_with("http") {
                    if let Ok(headers) = request.Headers() {
                        let dnt_on = dnt.get();
                        for (name, value) in [("DNT", "1"), ("Sec-GPC", "1")] {
                            let h = HSTRING::from(name);
                            if dnt_on {
                                let _ = headers.SetHeader(&h, &HSTRING::from(value));
                            } else {
                                let _ = headers.RemoveHeader(&h);
                            }
                        }
                    }
                }
                if !blocker.is_enabled() {
                    return Ok(());
                }
                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                args.ResourceContext(&mut ctx)?;
                if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                    return Ok(());
                }
                let method = read_pwstr(|p| request.Method(p))?;
                let source = match &sender {
                    Some(s) => read_pwstr(|p| s.Source(p))?,
                    None => String::new(),
                };
                match blocker.check(&url, &source, request_type(ctx), &method) {
                    Verdict::Allow => {}
                    Verdict::Block => {
                        let response = env.CreateWebResourceResponse(
                            None,
                            403,
                            &HSTRING::from("Blocked by RustBrowser"),
                            &HSTRING::new(),
                        )?;
                        args.SetResponse(&response)?;
                        on_block();
                    }
                    Verdict::Redirect { mime, body } => {
                        // `$redirect`: странице отдаётся безвредная «пустышка» вместо рекламного файла.
                        let stream = windows::Win32::UI::Shell::SHCreateMemStream(Some(&body));
                        let headers = HSTRING::from(format!(
                            "Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"
                        ));
                        let response = env.CreateWebResourceResponse(stream.as_ref(), 200, &HSTRING::from("OK"), &headers)?;
                        args.SetResponse(&response)?;
                        on_block();
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Слот для скрипта «начала документа» вкладки (скриптлеты для текущего сайта).
/// Хранит ID зарегистрированного скрипта, чтобы заменить его при переходе на другой сайт.
#[derive(Clone, Default)]
pub struct ScriptSlot(Rc<RefCell<Option<String>>>, Rc<RefCell<String>>, Rc<std::cell::Cell<u64>>);

/// Заменяет скрипт, выполняемый при создании каждого документа вкладки.
/// Вызывается на `NavigationStarting`, поэтому скрипт успевает зарегистрироваться
/// раньше, чем придёт ответ сервера и начнут выполняться скрипты страницы.
pub fn set_document_start_script(webview: &WebView, slot: &ScriptSlot, js: &str) {
    let core = webview.webview();
    unsafe {
        if let Some(old) = slot.0.borrow_mut().take() {
            let _ = core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
        }
        *slot.1.borrow_mut() = js.to_string();
        if js.is_empty() {
            slot.2.set(slot.2.get().wrapping_add(1));
            return;
        }
        // Поколение: если за время асинхронной регистрации скрипт успели заменить ещё раз,
        // опоздавший старый скрипт сразу удаляется, а не остаётся висеть во вкладке.
        let generation = slot.2.get().wrapping_add(1);
        slot.2.set(generation);
        let slot = slot.clone();
        let core2 = core.clone();
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            if result.is_ok() {
                if slot.2.get() == generation {
                    *slot.0.borrow_mut() = Some(id);
                } else {
                    let _ = core2.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
                }
            }
            Ok(())
        }));
        let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(js), &handler);
    }
}

/// Запасной путь: регистрация скрипта асинхронная, и при быстрой загрузке (перезагрузка,
/// кеш) документ может появиться раньше неё. Тогда скрипт выполняется в начале загрузки
/// содержимого; от повторного запуска его защищает метка внутри самого скрипта.
pub fn ensure_document_start_script(webview: &WebView, slot: &ScriptSlot) {
    let js = slot.1.borrow();
    if !js.is_empty() {
        let _ = webview.evaluate_script(&js);
    }
}

/// Горячие клавиши браузера (Ctrl+T, Ctrl+W, Ctrl+N…) — ловятся движком WebView2.
///
/// Безопасность: раньше страница сама сообщала «нажали Ctrl+N», и любой сайт мог
/// подделать это сообщение (бесконечно открывать окна, закрыть браузер, открыть Проводник).
/// `AcceleratorKeyPressed` вызывается только настоящим нажатием клавиши.
pub fn on_accelerator(webview: &WebView, cb: impl Fn(&'static str) + 'static) -> windows::core::Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F11, VK_MENU, VK_SHIFT, VK_TAB};
    let controller = webview.controller();
    let mut token = 0i64;
    unsafe {
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                args.PhysicalKeyStatus(&mut status)?;
                let down = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
                let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
                let key = match (ctrl, shift, alt, vk) {
                    (true, false, false, 0x54) => "newTab",        // Ctrl+T
                    (true, false, false, 0x57) => "closeTab",      // Ctrl+W
                    (true, false, false, 0x4C) => "focusAddress",  // Ctrl+L
                    (true, false, false, 0x46) => "find",          // Ctrl+F
                    (true, false, false, 0x4E) => "newWindow",     // Ctrl+N
                    (true, false, false, 0x48) => "history",       // Ctrl+H
                    (true, false, false, 0x44) => "favorite",      // Ctrl+D
                    (true, false, false, 0x4A) => "downloads",     // Ctrl+J
                    (true, true, false, 0x50) => "privateWindow",  // Ctrl+Shift+P
                    (true, true, false, 0x51) => "exit",           // Ctrl+Shift+Q
                    (true, false, false, k) if k == VK_TAB.0 as u32 => "nextTab",
                    (true, true, false, k) if k == VK_TAB.0 as u32 => "prevTab",
                    (false, false, false, k) if k == VK_F11.0 as u32 => "fullscreen",
                    _ => return Ok(()),
                };
                args.SetHandled(true)?;
                // Зажатая клавиша не должна открывать десятки окон/вкладок.
                if status.WasKeyDown.as_bool() && !matches!(key, "nextTab" | "prevTab") {
                    return Ok(());
                }
                cb(key);
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Защита Microsoft Defender SmartScreen от фишинга и вредоносных загрузок.
pub fn set_smartscreen(webview: &WebView, on: bool) {
    unsafe {
        if let Ok(s8) = webview.webview().Settings().and_then(|s| s.cast::<ICoreWebView2Settings8>()) {
            let _ = s8.SetIsReputationCheckingRequired(on);
        }
    }
}

/// Полноэкранный режим: страница (видео) запросила/отменила fullscreen.
pub fn on_fullscreen_changed(webview: &WebView, cb: impl Fn(bool) + 'static) -> windows::core::Result<()> {
    let core = webview.webview();
    let mut token = 0i64;
    unsafe {
        core.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(s) = sender {
                    let mut full = BOOL::default();
                    s.ContainsFullScreenElement(&mut full)?;
                    cb(full.as_bool());
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Сохранение паролей (встроенный менеджер паролей Edge/WebView2) и автозаполнение форм.
pub fn configure_autofill(webview: &WebView, passwords: bool, autofill: bool) {
    unsafe {
        if let Ok(settings) = webview.webview().Settings() {
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = s4.SetIsPasswordAutosaveEnabled(passwords);
                let _ = s4.SetIsGeneralAutofillEnabled(autofill);
            }
        }
    }
}

/// Можно ли перейти назад / вперёд (для кнопок панели).
pub fn can_go(webview: &WebView) -> (bool, bool) {
    let core = webview.webview();
    let (mut back, mut fwd) = (BOOL::default(), BOOL::default());
    unsafe {
        let _ = core.CanGoBack(&mut back);
        let _ = core.CanGoForward(&mut fwd);
    }
    (back.as_bool(), fwd.as_bool())
}

/// «Заморозить» скрытую вкладку: WebView2 останавливает скрипты и таймеры и
/// отдаёт часть памяти системе. Размораживается сама, когда вкладку покажут.
pub fn try_suspend(webview: &WebView) {
    if let Ok(core3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            let mut suspended = BOOL::default();
            if core3.IsSuspended(&mut suspended).is_ok() && suspended.as_bool() {
                return;
            }
            let _ = core3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}

pub fn resume(webview: &WebView) {
    if let Ok(core3) = webview.webview().cast::<ICoreWebView2_3>() {
        unsafe {
            let _ = core3.Resume();
        }
    }
}

/// Остановить загрузку страницы.
pub fn stop(webview: &WebView) {
    unsafe {
        let _ = webview.webview().Stop();
    }
}

fn profile2(webview: &WebView) -> Option<ICoreWebView2Profile2> {
    unsafe {
        webview
            .webview()
            .cast::<ICoreWebView2_13>()
            .ok()?
            .Profile()
            .ok()?
            .cast::<ICoreWebView2Profile2>()
            .ok()
    }
}

/// Какие данные чистить.
pub enum ClearKind {
    /// cookie, кеш, хранилища, история — но НЕ пароли и автозаполнение.
    SiteData,
    /// Только сохранённые пароли.
    Passwords,
}

/// Очищает данные профиля. `wait` — дождаться завершения (используется при выходе).
pub fn clear_data(webview: &WebView, kind: ClearKind, wait: bool) {
    let Some(profile) = profile2(webview) else {
        let _ = webview.clear_all_browsing_data();
        return;
    };
    let kinds = match kind {
        ClearKind::SiteData => COREWEBVIEW2_BROWSING_DATA_KINDS(
            COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_PROFILE.0
                & !(COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0),
        ),
        ClearKind::Passwords => COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE,
    };
    if wait {
        let _ = ClearBrowsingDataCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe { profile.ClearBrowsingData(kinds, &handler).map_err(Into::into) }),
            Box::new(|e| e),
        );
    } else {
        unsafe {
            let _ = profile.ClearBrowsingData(kinds, &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))));
        }
    }
}

/// Выключить/включить звук вкладки (на уровне браузера, как «Отключить звук вкладки» в Firefox).
pub fn set_muted(webview: &WebView, muted: bool) {
    if let Ok(core8) = webview.webview().cast::<ICoreWebView2_8>() {
        unsafe {
            let _ = core8.SetIsMuted(muted);
        }
    }
}

/// Играет ли сейчас на странице звук.
pub fn is_playing_audio(webview: &WebView) -> bool {
    let Ok(core8) = webview.webview().cast::<ICoreWebView2_8>() else { return false };
    let mut playing = BOOL::default();
    unsafe { core8.IsDocumentPlayingAudio(&mut playing).is_ok() && playing.as_bool() }
}

fn private_mb(pid: u32) -> Option<f64> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let ok = K32GetProcessMemoryInfo(
            h,
            &mut c as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
        .as_bool();
        let _ = CloseHandle(h);
        ok.then(|| c.PrivateUsage as f64 / (1024.0 * 1024.0))
    }
}

/// Сколько памяти (private bytes) занимают браузер и все его процессы WebView2.
/// Возвращает (МБ, число процессов).
pub fn memory_usage(webview: &WebView) -> (f64, usize) {
    let mut total = unsafe { private_mb(GetCurrentProcessId()) }.unwrap_or(0.0);
    let mut count = 1;
    unsafe {
        let infos = webview
            .environment()
            .cast::<ICoreWebView2Environment8>()
            .ok()
            .and_then(|env| env.GetProcessInfos().ok());
        if let Some(infos) = infos {
            let mut n = 0u32;
            let _ = infos.Count(&mut n);
            for i in 0..n {
                let Ok(info) = infos.GetValueAtIndex(i) else { continue };
                let mut pid = 0i32;
                if info.ProcessId(&mut pid).is_ok() {
                    if let Some(mb) = private_mb(pid as u32) {
                        total += mb;
                        count += 1;
                    }
                }
            }
        }
    }
    (total, count)
}

// ------------------------------------------------------------------ сеансовые cookie

/// Сеансовая cookie (без срока годности). WebView2 удаляет такие при выходе, а Firefox/Chrome
/// при восстановлении вкладок сохраняют — из-за этого «слетали» входы на многих сайтах.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SessionCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    secure: bool,
    http_only: bool,
    same_site: i32,
}

fn cookie_manager(webview: &WebView) -> Option<ICoreWebView2CookieManager> {
    unsafe { webview.webview().cast::<ICoreWebView2_2>().ok()?.CookieManager().ok() }
}

/// Все сеансовые cookie профиля (ждёт ответа WebView2 — вызывается при выходе).
pub fn session_cookies(webview: &WebView) -> Vec<SessionCookie> {
    let Some(manager) = cookie_manager(webview) else { return vec![] };
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = GetCookiesCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe { manager.GetCookies(&HSTRING::new(), &handler).map_err(Into::into) }),
        Box::new(move |result, list| {
            let _ = tx.send(list.filter(|_| result.is_ok()));
            Ok(())
        }),
    );
    let Ok(Some(list)) = rx.try_recv() else { return vec![] };
    let mut out = Vec::new();
    unsafe {
        let mut n = 0u32;
        let _ = list.Count(&mut n);
        for i in 0..n {
            let Ok(c) = list.GetValueAtIndex(i) else { continue };
            let mut session = BOOL::default();
            if c.IsSession(&mut session).is_err() || !session.as_bool() {
                continue;
            }
            let (mut secure, mut http_only) = (BOOL::default(), BOOL::default());
            let mut same_site = COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX;
            let _ = c.IsSecure(&mut secure);
            let _ = c.IsHttpOnly(&mut http_only);
            let _ = c.SameSite(&mut same_site);
            let (Ok(name), Ok(value), Ok(domain), Ok(path)) = (
                read_pwstr(|p| c.Name(p)),
                read_pwstr(|p| c.Value(p)),
                read_pwstr(|p| c.Domain(p)),
                read_pwstr(|p| c.Path(p)),
            ) else {
                continue;
            };
            out.push(SessionCookie {
                name,
                value,
                domain,
                path,
                secure: secure.as_bool(),
                http_only: http_only.as_bool(),
                same_site: same_site.0,
            });
        }
    }
    out
}

/// Вернуть сохранённые сеансовые cookie (остаются сеансовыми — до следующего выхода).
pub fn restore_session_cookies(webview: &WebView, cookies: &[SessionCookie]) -> usize {
    let Some(manager) = cookie_manager(webview) else { return 0 };
    let mut restored = 0;
    unsafe {
        for c in cookies {
            let Ok(cookie) = manager.CreateCookie(
                &HSTRING::from(c.name.as_str()),
                &HSTRING::from(c.value.as_str()),
                &HSTRING::from(c.domain.as_str()),
                &HSTRING::from(c.path.as_str()),
            ) else {
                continue;
            };
            let _ = cookie.SetIsSecure(c.secure);
            let _ = cookie.SetIsHttpOnly(c.http_only);
            let _ = cookie.SetSameSite(COREWEBVIEW2_COOKIE_SAME_SITE_KIND(c.same_site));
            if manager.AddOrUpdateCookie(&cookie).is_ok() {
                restored += 1;
            }
        }
    }
    restored
}

// ------------------------------------------------------------------ загрузки

use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

/// Идентификаторы загрузок уникальны между запусками: время в миллисекундах
/// плюс счётчик, чтобы не совпасть с записями из сохранённой истории.
static NEXT_DOWNLOAD_ID: AtomicU64 = AtomicU64::new(1);

fn next_download_id() -> u64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let n = NEXT_DOWNLOAD_ID.fetch_add(1, AtomicOrdering::Relaxed) % 1000;
    (ms.saturating_mul(1000).saturating_add(n)) | 1
}

thread_local! {
    /// Активные загрузки: id → операция WebView2 (для отмены из панели).
    static DL_OPS: RefCell<HashMap<u64, ICoreWebView2DownloadOperation>> = RefCell::new(HashMap::new());
}

fn interrupt_text(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "Отменено",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => "Приостановлено",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => "Браузер закрывается",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => "Нет доступа к файлу",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "Недостаточно места на диске",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => "Слишком длинное имя файла",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => "Файл слишком большой",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY => "Заблокировано политикой",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS => "Файл заблокирован SmartScreen",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => "Проверка безопасности не пройдена",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => "Нет подключения к сети",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => "Сеть не отвечает",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN => "Сервер недоступен",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM => "Ошибка сертификата сервера",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => "Сервер прислал не весь файл",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED => "Требуется вход на сайте",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => "Сервер запретил загрузку",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED => "Ошибка сервера",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED => "Ошибка сети",
        _ => "Загрузка прервана",
    }
}

fn download_snapshot(id: u64, op: &ICoreWebView2DownloadOperation) -> crate::downloads::Snapshot {
    let mut received = 0i64;
    let mut total = 0i64;
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
    let (url, path) = unsafe {
        let url = read_pwstr(|p| op.Uri(p)).unwrap_or_default();
        let path = read_pwstr(|p| op.ResultFilePath(p)).unwrap_or_default();
        let _ = op.BytesReceived(&mut received);
        let _ = op.TotalBytesToReceive(&mut total);
        let _ = op.State(&mut state);
        if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            let _ = op.InterruptReason(&mut reason);
        }
        (url, path)
    };
    let (state, error) = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
        ("done", String::new())
    } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
        let text = interrupt_text(reason).to_string();
        if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
            ("cancelled", text)
        } else {
            ("error", text)
        }
    } else {
        ("progress", String::new())
    };
    crate::downloads::Snapshot { id, url, path, received, total, state, error }
}

fn emit_download(id: u64, cb: &Rc<dyn Fn(crate::downloads::Snapshot)>, op: &ICoreWebView2DownloadOperation) {
    let snap = download_snapshot(id, op);
    if snap.state != "progress" {
        DL_OPS.with(|m| {
            m.borrow_mut().remove(&id);
        });
    }
    cb(snap);
}

/// Перехват загрузок WebView2: стандартное окно загрузок скрывается, прогресс
/// идёт в панель браузера. `cb` получает снимок при старте и на каждом изменении.
pub fn on_download_starting(webview: &WebView, cb: impl Fn(crate::downloads::Snapshot) + 'static) -> windows::core::Result<()> {
    let core = webview.webview();
    let core4 = core.cast::<ICoreWebView2_4>()?;
    let cb: Rc<dyn Fn(crate::downloads::Snapshot)> = Rc::new(cb);
    let mut token = 0i64;
    unsafe {
        core4.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let Ok(op) = args.DownloadOperation() else { return Ok(()) };
                let id = next_download_id();
                DL_OPS.with(|m| {
                    m.borrow_mut().insert(id, op.clone());
                });
                let mut tok = 0i64;
                let cb_bytes = cb.clone();
                let _ = op.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |sender, _| {
                        if let Some(op) = sender {
                            emit_download(id, &cb_bytes, &op);
                        }
                        Ok(())
                    })),
                    &mut tok,
                );
                let mut tok = 0i64;
                let cb_state = cb.clone();
                let _ = op.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |sender, _| {
                        if let Some(op) = sender {
                            emit_download(id, &cb_state, &op);
                        }
                        Ok(())
                    })),
                    &mut tok,
                );
                // Своё окно не показываем — прогресс рисует панель загрузок.
                let _ = args.SetHandled(true);
                emit_download(id, &cb, &op);
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Отменить активную загрузку (состояние придёт событием `StateChanged`).
pub fn cancel_download(id: u64) {
    DL_OPS.with(|m| {
        if let Some(op) = m.borrow().get(&id) {
            unsafe {
                let _ = op.Cancel();
            }
        }
    });
}

// ------------------------------------------------------------------ разрешения и сертификаты

thread_local! {
    /// Отложенные запросы разрешений: id → (событие, deferral).
    static PENDING_PERMS: RefCell<HashMap<u32, (ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)>> =
        RefCell::new(HashMap::new());
    /// Отложенные предупреждения о сертификате: id → (событие, deferral).
    static PENDING_CERTS: RefCell<HashMap<u32, (ICoreWebView2ServerCertificateErrorDetectedEventArgs, ICoreWebView2Deferral)>> =
        RefCell::new(HashMap::new());
    /// Источники, для которых пользователь в этом сеансе согласился на неверный сертификат.
    static CERT_ALLOWED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static NEXT_PROMPT_ID: Cell<u32> = const { Cell::new(1) };
}

fn next_prompt_id() -> u32 {
    NEXT_PROMPT_ID.with(|c| {
        let id = c.get();
        c.set(id.wrapping_add(1).max(1));
        id
    })
}

/// `https://User@Host:443/x` → `https://host` (схема и хост в нижнем регистре).
fn origin_of(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return String::new() };
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.rsplit('@').next().unwrap_or(auth).to_ascii_lowercase();
    let scheme = scheme.to_ascii_lowercase();
    let host = if scheme == "https" { host.trim_end_matches(":443") } else { &host };
    let host = if scheme == "http" { host.trim_end_matches(":80") } else { host };
    format!("{scheme}://{host}")
}

fn permission_name(kind: COREWEBVIEW2_PERMISSION_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "microphone",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "geolocation",
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notifications",
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => "midi",
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => "downloads",
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => "sensors",
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => "files",
        _ => "other",
    }
}

/// `SetHandled` живёт в интерфейсе `…PermissionRequestedEventArgs2` (WebView2 ≥ 1.0.1210).
fn permission_handled(args: &ICoreWebView2PermissionRequestedEventArgs, handled: bool) {
    if let Ok(a2) = args.cast::<ICoreWebView2PermissionRequestedEventArgs2>() {
        unsafe {
            let _ = a2.SetHandled(handled);
        }
    }
}

/// Запросы разрешений сайтов (камера, микрофон, геолокация, уведомления, буфер обмена…).
///
/// Как в Firefox: по умолчанию ничего не разрешается молча. Постоянные разрешения
/// хранятся в настройках (`permission_allow`), на каждый новый запрос пользователь
/// отвечает во всплывающем окне. Автовоспроизведение и локальные шрифты не спрашиваем.
pub fn on_permission_requested(
    webview: &WebView,
    allowed: Arc<RwLock<HashSet<String>>>,
    cb: impl Fn(u32, String, &'static str) + 'static,
) -> windows::core::Result<()> {
    let core = webview.webview();
    let mut token = 0i64;
    unsafe {
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                let _ = args.PermissionKind(&mut kind);
                let url = read_pwstr(|p| args.Uri(p)).unwrap_or_default();
                let deny = || {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                    permission_handled(&args, true);
                };
                if crate::ui::is_internal(&url) || !(url.starts_with("https://") || url.starts_with("http://")) {
                    deny();
                    return Ok(());
                }
                match kind {
                    COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY | COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => {
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                        permission_handled(&args, true);
                        return Ok(());
                    }
                    COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION => {
                        deny();
                        return Ok(());
                    }
                    _ => {}
                }
                let origin = origin_of(&url);
                let name = permission_name(kind);
                let key = format!("{name}|{origin}");
                if allowed.read().is_ok_and(|set| set.contains(&key)) {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                    permission_handled(&args, true);
                    return Ok(());
                }
                let Ok(deferral) = args.GetDeferral() else {
                    deny();
                    return Ok(());
                };
                let id = next_prompt_id();
                PENDING_PERMS.with(|m| m.borrow_mut().insert(id, (args, deferral)));
                cb(id, origin, name);
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Ответ пользователя на запрос разрешения (Allow/Deny) и завершение отложенного запроса.
pub fn resolve_permission(id: u32, allow: bool) {
    let item = PENDING_PERMS.with(|m| m.borrow_mut().remove(&id));
    if let Some((args, deferral)) = item {
        unsafe {
            let _ = args.SetState(if allow {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW
            } else {
                COREWEBVIEW2_PERMISSION_STATE_DENY
            });
            permission_handled(&args, true);
            let _ = deferral.Complete();
        }
    }
}

fn cert_error_text(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT => {
            "Имя в сертификате не совпадает с адресом сайта"
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED => "Срок действия сертификата истёк",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => "Сертификат недействителен",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED => "Сертификат отозван",
        _ => "Ошибка проверки сертификата",
    }
}

/// Неверный или просроченный сертификат (как предупреждение Firefox «Опасный сертификат»).
/// Соединение не открывается, пока пользователь не решит: событие откладывается и
/// передаётся в интерфейс; `resolve_certificate` разрешает или отменяет переход.
pub fn on_certificate_error(
    webview: &WebView,
    cb: impl Fn(u32, String, String, String) + 'static,
) -> windows::core::Result<()> {
    let core = webview.webview();
    let core14 = core.cast::<ICoreWebView2_14>()?;
    let mut token = 0i64;
    unsafe {
        core14.add_ServerCertificateErrorDetected(
            &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let url = read_pwstr(|p| args.RequestUri(p)).unwrap_or_default();
                let origin = origin_of(&url);
                if CERT_ALLOWED.with(|s| s.borrow().contains(&origin)) {
                    let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                    return Ok(());
                }
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                let _ = args.ErrorStatus(&mut status);
                let Ok(deferral) = args.GetDeferral() else {
                    let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL);
                    return Ok(());
                };
                let id = next_prompt_id();
                PENDING_CERTS.with(|m| m.borrow_mut().insert(id, (args, deferral)));
                cb(id, url, origin, cert_error_text(status).to_string());
                Ok(())
            })),
            &mut token,
        )
    }
}

/// Решение по предупреждению о сертификате. `allow = true` — открыть сайт в этом сеансе.
pub fn resolve_certificate(id: u32, allow: bool) {
    let item = PENDING_CERTS.with(|m| m.borrow_mut().remove(&id));
    if let Some((args, deferral)) = item {
        unsafe {
            if allow {
                let url = read_pwstr(|p| args.RequestUri(p)).unwrap_or_default();
                let origin = origin_of(&url);
                if !origin.is_empty() {
                    CERT_ALLOWED.with(|s| {
                        s.borrow_mut().insert(origin);
                    });
                }
                let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
            } else {
                let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL);
            }
            let _ = deferral.Complete();
        }
    }
}

/// Жив ли процесс с таким PID.
pub fn process_alive(pid: u32) -> bool {
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(h) => {
                let still_running = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(h);
                still_running
            }
            Err(_) => false,
        }
    }
}

/// Ждёт завершения процесса (используется при перезапуске браузера).
pub fn wait_for_process_exit(pid: u32, timeout_ms: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(h, timeout_ms);
            let _ = CloseHandle(h);
        }
    }
}
