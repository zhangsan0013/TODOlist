#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod image;
mod list;
mod paths;
mod settings;
mod store;
mod theme;
mod time;

use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

const APP_NAME: &str = "TODOList";

fn main() {
    if let Err(error) = app::run() {
        let message = format!("无法启动 {APP_NAME}：\n{error}");
        let message = wide(&message);
        let title = wide(APP_NAME);
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
