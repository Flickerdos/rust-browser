//! Нативное жидкое стекло окна.
//!
//! Windows 11 22H2+: DWM backdrop (`DWMWA_SYSTEMBACKDROP_TYPE`: Mica/Acrylic).
//! Windows 10: фолбэк на недокументированный `SetWindowCompositionAttribute`
//! (ACCENT_ENABLE_ACRYLICBLURBEHIND). Страницы при этом должны быть прозрачными:
//! WebView создаётся с `with_transparent(true)` (wry ставит фон контроллера 0,0,0,0).

use crate::config::{BackdropMode, GlassConfig};

pub fn apply(hwnd: isize, glass: &GlassConfig, dark: bool) {
    #[cfg(windows)]
    unsafe {
        platform::apply(hwnd, glass, dark);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, glass, dark);
    }
}

#[cfg(windows)]
mod platform {
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::core::s;
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMWINDOWATTRIBUTE,
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::Controls::MARGINS,
    };

    use super::*;

    static WIN11_BACKDROP: AtomicBool = AtomicBool::new(false);

    #[inline]
    unsafe fn set_attr(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, ptr: *const u8, len: u32) -> bool {
        unsafe { DwmSetWindowAttribute(hwnd, attr, ptr.cast(), len).is_ok() }
    }

    pub(super) unsafe fn apply(hwnd_ptr: isize, glass: &GlassConfig, dark: bool) {
        let hwnd = HWND(hwnd_ptr as *mut core::ffi::c_void);

        let dark_mode: i32 = i32::from(dark);
        unsafe { set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark_mode as *const i32).cast(), 4) };
        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        unsafe { set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(), 4) };

        let want_native = glass.enabled && matches!(glass.backdrop, BackdropMode::Mica | BackdropMode::Acrylic);
        if !want_native {
            if WIN11_BACKDROP.load(Ordering::Relaxed) {
                let none: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_NONE;
                unsafe { set_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, (&none as *const DWM_SYSTEMBACKDROP_TYPE).cast(), 4) };
            } else {
                // Windows 10: снять acrylic-подложку.
                unsafe { swca_accent(hwnd, None) };
            }
            return;
        }

        let kind: DWM_SYSTEMBACKDROP_TYPE = if glass.backdrop == BackdropMode::Mica { DWMSBT_MAINWINDOW } else { DWMSBT_TABBEDWINDOW };
        match unsafe { DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, (&kind as *const DWM_SYSTEMBACKDROP_TYPE).cast(), 4) } {
            Ok(()) => {
                WIN11_BACKDROP.store(true, Ordering::Relaxed);
                let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
            }
            Err(_) => {
                // Атрибут неизвестен → Windows 10: acrylic с оттенком темы.
                WIN11_BACKDROP.store(false, Ordering::Relaxed);
                let alpha = (f32::from(glass.opacity.clamp(30, 100)) * 0.55).round() as u8;
                let tint = if dark { argb(alpha, 14, 16, 24) } else { argb(alpha, 244, 240, 234) };
                unsafe { swca_accent(hwnd, Some(tint)) };
            }
        }
    }

    #[inline]
    fn argb(alpha: u8, r: u8, g: u8, b: u8) -> u32 {
        // ACCENT_POLICY.GradientColor — 0xAABBGGRR.
        (u32::from(alpha) << 24) | (u32::from(b) << 16) | (u32::from(g) << 8) | u32::from(r)
    }

    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttributeData {
        attribute: u32,
        data: *mut core::ffi::c_void,
        size_of_data: usize,
    }

    // Не экспортируется из user32.lib по имени — берём адрес функции в рантайме.
    type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> i32;

    unsafe fn swca_accent(hwnd: HWND, tint: Option<u32>) {
        const WCA_ACCENT_POLICY: u32 = 19;
        const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
        const ACCENT_DISABLED: u32 = 0;

        let mut policy = match tint {
            Some(color) => AccentPolicy { state: ACCENT_ENABLE_ACRYLICBLURBEHIND, flags: 2, gradient_color: color, animation_id: 0 },
            None => AccentPolicy { state: ACCENT_DISABLED, flags: 0, gradient_color: 0, animation_id: 0 },
        };
        let mut data = WindowCompositionAttributeData {
            attribute: WCA_ACCENT_POLICY,
            data: (&mut policy as *mut AccentPolicy).cast(),
            size_of_data: core::mem::size_of::<AccentPolicy>(),
        };
        let Ok(user32) = (unsafe { GetModuleHandleW(windows::core::w!("user32.dll")) }) else { return };
        let Some(proc_addr) = (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) }) else { return };
        let func: SetWcaFn = unsafe { core::mem::transmute(proc_addr) };
        let _ = unsafe { func(hwnd, &mut data) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_is_callable_without_a_window() {
        // HWND(0) для DWM — no-op/ошибка, паник быть не должно.
        let mut g = GlassConfig::default();
        apply(0, &g, true);
        g.backdrop = BackdropMode::Mica;
        apply(0, &g, true);
        g.backdrop = BackdropMode::Acrylic;
        apply(0, &g, false);
        g.enabled = false;
        apply(0, &g, true);
    }
}
