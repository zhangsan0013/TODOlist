use crate::canvas::Color;
use crate::wide;
use std::ffi::c_void;
use std::mem::size_of;
use windows_sys::Win32::Foundation::{FreeLibrary, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSY};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::AdjustWindowRectEx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    Light,
    Dark,
}

impl ThemeKind {
    pub fn toggled(self) -> Self {
        match self {
            ThemeKind::Light => ThemeKind::Dark,
            ThemeKind::Dark => ThemeKind::Light,
        }
    }

    pub fn palette(self) -> Theme {
        match self {
            ThemeKind::Light => LIGHT_THEME,
            ThemeKind::Dark => DARK_THEME,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub is_dark: bool,
    pub bg_top: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_selected: Color,
    pub surface_subtle: Color,
    pub surface_subtle_hover: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub border: Color,
    pub border_strong: Color,
    pub divider: Color,
    pub accent: Color,
    pub accent_end: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub accent_text: Color,
    pub done: Color,
    pub star: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub shadow: Color,
    pub toast_bg: Color,
}

pub const LIGHT_THEME: Theme = Theme {
    is_dark: false,
    bg_top: Color::new(245, 248, 253),
    surface: Color::new(255, 255, 255),
    surface_hover: Color::new(246, 249, 254),
    surface_selected: Color::new(238, 244, 255),
    surface_subtle: Color::new(233, 239, 248),
    surface_subtle_hover: Color::new(221, 231, 247),
    text: Color::new(26, 40, 69),
    text_secondary: Color::new(74, 91, 119),
    text_muted: Color::new(110, 126, 151),
    border: Color::new(216, 225, 239),
    border_strong: Color::new(156, 173, 199),
    divider: Color::new(232, 237, 246),
    accent: Color::new(53, 112, 242),
    accent_end: Color::new(63, 91, 226),
    accent_hover: Color::new(37, 80, 203),
    accent_soft: Color::new(225, 235, 255),
    accent_text: Color::new(37, 89, 204),
    done: Color::new(33, 166, 132),
    star: Color::new(246, 168, 36),
    danger: Color::new(215, 55, 75),
    danger_soft: Color::new(255, 232, 236),
    shadow: Color::new(29, 63, 127),
    toast_bg: Color::new(35, 51, 82),
};

pub const DARK_THEME: Theme = Theme {
    is_dark: true,
    bg_top: Color::new(23, 30, 45),
    surface: Color::new(29, 38, 55),
    surface_hover: Color::new(36, 47, 67),
    surface_selected: Color::new(40, 56, 84),
    surface_subtle: Color::new(42, 54, 75),
    surface_subtle_hover: Color::new(50, 67, 94),
    text: Color::new(237, 243, 255),
    text_secondary: Color::new(182, 197, 221),
    text_muted: Color::new(145, 163, 190),
    border: Color::new(57, 72, 98),
    border_strong: Color::new(109, 130, 163),
    divider: Color::new(45, 58, 80),
    accent: Color::new(66, 126, 250),
    accent_end: Color::new(73, 96, 222),
    accent_hover: Color::new(85, 142, 255),
    accent_soft: Color::new(38, 60, 100),
    accent_text: Color::new(143, 185, 255),
    done: Color::new(44, 186, 151),
    star: Color::new(255, 194, 72),
    danger: Color::new(255, 136, 147),
    danger_soft: Color::new(78, 39, 54),
    shadow: Color::new(0, 0, 0),
    toast_bg: Color::new(54, 71, 101),
};

/// Enables per-monitor DPI awareness on Windows 10/11 (falling back to system DPI awareness
/// on Windows 7/8) via dynamic lookup so the binary stays 100% compatible with Windows 7.
pub unsafe fn enable_dpi_awareness() {
    let user32_name = wide("user32.dll");
    let user32 = GetModuleHandleW(user32_name.as_ptr());
    if user32.is_null() {
        return;
    }

    type SetDpiContextFn = unsafe extern "system" fn(*mut c_void) -> i32;
    if let Some(proc) = GetProcAddress(user32, b"SetProcessDpiAwarenessContext\0".as_ptr()) {
        let func: SetDpiContextFn = std::mem::transmute(proc);
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
        if func(-4isize as *mut c_void) != 0 {
            return;
        }
    }

    type SetDpiAwareFn = unsafe extern "system" fn() -> i32;
    if let Some(proc) = GetProcAddress(user32, b"SetProcessDPIAware\0".as_ptr()) {
        let func: SetDpiAwareFn = std::mem::transmute(proc);
        func();
    }
}

/// Reads the current DPI for `hwnd`, using `GetDpiForWindow` on Windows 10+ and falling back to
/// `GetDeviceCaps(LOGPIXELSY)` on older Windows versions.
pub unsafe fn window_dpi(hwnd: HWND) -> i32 {
    let user32_name = wide("user32.dll");
    let user32 = GetModuleHandleW(user32_name.as_ptr());
    if !user32.is_null() {
        type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
        if let Some(proc) = GetProcAddress(user32, b"GetDpiForWindow\0".as_ptr()) {
            let func: GetDpiForWindowFn = std::mem::transmute(proc);
            let dpi = func(hwnd) as i32;
            if dpi > 0 {
                return dpi;
            }
        }
    }
    let dc = GetDC(hwnd);
    let dpi = if !dc.is_null() {
        let val = GetDeviceCaps(dc, LOGPIXELSY as i32);
        ReleaseDC(hwnd, dc);
        val
    } else {
        96
    };
    if dpi > 0 {
        dpi
    } else {
        96
    }
}

/// 按窗口所在显示器计算边框和标题栏，旧版系统使用系统 DPI。
pub unsafe fn adjust_window_rect(rect: &mut RECT, style: u32, dpi: i32) {
    type AdjustForDpi = unsafe extern "system" fn(*mut RECT, u32, i32, u32, u32) -> i32;
    let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
    if let Some(proc) = GetProcAddress(user32, b"AdjustWindowRectExForDpi\0".as_ptr()) {
        let adjust: AdjustForDpi = std::mem::transmute(proc);
        adjust(rect, style, 0, 0, dpi as u32);
    } else {
        AdjustWindowRectEx(rect, style, 0, 0);
    }
}

/// Applies Windows 11 DWM titlebar coloring & immersive dark mode when available.
/// Gracefully no-ops on Windows 7/8/10 without introducing static DLL dependencies.
pub unsafe fn apply_dwm_theme(hwnd: HWND, theme: Theme) {
    let dwm_name = wide("dwmapi.dll");
    let dwm = LoadLibraryW(dwm_name.as_ptr());
    if dwm.is_null() {
        return;
    }

    type DwmSetWindowAttributeFn = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32;

    if let Some(proc) = GetProcAddress(dwm, b"DwmSetWindowAttribute\0".as_ptr()) {
        let set_attr: DwmSetWindowAttributeFn = std::mem::transmute(proc);

        // DWMWA_USE_IMMERSIVE_DARK_MODE (20) + fallback (19)
        let dark: u32 = u32::from(theme.is_dark);
        let hr = set_attr(
            hwnd,
            20,
            &dark as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
        if hr < 0 {
            let _ = set_attr(
                hwnd,
                19,
                &dark as *const u32 as *const c_void,
                size_of::<u32>() as u32,
            );
        }

        // DWMWA_CAPTION_COLOR (35): match the top canvas background seamlessly
        let caption_color: u32 = theme.bg_top.colorref();
        let _ = set_attr(
            hwnd,
            35,
            &caption_color as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );

        // DWMWA_TEXT_COLOR (36)
        let text_color: u32 = theme.text.colorref();
        let _ = set_attr(
            hwnd,
            36,
            &text_color as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );

        // DWMWA_BORDER_COLOR (34)
        let border_color: u32 = theme.border.colorref();
        let _ = set_attr(
            hwnd,
            34,
            &border_color as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
    }

    FreeLibrary(dwm);
}
