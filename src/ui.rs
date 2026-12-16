//! Внутренние страницы (`rb://...` → `https://rb.localhost/...`), их отдача
//! из ресурсов .exe и работа с адресной строкой.

use std::borrow::Cow;

use wry::http::{Request, Response, header::CONTENT_TYPE};

use crate::settings::SearchEngine;

pub const INTERNAL_ORIGIN: &str = "https://rb.localhost";

const CONTENT_SCRIPT: &str = include_str!("../assets/content.js");

/// Файлы интерфейса, встроенные в .exe.
fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    const HTML: &str = "text/html; charset=utf-8";
    Some(match path {
        "/toolbar" => (include_bytes!("../assets/ui/toolbar.html"), HTML),
        "/menu" => (include_bytes!("../assets/ui/menu.html"), HTML),
        "/newtab" | "/" => (include_bytes!("../assets/ui/newtab.html"), HTML),
        "/settings" => (include_bytes!("../assets/ui/settings.html"), HTML),
        "/history" => (include_bytes!("../assets/ui/history.html"), HTML),
        "/passwords" => (include_bytes!("../assets/ui/passwords.html"), HTML),
        "/pwprompt" => (include_bytes!("../assets/ui/pwprompt.html"), HTML),
        "/shield" => (include_bytes!("../assets/ui/shield.html"), HTML),
        "/permission" => (include_bytes!("../assets/ui/permission.html"), HTML),
        "/certwarning" => (include_bytes!("../assets/ui/certwarning.html"), HTML),
        "/downloads" => (include_bytes!("../assets/ui/downloads.html"), HTML),
        "/common.css" => (include_bytes!("../assets/ui/common.css"), "text/css; charset=utf-8"),
        "/common.js" => (include_bytes!("../assets/ui/common.js"), "text/javascript; charset=utf-8"),
        _ => return None,
    })
}

/// Обработчик custom protocol `rb`. Отдаёт только встроенные файлы.
pub fn serve(req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    // Своя картинка для фона стартовой страницы: отдаётся из памяти профиля.
    if path == "/wallpaper" {
        return match crate::wallpaper::response() {
            Some((mime, bytes)) => Response::builder()
                .header(CONTENT_TYPE, mime)
                .header("X-Content-Type-Options", "nosniff")
                .header("Cache-Control", "private, max-age=31536000, immutable")
                .body(Cow::Owned(bytes))
                .unwrap(),
            None => Response::builder()
                .status(404)
                .header(CONTENT_TYPE, "text/plain; charset=utf-8")
                .body(Cow::Borrowed(&b"Not found"[..]))
                .unwrap(),
        };
    }
    match asset(path) {
        Some((body, mime)) => Response::builder()
            .header(CONTENT_TYPE, mime)
            // Внутренние страницы нельзя встраивать в чужие сайты (защита от clickjacking),
            // а их скрипты не могут ходить в сеть, подключать чужой код и отправлять формы.
            .header("X-Frame-Options", "DENY")
            .header("X-Content-Type-Options", "nosniff")
            .header("Referrer-Policy", "no-referrer")
            .header(
                "Content-Security-Policy",
                "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; \
                 img-src * data: blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; \
                 base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            )
            .header("Cache-Control", "no-cache")
            .body(Cow::Borrowed(body))
            .unwrap(),
        None => Response::builder()
            .status(404)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Cow::Borrowed(&b"Not found"[..]))
            .unwrap(),
    }
}

/// Часть адреса после `https://rb.localhost`, если это ДЕЙСТВИТЕЛЬНО внутренняя страница.
///
/// Безопасность: простой проверки «начинается с https://rb.localhost» недостаточно —
/// под неё подходят чужие сайты `https://rb.localhost.evil.com/` и
/// `https://rb.localhost@evil.com/`, и они получали бы права страницы настроек.
/// Поэтому сразу после хоста обязан идти конец адреса, `/`, `?` или `#`.
fn internal_rest(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(INTERNAL_ORIGIN)?;
    match rest.chars().next() {
        None | Some('/') | Some('?') | Some('#') => Some(rest),
        _ => None,
    }
}

pub fn is_internal(url: &str) -> bool {
    internal_rest(url).is_some()
}

/// `https://rb.localhost/settings#x` → `settings`
pub fn internal_page(url: &str) -> Option<&str> {
    let rest = internal_rest(url)?.trim_start_matches('/');
    Some(rest.split(['?', '#']).next().unwrap_or(""))
}

/// Хост сайта для правил блокировщика: `https://www.Example.com:8080/x` → `example.com`.
/// Для внутренних страниц и не-http адресов — пустая строка.
pub fn host_for_rules(url: &str) -> String {
    if is_internal(url) || !(url.starts_with("http://") || url.starts_with("https://")) {
        return String::new();
    }
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = auth.rsplit('@').next().unwrap_or(auth);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    host.trim_start_matches("www.").to_string()
}

/// Убирает «логин:пароль@» из адреса для показа: `https://google.com@evil.com/` → `https://evil.com/`.
fn strip_userinfo(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => url.to_string(),
    }
}

pub fn internal_url(page: &str) -> String {
    format!("{INTERNAL_ORIGIN}/{page}")
}

/// Как показывать адрес в адресной строке.
pub fn display_url(url: &str) -> String {
    match internal_page(url) {
        Some("newtab") | Some("") => String::new(),
        Some(_) => url.replacen(INTERNAL_ORIGIN, "rb:/", 1),
        None if url == "about:blank" => String::new(),
        None => strip_userinfo(url),
    }
}

/// Init-скрипт вкладки с текущими настройками.
///
/// `fp` — защита от отпечатков (`off` | `standard` | `strict`), `tp` — уровень
/// защиты от слежки (`off` | `standard` | `strict`), `dnt` — включён ли сигнал DNT/GPC.
pub fn content_script(s: &crate::settings::Settings) -> String {
    let fp = s.fp_level();
    let tp = match s.tracking_protection.as_str() {
        "strict" => "strict",
        "off" => "off",
        _ => "standard",
    };
    format!(
        "window.__rbCfg={{adblock:{},cookieBanners:{},passwords:{},fp:'{fp}',tp:'{tp}',dnt:{}}};\n{CONTENT_SCRIPT}",
        s.adblock,
        s.cookie_banners,
        s.save_passwords || s.autofill,
        s.dnt_active()
    )
}

/// Ввод адресной строки → URL: rb://…, адрес сайта или поисковый запрос.
pub fn normalize_input(input: &str, engine: SearchEngine, force_https: bool) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_lowercase();
    if let Some(page) = lower.strip_prefix("rb://") {
        return Some(internal_url(page));
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file:") {
        return Some(if force_https { force_https_url(s) } else { s.to_string() });
    }
    let looks_like_host = !s.contains(' ')
        && (s.contains('.') || lower.starts_with("localhost"))
        && !s.starts_with('.')
        && !s.ends_with('.');
    if looks_like_host {
        let scheme = if lower.starts_with("localhost") || lower.starts_with("127.") { "http" } else { "https" };
        return Some(format!("{scheme}://{s}"));
    }
    Some(engine.query_url(&url_encode(s)))
}

pub fn force_https_url(url: &str) -> String {
    https_upgrade(url).unwrap_or_else(|| url.to_string())
}

/// https-версия адреса, если его нужно «поднять» (локальные адреса не трогаем).
pub fn https_upgrade(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("HTTP://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let h = host.split(':').next().unwrap_or(host);
    let local = h == "localhost"
        || h.ends_with(".localhost")
        || h.starts_with("127.")
        || h.starts_with("192.168.")
        || h.starts_with("10.")
        || h.starts_with('[');
    if local { None } else { Some(format!("https://{rest}")) }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const NEWTAB_URL: &str = "https://rb.localhost/newtab";

    #[test]
    fn address_bar() {
        let ddg = SearchEngine::DuckDuckGo;
        assert_eq!(normalize_input("example.com", ddg, true).unwrap(), "https://example.com");
        assert_eq!(normalize_input("http://example.com/a", ddg, true).unwrap(), "https://example.com/a");
        assert_eq!(normalize_input("http://example.com/a", ddg, false).unwrap(), "http://example.com/a");
        assert_eq!(normalize_input("localhost:3000", ddg, true).unwrap(), "http://localhost:3000");
        assert_eq!(normalize_input("rust lang", ddg, true).unwrap(), "https://noai.duckduckgo.com/?q=rust+lang");
        assert_eq!(normalize_input("rust", SearchEngine::Google, true).unwrap(), "https://www.google.com/search?udm=14&q=rust");
        assert_eq!(normalize_input("rb://settings", ddg, true).unwrap(), "https://rb.localhost/settings");
        assert!(normalize_input("  ", ddg, true).is_none());
    }

    #[test]
    fn internal_pages() {
        assert_eq!(display_url(NEWTAB_URL), "");
        assert_eq!(display_url("https://rb.localhost/settings#memory"), "rb://settings#memory");
        assert_eq!(internal_page("https://rb.localhost/settings#memory"), Some("settings"));
        assert!(asset("/toolbar").is_some() && asset("/../secret").is_none());
    }

    #[test]
    fn fake_internal_pages_are_not_trusted() {
        assert!(is_internal("https://rb.localhost/settings"));
        assert!(is_internal("https://rb.localhost"));
        assert!(is_internal("https://rb.localhost?x"));
        for evil in [
            "https://rb.localhost.evil.com/settings",
            "https://rb.localhost@evil.com/settings",
            "https://rb.localhost:443@evil.com/passwords",
            "https://rb.localhost-evil.com/",
            "https://rb.localhostevil.com/",
            "http://rb.localhost/settings",
        ] {
            assert!(!is_internal(evil), "{evil} не должен считаться внутренним");
            assert_eq!(internal_page(evil), None, "{evil}");
        }
        assert_eq!(display_url("https://rb.localhost@example.com/"), "https://example.com/");
        assert_eq!(display_url("https://google.com:pass@evil.com/x?a=b@c"), "https://evil.com/x?a=b@c");
    }
}
