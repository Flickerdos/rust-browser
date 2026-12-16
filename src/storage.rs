//! Избранное (плитки на стартовой странице), закреплённые вкладки и журнал.
//! Хранится в %LOCALAPPDATA%\RustBrowser\library.json.

use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

const HISTORY_LIMIT: usize = 3000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Site {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub favicon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Unix-время, секунды.
    pub time: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub favorites: Vec<Site>,
    pub pinned: Vec<Site>,
    pub history: Vec<Visit>,
    /// Открытые вкладки последнего сеанса (без закреплённых) и индекс активной.
    pub session: Vec<Site>,
    pub session_active: usize,
    /// Сайты (хосты), для которых пользователь выключил звук.
    pub muted_sites: Vec<String>,
    #[serde(skip)]
    dirty: bool,
    /// Приватный режим: ничего не пишем на диск и не ведём журнал.
    #[serde(skip)]
    read_only: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Library {
    fn path() -> PathBuf {
        crate::data_dir().join("library.json")
    }

    pub fn load(read_only: bool) -> Self {
        let mut lib: Library = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(Self::with_defaults);
        lib.read_only = read_only;
        if read_only {
            lib.history.clear();
        }
        lib
    }

    fn with_defaults() -> Self {
        let site = |url: &str, title: &str| Site { url: url.into(), title: title.into(), favicon: String::new() };
        Self {
            favorites: vec![
                site("https://www.youtube.com/", "YouTube"),
                site("https://github.com/", "GitHub"),
                site("https://www.wikipedia.org/", "Википедия"),
                site("https://mail.google.com/", "Gmail"),
                site("https://translate.google.com/", "Переводчик"),
                site("https://www.reddit.com/", "Reddit"),
            ],
            ..Default::default()
        }
    }

    pub fn save_if_dirty(&mut self) {
        if !self.dirty || self.read_only {
            return;
        }
        self.dirty = false;
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec(self) {
            let _ = std::fs::write(path, bytes);
        }
    }

    fn touch(&mut self) {
        self.dirty = true;
    }

    // ---- журнал

    pub fn record_visit(&mut self, url: &str, title: &str) {
        if self.read_only || !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        if crate::ui::is_internal(url) {
            return;
        }
        // Повторный заход на ту же страницу подряд — просто обновим запись.
        if let Some(last) = self.history.last_mut() {
            if last.url == url {
                if !title.is_empty() {
                    last.title = title.to_string();
                }
                last.time = now();
                self.touch();
                return;
            }
        }
        self.history.push(Visit { url: url.into(), title: title.into(), time: now() });
        if self.history.len() > HISTORY_LIMIT {
            let extra = self.history.len() - HISTORY_LIMIT;
            self.history.drain(..extra);
        }
        self.touch();
    }

    pub fn update_title(&mut self, url: &str, title: &str) {
        if let Some(v) = self.history.iter_mut().rev().take(5).find(|v| v.url == url) {
            if v.title != title {
                v.title = title.into();
                self.touch();
            }
        }
    }

    pub fn remove_visit(&mut self, url: &str, time: u64) {
        self.history.retain(|v| !(v.url == url && v.time == time));
        self.touch();
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.touch();
    }

    // ---- избранное

    pub fn is_favorite(&self, url: &str) -> bool {
        self.favorites.iter().any(|s| same_page(&s.url, url))
    }

    pub fn toggle_favorite(&mut self, site: Site) -> bool {
        if let Some(i) = self.favorites.iter().position(|s| same_page(&s.url, &site.url)) {
            self.favorites.remove(i);
            self.touch();
            false
        } else {
            self.favorites.push(site);
            self.touch();
            true
        }
    }

    pub fn add_favorite(&mut self, site: Site) {
        if !self.is_favorite(&site.url) {
            self.favorites.push(site);
            self.touch();
        }
    }

    pub fn remove_favorite(&mut self, url: &str) {
        self.favorites.retain(|s| s.url != url);
        self.touch();
    }

    pub fn move_favorite(&mut self, from: usize, to: usize) {
        if from < self.favorites.len() && to < self.favorites.len() && from != to {
            let s = self.favorites.remove(from);
            self.favorites.insert(to, s);
            self.touch();
        }
    }

    // ---- закреплённые вкладки и сеанс

    pub fn set_pinned(&mut self, pinned: Vec<Site>) {
        if self.pinned != pinned {
            self.pinned = pinned;
            self.touch();
        }
    }

    pub fn set_session(&mut self, tabs: Vec<Site>, active: usize) {
        if self.session != tabs || self.session_active != active {
            self.session = tabs;
            self.session_active = active;
            self.touch();
        }
    }

    // ---- звук сайтов

    pub fn is_muted(&self, host: &str) -> bool {
        !host.is_empty() && self.muted_sites.iter().any(|h| h == host)
    }

    /// Переключает «без звука» для сайта, возвращает новое состояние.
    pub fn toggle_muted(&mut self, host: &str) -> bool {
        let muted = if let Some(i) = self.muted_sites.iter().position(|h| h == host) {
            self.muted_sites.remove(i);
            false
        } else {
            self.muted_sites.push(host.to_string());
            true
        };
        self.touch();
        muted
    }
}

fn same_page(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}
