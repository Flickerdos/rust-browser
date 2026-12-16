//! Своя картинка для фона стартовой страницы: выбор файла через системный диалог
//! Windows, проверка содержимого, копирование в профиль и отдача через `rb://wallpaper`.

use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub const MAX_BYTES: u64 = 30 * 1024 * 1024;
const DIR: &str = "wallpapers";

struct Loaded {
    bytes: Vec<u8>,
    mime: &'static str,
}

static CURRENT: OnceLock<RwLock<Option<Loaded>>> = OnceLock::new();
static VERSION: AtomicU64 = AtomicU64::new(1);

fn slot() -> &'static RwLock<Option<Loaded>> {
    CURRENT.get_or_init(|| RwLock::new(None))
}

fn dir() -> PathBuf {
    crate::data_dir().join(DIR)
}

/// Имя файла, которое могло быть создано только нами: `custom-<hash>.<ext>`.
pub fn valid_name(name: &str) -> bool {
    name.starts_with("custom-")
        && name.len() <= 64
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// Тип картинки по первым байтам. Расширению из имени файла не доверяем.
pub fn sniff(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.len() < 12 {
        return None;
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg"));
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("image/png", "png"));
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some(("image/gif", "gif"));
    }
    if &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    if data.starts_with(b"BM") {
        return Some(("image/bmp", "bmp"));
    }
    if &data[4..8] == b"ftyp" && (data[8..12].starts_with(b"avif") || data[8..12].starts_with(b"avis")) {
        return Some(("image/avif", "avif"));
    }
    None
}

/// Копирует выбранный файл в профиль. Возвращает имя сохранённого файла.
pub fn import(src: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(src).map_err(|_| "Не удалось прочитать выбранный файл".to_string())?;
    if !meta.is_file() {
        return Err("Это не файл".into());
    }
    if meta.len() == 0 {
        return Err("Файл пустой".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("Картинка больше 30 МБ".into());
    }
    let bytes = std::fs::read(src).map_err(|_| "Не удалось прочитать выбранный файл".to_string())?;
    let (_, ext) = sniff(&bytes).ok_or_else(|| "Поддерживаются JPG, PNG, WebP, GIF, BMP и AVIF".to_string())?;
    // Имя зависит от содержимого: новая картинка — новый адрес, старый кеш не покажется.
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in &bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let name = format!("custom-{hash:016x}.{ext}");
    let dir = dir();
    std::fs::create_dir_all(&dir).map_err(|_| "Не удалось сохранить картинку в профиль".to_string())?;
    std::fs::write(dir.join(&name), &bytes).map_err(|_| "Не удалось сохранить картинку в профиль".to_string())?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let old = e.file_name();
            let Some(old) = old.to_str() else { continue };
            if old != name && valid_name(old) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(name)
}

/// Загружает сохранённую картинку в память для отдачи странице.
pub fn activate(name: &str) -> bool {
    if !valid_name(name) {
        clear();
        return false;
    }
    let Ok(bytes) = std::fs::read(dir().join(name)) else {
        clear();
        return false;
    };
    let Some((mime, _)) = sniff(&bytes) else {
        clear();
        return false;
    };
    if let Ok(mut cur) = slot().write() {
        *cur = Some(Loaded { bytes, mime });
        VERSION.fetch_add(1, Ordering::SeqCst);
        return true;
    }
    false
}

pub fn clear() {
    if let Ok(mut cur) = slot().write() {
        if cur.is_some() {
            *cur = None;
            VERSION.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Адрес картинки для CSS. Версия в адресе сбрасывает кеш после замены.
pub fn url() -> Option<String> {
    let cur = slot().read().ok()?;
    cur.as_ref()?;
    Some(format!("https://rb.localhost/wallpaper?v={}", VERSION.load(Ordering::Relaxed)))
}

/// Тело ответа на `rb://wallpaper`.
pub fn response() -> Option<(&'static str, Vec<u8>)> {
    let cur = slot().read().ok()?;
    let loaded = cur.as_ref()?;
    Some((loaded.mime, loaded.bytes.clone()))
}

/// Открывает системный диалог выбора картинки. Вызывать из отдельного потока:
/// диалог крутит собственный цикл сообщений, а главный поток должен оставаться свободным.
/// `Ok(None)` — пользователь закрыл диалог, не выбрав файл.
pub fn pick_file(owner: isize) -> Result<Option<PathBuf>, String> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if hr.is_err() {
            return Err("Не удалось открыть окно выбора файла".into());
        }
        let res = pick_inner(owner);
        CoUninitialize();
        res
    }
}

unsafe fn pick_inner(owner: isize) -> Result<Option<PathBuf>, String> {
    use windows::{
        Win32::{
            Foundation::HWND,
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileOpenDialog,
                IFileOpenDialog, SIGDN_FILESYSPATH,
            },
        },
        core::w,
    };

    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(|_| "Не удалось открыть окно выбора файла".to_string())?;
        let opts = dialog.GetOptions().unwrap_or_default();
        let _ = dialog.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR);
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: w!("Изображения (JPG, PNG, WebP, GIF, BMP, AVIF)"),
                pszSpec: w!("*.jpg;*.jpeg;*.png;*.webp;*.gif;*.bmp;*.avif"),
            },
            COMDLG_FILTERSPEC { pszName: w!("Все файлы"), pszSpec: w!("*.*") },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(w!("Картинка для фона стартовой страницы"));
        let hwnd = if owner != 0 { Some(HWND(owner as *mut core::ffi::c_void)) } else { None };
        if dialog.Show(hwnd).is_err() {
            // Закрытие диалога без выбора — не ошибка.
            return Ok(None);
        }
        let item = dialog.GetResult().map_err(|_| "Не удалось получить имя файла".to_string())?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(|_| "Не удалось получить путь к файлу".to_string())?;
        let path = pw.to_string().map_err(|_| "Не удалось прочитать путь к файлу".to_string());
        CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
        Ok(Some(PathBuf::from(path?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_detects_magic_and_ignores_extension() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0]).map(|x| x.1), Some("jpg"));
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&[0; 8]);
        assert_eq!(sniff(&png).map(|x| x.0), Some("image/png"));
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.extend_from_slice(&[0; 4]);
        assert_eq!(sniff(&webp).map(|x| x.1), Some("webp"));
        assert!(sniff(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>").is_none());
        assert!(sniff(b"short").is_none());
    }

    #[test]
    fn stored_name_is_restricted() {
        assert!(valid_name("custom-0123456789abcdef.png"));
        assert!(!valid_name("custom-../../secret.png"));
        assert!(!valid_name("C:\\Windows\\win.ini"));
        assert!(!valid_name("other.png"));
        assert!(!valid_name("custom-UPPER.png"));
        assert!(!valid_name(""));
    }
}
