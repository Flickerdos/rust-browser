//! Загрузки: список файлов, прогресс и сохранение истории в профиль.
//! Сами байты качает WebView2; сюда приходят снимки состояния из `webview2.rs`.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_KEEP: usize = 60;

/// Снимок загрузки из WebView2.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub id: u64,
    pub url: String,
    pub path: String,
    pub received: i64,
    pub total: i64,
    /// `progress` | `done` | `error` | `cancelled`
    pub state: &'static str,
    pub error: String,
}

/// Что изменилось после применения снимка.
pub struct Applied {
    /// Загрузка появилась впервые.
    pub new: bool,
    /// Загрузка только что завершилась (успешно, ошибкой или отменой).
    pub finished: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: u64,
    pub url: String,
    pub name: String,
    pub path: String,
    pub received: i64,
    pub total: i64,
    pub state: String,
    pub error: String,
    pub started: u64,
    pub finished: u64,
}

pub struct Downloads {
    /// Новые сверху.
    pub items: Vec<Download>,
    path: Option<PathBuf>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Строка из внешних данных: без управляющих символов и с ограничением длины.
fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn normalize_state(s: &str) -> &'static str {
    match s {
        "done" => "done",
        "error" => "error",
        "cancelled" => "cancelled",
        _ => "progress",
    }
}

/// Имя файла из пути, а если пути ещё нет — из конца адреса.
pub fn name_from(path: &str, url: &str) -> String {
    if !path.is_empty() {
        if let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) {
            let name = clean(name, 240);
            if !name.is_empty() {
                return name;
            }
        }
    }
    let without = url.split(['?', '#']).next().unwrap_or("");
    let tail = without.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let name = clean(tail, 240);
    if name.is_empty() { "Файл".into() } else { name }
}

/// Разбор сохранённого списка. Незавершённые загрузки прошлого запуска
/// помечаются прерванными: WebView2 их уже не продолжит.
fn parse(bytes: &[u8]) -> Vec<Download> {
    let mut items: Vec<Download> = serde_json::from_slice(bytes).unwrap_or_default();
    items.truncate(MAX_KEEP);
    let mut seen = std::collections::HashSet::new();
    items.retain_mut(|d| {
        if d.id == 0 || !seen.insert(d.id) {
            return false;
        }
        d.url = clean(&d.url, 4096);
        d.path = clean(&d.path, 1024);
        d.name = clean(&d.name, 240);
        if d.name.is_empty() {
            d.name = name_from(&d.path, &d.url);
        }
        d.error = clean(&d.error, 200);
        d.received = d.received.max(0);
        d.total = d.total.max(0);
        let state = normalize_state(&d.state);
        d.state = state.to_string();
        if state == "progress" {
            d.state = "error".into();
            d.error = "Загрузка прервана".into();
            if d.finished == 0 {
                d.finished = d.started;
            }
        }
        true
    });
    items
}

impl Downloads {
    pub fn ephemeral() -> Self {
        Self { items: Vec::new(), path: None }
    }

    pub fn load(path: PathBuf) -> Self {
        let items = std::fs::read(&path).map(|b| parse(&b)).unwrap_or_default();
        Self { items, path: Some(path) }
    }

    pub fn get(&self, id: u64) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn active_count(&self) -> usize {
        self.items.iter().filter(|d| d.state == "progress").count()
    }

    pub fn apply(&mut self, s: Snapshot) -> Applied {
        let now = now_ms();
        let state = normalize_state(s.state);
        let final_now = state != "progress";
        let received = s.received.max(0);
        let total = s.total.max(0);

        if let Some(d) = self.items.iter_mut().find(|d| d.id == s.id) {
            if !s.url.is_empty() {
                d.url = clean(&s.url, 4096);
            }
            if !s.path.is_empty() {
                d.path = clean(&s.path, 1024);
                let name = name_from(&d.path, &d.url);
                if !name.is_empty() {
                    d.name = name;
                }
            }
            d.received = received;
            d.total = total;
            let was_final = d.state != "progress";
            d.state = state.to_string();
            d.error = if state == "done" { String::new() } else { clean(&s.error, 200) };
            let finished = !was_final && final_now;
            if finished {
                d.finished = now;
            }
            return Applied { new: false, finished };
        }

        let name = name_from(&s.path, &s.url);
        self.items.insert(
            0,
            Download {
                id: s.id,
                url: clean(&s.url, 4096),
                name,
                path: clean(&s.path, 1024),
                received,
                total,
                state: state.to_string(),
                error: if state == "done" { String::new() } else { clean(&s.error, 200) },
                started: now,
                finished: if final_now { now } else { 0 },
            },
        );
        self.trim();
        Applied { new: true, finished: final_now }
    }

    /// Старые завершённые записи выпадают, активные не трогаем.
    fn trim(&mut self) {
        while self.items.len() > MAX_KEEP {
            let Some(pos) = self.items.iter().rposition(|d| d.state != "progress") else { break };
            self.items.remove(pos);
        }
    }

    /// Убрать завершённую запись. Активную удалить нельзя — её сначала отменяют.
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(pos) = self.items.iter().position(|d| d.id == id && d.state != "progress") else { return false };
        self.items.remove(pos);
        true
    }

    /// Очистить все завершённые (и отменённые/ошибочные), активные остаются.
    pub fn clear_finished(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|d| d.state == "progress");
        self.items.len() != before
    }

    /// Короткая сводка для кнопки на панели.
    pub fn summary(&self) -> Value {
        let active: Vec<&Download> = self.items.iter().filter(|d| d.state == "progress").collect();
        let count = self.items.len();
        let Some(first) = active.first() else {
            return json!({
                "active": 0, "total": count, "percent": -1,
                "received": 0, "totalBytes": 0, "name": "",
                "lastState": self.items.first().map(|d| d.state.as_str()).unwrap_or(""),
            });
        };
        let received = first.received.max(0);
        let total = first.total.max(0);
        let percent = if total > 0 { (received.saturating_mul(100) / total).clamp(0, 100) } else { -1 };
        json!({
            "active": active.len(),
            "total": count,
            "percent": percent,
            "received": received,
            "totalBytes": total,
            "name": first.name,
            "lastState": self.items.first().map(|d| d.state.as_str()).unwrap_or(""),
        })
    }

    /// Данные для всплывающей панели загрузок.
    pub fn data(&self) -> Value {
        let finished = self.items.iter().filter(|d| d.state != "progress").count();
        json!({
            "mode": "downloads",
            "items": self.items,
            "active": self.active_count(),
            "finished": finished,
        })
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec(&self.items) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(id: u64, state: &'static str, received: i64, total: i64, error: &str) -> Snapshot {
        Snapshot {
            id,
            url: "https://example.com/files/archive.zip?token=1".into(),
            path: r"C:\Users\test\Downloads\archive.zip".into(),
            received,
            total,
            state,
            error: error.into(),
        }
    }

    #[test]
    fn progress_then_done_updates_one_item() {
        let mut d = Downloads::ephemeral();
        let a = d.apply(snap(7, "progress", 0, 1000, ""));
        assert!(a.new && !a.finished);
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].name, "archive.zip");
        assert_eq!(d.summary()["percent"], 0);

        let a = d.apply(snap(7, "progress", 420, 1000, ""));
        assert!(!a.new && !a.finished);
        assert_eq!(d.items.len(), 1);
        let sum = d.summary();
        assert_eq!(sum["active"], 1);
        assert_eq!(sum["percent"], 42);
        assert_eq!(sum["received"], 420);
        assert_eq!(sum["totalBytes"], 1000);

        let a = d.apply(snap(7, "done", 1000, 1000, ""));
        assert!(!a.new && a.finished);
        assert_eq!(d.items[0].state, "done");
        assert!(d.items[0].finished > 0);
        assert_eq!(d.summary()["active"], 0);
        assert_eq!(d.summary()["lastState"], "done");
    }

    #[test]
    fn unknown_total_and_failures() {
        let mut d = Downloads::ephemeral();
        d.apply(snap(1, "progress", 512, 0, ""));
        assert_eq!(d.summary()["percent"], -1);
        let a = d.apply(snap(1, "error", 512, 0, "Нет подключения к сети"));
        assert!(a.finished);
        assert_eq!(d.items[0].state, "error");
        assert_eq!(d.items[0].error, "Нет подключения к сети");
        let a = d.apply(snap(2, "cancelled", 10, 100, "Отменено"));
        assert!(a.new && a.finished);
        assert_eq!(d.items[0].state, "cancelled");
    }

    #[test]
    fn name_falls_back_to_url_tail() {
        assert_eq!(name_from("", "https://example.com/a/b/report.pdf?sig=xyz"), "report.pdf");
        assert_eq!(name_from(r"C:\dir\photo.jpg", "https://example.com/x"), "photo.jpg");
        assert_eq!(name_from("", "https://example.com/"), "example.com");
    }

    #[test]
    fn clear_and_remove_keep_active_downloads() {
        let mut d = Downloads::ephemeral();
        d.apply(snap(1, "progress", 10, 100, ""));
        d.apply(snap(2, "done", 100, 100, ""));
        d.apply(snap(3, "error", 0, 0, "ошибка"));
        assert_eq!(d.items.len(), 3);
        assert!(!d.remove(1));
        assert!(d.clear_finished());
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.items[0].id, 1);
    }

    #[test]
    fn saved_progress_is_marked_interrupted_on_load() {
        let json = br#"[
            {"id":10,"url":"https://e.com/a.bin","name":"a.bin","path":"C:\\a.bin","received":50,"total":100,"state":"progress","error":"","started":5,"finished":0},
            {"id":11,"url":"https://e.com/b.png","name":"b.png","path":"C:\\b.png","received":7,"total":7,"state":"done","error":"","started":5,"finished":9}
        ]"#;
        let items = parse(json);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].state, "error");
        assert_eq!(items[0].error, "Загрузка прервана");
        assert_eq!(items[1].state, "done");
        assert!(parse(b"not json").is_empty());
    }

    #[test]
    fn persisted_file_roundtrip() {
        let path = std::env::temp_dir().join(format!("rb-downloads-test-{}-{}.json", std::process::id(), now_ms()));
        let mut d = Downloads::load(path.clone());
        d.apply(snap(42, "done", 100, 100, ""));
        d.save();
        let again = Downloads::load(path.clone());
        assert_eq!(again.items.len(), 1);
        assert_eq!(again.items[0].id, 42);
        assert_eq!(again.items[0].name, "archive.zip");
        let _ = std::fs::remove_file(path);
    }
}
