//! Менеджер паролей.
//!
//! * Хранилище `%LOCALAPPDATA%\RustBrowser\passwords.dat` зашифровано Windows DPAPI
//!   (как в Chrome/Edge): расшифровать его может только этот пользователь Windows.
//! * Импорт CSV из Firefox (about:logins → «Экспорт паролей») и Chrome/Edge.
//! * Экспорт в CSV (формат Firefox).

use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    /// `https://example.com` (схема + хост + порт).
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub last_used: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct VaultData {
    credentials: Vec<Credential>,
    /// Сайты, для которых пользователь выбрал «Никогда не сохранять».
    never: Vec<String>,
}

pub struct Vault {
    data: VaultData,
    read_only: bool,
}

#[derive(Debug, PartialEq)]
pub enum SaveCheck {
    /// Такой логин уже сохранён с тем же паролем.
    Known,
    /// Новый логин.
    New,
    /// Логин есть, но пароль другой.
    Changed,
    /// Сайт в списке «никогда».
    Never,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// `https://login.example.com/path?x` → `https://login.example.com`
pub fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

// ------------------------------------------------------------------ DPAPI

pub(crate) fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let ok = if protect {
            CryptProtectData(&input, windows::core::w!("RustBrowser passwords"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        ok.ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(bytes)
    }
}

impl Vault {
    fn path() -> PathBuf {
        crate::data_dir().join("passwords.dat")
    }

    pub fn load(read_only: bool) -> Self {
        let data = std::fs::read(Self::path())
            .ok()
            .and_then(|enc| dpapi(&enc, false))
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default();
        Self { data, read_only }
    }

    fn save(&self) {
        if self.read_only {
            return;
        }
        let Ok(plain) = serde_json::to_vec(&self.data) else { return };
        if let Some(enc) = dpapi(&plain, true) {
            let path = Self::path();
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, enc).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn all(&self) -> &[Credential] {
        &self.data.credentials
    }

    pub fn for_origin(&self, origin: &str) -> Vec<&Credential> {
        let mut v: Vec<&Credential> = self.data.credentials.iter().filter(|c| c.origin == origin).collect();
        v.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        v
    }

    pub fn get(&self, origin: &str, username: &str) -> Option<&Credential> {
        self.data.credentials.iter().find(|c| c.origin == origin && c.username == username)
    }

    pub fn check(&self, origin: &str, username: &str, password: &str) -> SaveCheck {
        if self.data.never.iter().any(|n| n == origin) {
            return SaveCheck::Never;
        }
        match self.get(origin, username) {
            Some(c) if c.password == password => SaveCheck::Known,
            Some(_) => SaveCheck::Changed,
            None => SaveCheck::New,
        }
    }

    pub fn upsert(&mut self, origin: &str, username: &str, password: &str) {
        let t = now();
        match self.data.credentials.iter_mut().find(|c| c.origin == origin && c.username == username) {
            Some(c) => {
                c.password = password.to_string();
                c.last_used = t;
            }
            None => self.data.credentials.push(Credential {
                origin: origin.into(),
                username: username.into(),
                password: password.into(),
                created: t,
                last_used: t,
            }),
        }
        self.save();
    }

    pub fn touch(&mut self, origin: &str, username: &str) {
        if let Some(c) = self.data.credentials.iter_mut().find(|c| c.origin == origin && c.username == username) {
            c.last_used = now();
            self.save();
        }
    }

    pub fn remove(&mut self, origin: &str, username: &str) {
        self.data.credentials.retain(|c| !(c.origin == origin && c.username == username));
        self.save();
    }

    pub fn never_for(&mut self, origin: &str) {
        if !self.data.never.iter().any(|n| n == origin) {
            self.data.never.push(origin.into());
            self.save();
        }
    }

    pub fn clear(&mut self) {
        self.data = VaultData::default();
        self.save();
    }

    // -------------------------------------------------------------- CSV

    /// Импорт CSV Firefox (`url,username,password,...`) или Chrome/Edge (`name,url,username,password,note`).
    /// Возвращает (добавлено, обновлено, пропущено).
    pub fn import_csv(&mut self, text: &str) -> Result<(usize, usize, usize), String> {
        let rows = parse_csv(text.trim_start_matches('\u{feff}'));
        let Some(header) = rows.first() else { return Err("файл пустой".into()) };
        let col = |names: &[&str]| header.iter().position(|h| names.iter().any(|n| h.trim().eq_ignore_ascii_case(n)));
        let (Some(url_i), Some(user_i), Some(pass_i)) = (
            col(&["url", "origin", "hostname", "login_uri", "website"]),
            col(&["username", "login", "login_username", "user"]),
            col(&["password", "login_password"]),
        ) else {
            return Err("не найдены столбцы url, username, password — это точно экспорт паролей из браузера?".into());
        };
        let (mut added, mut updated, mut skipped) = (0, 0, 0);
        let t = now();
        for row in rows.iter().skip(1) {
            let get = |i: usize| row.get(i).map(|s| s.as_str()).unwrap_or("");
            let (Some(origin), pass) = (origin_of(get(url_i)), get(pass_i)) else {
                skipped += 1;
                continue;
            };
            if pass.is_empty() {
                skipped += 1;
                continue;
            }
            let user = get(user_i);
            match self.data.credentials.iter_mut().find(|c| c.origin == origin && c.username == user) {
                Some(c) if c.password == pass => skipped += 1,
                Some(c) => {
                    c.password = pass.into();
                    updated += 1;
                }
                None => {
                    self.data.credentials.push(Credential {
                        origin,
                        username: user.into(),
                        password: pass.into(),
                        created: t,
                        last_used: 0,
                    });
                    added += 1;
                }
            }
        }
        self.save();
        Ok((added, updated, skipped))
    }

    /// CSV в формате Firefox — его понимают Firefox, Chrome, Edge, Bitwarden.
    pub fn export_csv(&self) -> String {
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut out = String::from("\"url\",\"username\",\"password\"\r\n");
        for c in &self.data.credentials {
            out.push_str(&format!("{},{},{}\r\n", q(&c.origin), q(&c.username), q(&c.password)));
        }
        out
    }
}

/// Простой парсер CSV (RFC 4180): кавычки, "" внутри кавычек, переводы строк в полях.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => in_quotes = false,
                _ => field.push(c),
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if row.iter().any(|f| !f.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip() {
        let enc = dpapi(b"secret", true).unwrap();
        assert_ne!(enc, b"secret");
        assert_eq!(dpapi(&enc, false).unwrap(), b"secret");
    }

    #[test]
    fn import_firefox_and_chrome_csv() {
        let mut v = Vault { data: VaultData::default(), read_only: true };
        let firefox = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\r\n\
            \"https://accounts.google.com\",\"me@gmail.com\",\"p,a\"\"ss\",,\"https://accounts.google.com\",\"{1}\",\"1\",\"1\",\"1\"\r\n\
            \"https://github.com\",\"dev\",\"gh\",,\"\",\"{2}\",\"1\",\"1\",\"1\"\r\n";
        assert_eq!(v.import_csv(firefox).unwrap(), (2, 0, 0));
        assert_eq!(v.get("https://accounts.google.com", "me@gmail.com").unwrap().password, "p,a\"ss");
        let chrome = "name,url,username,password,note\ngithub.com,https://github.com/login,dev,gh2,\nx,https://x.com/,,,\n";
        assert_eq!(v.import_csv(chrome).unwrap(), (0, 1, 1));
        assert_eq!(v.get("https://github.com", "dev").unwrap().password, "gh2");
        assert_eq!(v.check("https://github.com", "dev", "gh2"), SaveCheck::Known);
        assert_eq!(v.check("https://github.com", "other", "x"), SaveCheck::New);
        assert!(v.export_csv().contains("\"p,a\"\"ss\""));
    }

    #[test]
    fn origins() {
        assert_eq!(origin_of("https://Login.Example.com:8443/a?b").unwrap(), "https://login.example.com:8443");
        assert!(origin_of("ftp://x").is_none());
    }
}
