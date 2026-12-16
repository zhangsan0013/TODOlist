mod dialogs;
mod edge;
mod landscape;
mod layout;
mod paint;
mod preferences;

use crate::canvas::{create_app_icon, Canvas, Color};
use crate::list::{Filter, ListView};
use crate::settings::{self, Edge, Settings};
use crate::store::{data_directory, normalize_input, Cleanup, ImageRef, TodoStore};
use crate::theme::{
    apply_dwm_theme, enable_dpi_awareness, window_dpi, Theme, DARK_THEME, LIGHT_THEME,
};
use crate::time::Due;
use crate::wide;
use crate::APP_NAME;
use preferences::Setting;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WINDOW_CLASS: &str = "TODOList.NativeWindow";
const MUTEX_NAME: &str = "Local\\TODOList.SingleInstance";

const WM_TRAY: u32 = WM_APP + 1;
const WM_WAKE_EXISTING: u32 = WM_APP + 2;
const WM_DPICHANGED_MSG: u32 = 0x02E0;

const HOTKEY_LIST: i32 = 1;
const HOTKEY_ADD: i32 = 2;
const HOTKEY_PREVIEW: i32 = 3;

const MENU_LIST: u32 = 1001;
const MENU_ADD: u32 = 1002;
const MENU_PREVIEW: u32 = 1003;
const MENU_THEME: u32 = 1004;
const MENU_EXIT: u32 = 1005;
const MENU_SETTINGS: u32 = 1006;
const DATE_TIMER: usize = 1;

const TRAY_ID: u32 = 1;
const EDIT_ID: usize = 101;
const SEARCH_ID: usize = 102;
const QUICK_ID: usize = 103;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    List,
    Preview,
    Add,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    None,
    ThemeToggle,
    Settings,
    Setting(Setting),
    HidePanel,
    ExpandToList,
    InlineBar,
    Search,
    ClearSearch,
    Preview,
    CancelEdit,
    RowEdit(u64),
    RowStar(u64),
    InlineSubmit,
    SetDeadline,
    Images,
    PreviewImages(u64),
    FilterTab(Filter),
    RowCheckbox(u64),
    RowDelete(u64),
    RowBody(u64),
    EmptyAddBtn,
    UndoBtn,
    AddSubmitBtn,
    AddCancelBtn,
    ScrollbarThumb,
    ScrollbarTrack,
}

impl HitTarget {
    fn is_clickable(self) -> bool {
        !matches!(
            self,
            HitTarget::None | HitTarget::Search | HitTarget::InlineBar | HitTarget::RowBody(_)
        )
    }

    fn row_id(self) -> Option<u64> {
        match self {
            HitTarget::PreviewImages(id)
            | HitTarget::RowEdit(id)
            | HitTarget::RowStar(id)
            | HitTarget::RowCheckbox(id)
            | HitTarget::RowDelete(id)
            | HitTarget::RowBody(id) => Some(id),
            _ => None,
        }
    }
}

pub fn run() -> Result<(), String> {
    let startup = std::env::args_os().skip(1).any(|arg| arg == "--startup");
    #[cfg(debug_assertions)]
    let isolated = std::env::var_os("TODOLIST_ISOLATED").is_some();
    #[cfg(not(debug_assertions))]
    let isolated = false;
    unsafe {
        enable_dpi_awareness();

        let mutex = if isolated {
            null_mut()
        } else {
            let mutex_name = wide(MUTEX_NAME);
            let m = CreateMutexW(null_mut(), 0, mutex_name.as_ptr());
            if m.is_null() {
                return Err(format!(
                    "无法创建单实例锁：{}",
                    std::io::Error::last_os_error()
                ));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let class_name = wide(WINDOW_CLASS);
                let existing = FindWindowW(class_name.as_ptr(), null());
                if !startup && !existing.is_null() {
                    PostMessageW(existing, WM_WAKE_EXISTING, 0, 0);
                }
                CloseHandle(m);
                return Ok(());
            }
            m
        };

        let settings = Settings::load()?;
        let store = if startup {
            None
        } else {
            Some(TodoStore::load(data_directory()?)?)
        };
        let class_name = wide(if isolated {
            "TODOList.NativeWindow.Preview"
        } else {
            WINDOW_CLASS
        });
        let h_instance = GetModuleHandleW(null());
        let generated_icon = create_app_icon(LIGHT_THEME.accent, LIGHT_THEME.accent_end);
        let owns_icon = !generated_icon.is_null();
        let icon = if owns_icon {
            generated_icon
        } else {
            LoadIconW(null_mut(), IDI_APPLICATION)
        };
        let cursor = LoadCursorW(null_mut(), IDC_ARROW);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: h_instance,
            hIcon: icon,
            hCursor: cursor,
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon,
        };
        if RegisterClassExW(&class) == 0 {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return Err(format!(
                "无法注册窗口类：{}",
                std::io::Error::last_os_error()
            ));
        }

        let taskbar_name = wide("TaskbarCreated");
        let taskbar_message = RegisterWindowMessageW(taskbar_name.as_ptr());
        let mut app = App::new(store, settings, icon, owns_icon, taskbar_message, isolated);
        let title = wide(APP_NAME);
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            null_mut(),
            null_mut(),
            h_instance,
            &mut app as *mut App as *mut c_void,
        );
        if hwnd.is_null() {
            let error = std::io::Error::last_os_error();
            UnregisterClassW(class_name.as_ptr(), h_instance);
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return Err(format!("无法创建窗口：{error}"));
        }
        if let Some(error) = app.startup_error.take() {
            DestroyWindow(hwnd);
            UnregisterClassW(class_name.as_ptr(), h_instance);
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return Err(error);
        }

        if startup && (app.tray_added || isolated) {
            app.watch_edge();
        } else {
            app.show_list(false);
            app.warn_about_hotkeys();
        }
        let loop_result = app.message_loop();
        UnregisterClassW(class_name.as_ptr(), h_instance);
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
        loop_result
    }
}

#[derive(Default, Clone)]
struct Details {
    due: Option<Due>,
    images: Vec<ImageRef>,
}

impl Details {
    fn ids(&self) -> Vec<String> {
        self.images
            .iter()
            .map(|image| image.id().to_owned())
            .collect()
    }
}

struct App {
    hwnd: HWND,
    edit: HWND,
    search: HWND,
    quick: HWND,
    editing_id: Option<u64>,
    draft: String,
    details: Details,
    draft_details: Details,
    quick_details: Details,
    cleanup: Cleanup,
    cleaned: Option<Cleanup>,
    modal: bool,
    view: ListView,
    store: Option<TodoStore>,
    mode: Mode,
    filter: Filter,
    settings: Settings,
    autostart: bool,
    setting_focus: Option<usize>,
    panel: edge::Panel,
    selected_id: Option<u64>,
    scroll_row: usize,
    normal_rect: Option<RECT>,
    dpi: i32,
    hovered: HitTarget,
    pressed: HitTarget,
    tracking_mouse: bool,
    dragging_scroll: bool,
    drag_scroll_offset_y: i32,

    title_font: HFONT,
    subtitle_font: HFONT,
    body_font: HFONT,
    label_font: HFONT,
    input_font: HFONT,
    small_font: HFONT,
    small_bold_font: HFONT,
    done_font: HFONT,
    surface_brush: HBRUSH,
    arrow_cursor: HCURSOR,
    hand_cursor: HCURSOR,
    ibeam_cursor: HCURSOR,

    icon: HICON,
    owns_icon: bool,
    isolated: bool,
    tray_added: bool,
    taskbar_message: u32,
    startup_error: Option<String>,
    hotkey_failures: Vec<&'static str>,
}

impl App {
    fn new(
        store: Option<TodoStore>,
        settings: Settings,
        icon: HICON,
        owns_icon: bool,
        taskbar_message: u32,
        isolated: bool,
    ) -> Self {
        Self {
            hwnd: null_mut(),
            edit: null_mut(),
            search: null_mut(),
            quick: null_mut(),
            editing_id: None,
            draft: String::new(),
            details: Details::default(),
            draft_details: Details::default(),
            quick_details: Details::default(),
            cleanup: Cleanup::default(),
            cleaned: None,
            modal: false,
            view: ListView::default(),
            store,
            mode: Mode::List,
            filter: Filter::All,
            settings,
            autostart: false,
            setting_focus: None,
            panel: edge::Panel::default(),
            selected_id: None,
            scroll_row: 0,
            normal_rect: None,
            dpi: 96,
            hovered: HitTarget::None,
            pressed: HitTarget::None,
            tracking_mouse: false,
            dragging_scroll: false,
            drag_scroll_offset_y: 0,

            title_font: null_mut(),
            subtitle_font: null_mut(),
            body_font: null_mut(),
            label_font: null_mut(),
            input_font: null_mut(),
            small_font: null_mut(),
            small_bold_font: null_mut(),
            done_font: null_mut(),
            surface_brush: null_mut(),
            arrow_cursor: null_mut(),
            hand_cursor: null_mut(),
            ibeam_cursor: null_mut(),

            icon,
            owns_icon,
            isolated,
            tray_added: false,
            taskbar_message,
            startup_error: None,
            hotkey_failures: Vec::new(),
        }
    }

    fn store(&self) -> &TodoStore {
        self.store.as_ref().expect("打开窗口前须加载清单")
    }

    fn theme(&self) -> Theme {
        if self.settings.dark {
            DARK_THEME
        } else {
            LIGHT_THEME
        }
    }

    unsafe fn on_create(&mut self, hwnd: HWND) -> Result<(), String> {
        self.hwnd = hwnd;
        self.dpi = window_dpi(hwnd);
        if !self.isolated {
            if self.settings.hotkeys {
                self.register_hotkeys();
            }
            self.add_tray_icon();
        }
        Ok(())
    }

    // 登录后静默常驻时，首次打开窗口才加载编辑控件、字体和桌面主题。
    unsafe fn init_ui(&mut self) -> Result<(), String> {
        let hwnd = self.hwnd;
        self.arrow_cursor = LoadCursorW(null_mut(), IDC_ARROW);
        self.hand_cursor = LoadCursorW(null_mut(), IDC_HAND);
        self.ibeam_cursor = LoadCursorW(null_mut(), IDC_IBEAM);

        self.rebuild_fonts()?;
        self.rebuild_surface_brush()?;
        apply_dwm_theme(hwnd, self.theme());

        let instance = GetModuleHandleW(null());
        let edit_class = wide("EDIT");
        for (control, id, hint) in [
            (&mut self.edit, EDIT_ID, "添加一条待办"),
            (&mut self.search, SEARCH_ID, "搜索待办"),
            (&mut self.quick, QUICK_ID, "输入待办内容"),
        ] {
            *control = CreateWindowExW(
                0,
                edit_class.as_ptr(),
                null(),
                WS_CHILD | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                0,
                0,
                0,
                0,
                hwnd,
                id as HMENU,
                instance,
                null_mut(),
            );
            if control.is_null() {
                return Err(format!("无法创建输入控件 {hint}"));
            }
            let font = if id == SEARCH_ID {
                self.label_font
            } else {
                self.input_font
            };
            SendMessageW(*control, WM_SETFONT, font as WPARAM, 1);
            SendMessageW(*control, EM_SETLIMITTEXT, 300, 0);
            SendMessageW(*control, EM_SETCUEBANNER, 1, wide(hint).as_ptr() as LPARAM);
        }

        Ok(())
    }

    unsafe fn release_idle_ui(&mut self) {
        if self.edit.is_null() {
            return;
        }
        // 保留尚未保存的输入和编辑状态。
        if self.editing_id.is_some()
            || [self.edit, self.search, self.quick]
                .iter()
                .any(|&input| GetWindowTextLengthW(input) != 0)
        {
            return;
        }
        for input in [self.edit, self.search, self.quick] {
            DestroyWindow(input);
        }
        self.edit = null_mut();
        self.search = null_mut();
        self.quick = null_mut();
        self.free_fonts();
        DeleteObject(self.surface_brush);
        self.surface_brush = null_mut();
    }

    unsafe fn rebuild_fonts(&mut self) -> Result<(), String> {
        self.free_fonts();
        self.title_font = self.create_font(26, FW_BOLD as i32, 0);
        self.subtitle_font = self.create_font(20, FW_BOLD as i32, 0);
        self.body_font = self.create_font(15, FW_NORMAL as i32, 0);
        self.label_font = self.create_font(14, FW_NORMAL as i32, 0);
        self.input_font = self.create_font(15, FW_NORMAL as i32, 0);
        self.small_font = self.create_font(13, FW_NORMAL as i32, 0);
        self.small_bold_font = self.create_font(13, FW_SEMIBOLD as i32, 0);
        self.done_font = self.create_font(15, FW_NORMAL as i32, 1);

        if self.title_font.is_null()
            || self.subtitle_font.is_null()
            || self.body_font.is_null()
            || self.label_font.is_null()
            || self.input_font.is_null()
            || self.small_font.is_null()
            || self.small_bold_font.is_null()
            || self.done_font.is_null()
        {
            return Err("无法创建界面字体".to_owned());
        }
        if !self.edit.is_null() {
            SendMessageW(self.edit, WM_SETFONT, self.input_font as WPARAM, 1);
            SendMessageW(self.quick, WM_SETFONT, self.input_font as WPARAM, 1);
            SendMessageW(self.search, WM_SETFONT, self.label_font as WPARAM, 1);
        }
        Ok(())
    }

    unsafe fn free_fonts(&mut self) {
        for font in [
            &mut self.title_font,
            &mut self.subtitle_font,
            &mut self.body_font,
            &mut self.label_font,
            &mut self.input_font,
            &mut self.small_font,
            &mut self.small_bold_font,
            &mut self.done_font,
        ] {
            if !font.is_null() {
                DeleteObject(*font as HGDIOBJ);
                *font = null_mut();
            }
        }
    }

    unsafe fn rebuild_surface_brush(&mut self) -> Result<(), String> {
        if !self.surface_brush.is_null() {
            DeleteObject(self.surface_brush as HGDIOBJ);
            self.surface_brush = null_mut();
        }
        self.surface_brush = CreateSolidBrush(self.theme().surface.colorref());
        if self.surface_brush.is_null() {
            return Err("无法创建画刷资源".to_owned());
        }
        Ok(())
    }

    fn create_font(&self, logical_height: i32, weight: i32, strikeout: u32) -> HFONT {
        let face = wide("Microsoft YaHei UI");
        unsafe {
            CreateFontW(
                -self.px(logical_height),
                0,
                0,
                0,
                weight,
                0,
                0,
                strikeout,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                face.as_ptr(),
            )
        }
    }

    unsafe fn toggle_theme(&mut self) {
        self.apply_setting(Setting::Dark);
    }

    unsafe fn unregister_hotkeys(&mut self) {
        for key in [HOTKEY_LIST, HOTKEY_ADD, HOTKEY_PREVIEW] {
            UnregisterHotKey(self.hwnd, key);
        }
        self.hotkey_failures.clear();
    }

    unsafe fn register_hotkeys(&mut self) {
        let modifiers = MOD_CONTROL | MOD_ALT;
        let entries = [
            (HOTKEY_LIST, 'T' as u32, "Ctrl+Alt+T  打开清单"),
            (HOTKEY_ADD, 'N' as u32, "Ctrl+Alt+N  快速添加"),
            (HOTKEY_PREVIEW, 'P' as u32, "Ctrl+Alt+P  快速预览"),
        ];
        for (id, key, label) in entries {
            if RegisterHotKey(self.hwnd, id, modifiers, key) == 0 {
                self.hotkey_failures.push(label);
            }
        }
    }

    fn warn_about_hotkeys(&self) {
        if self.hotkey_failures.is_empty() {
            return;
        }
        let mut message = String::from("以下全局快捷键已被其他程序占用：\n\n");
        for label in &self.hotkey_failures {
            message.push_str(label);
            message.push('\n');
        }
        message.push_str("\n仍可从托盘图标打开对应功能。");
        unsafe {
            message_box(self.hwnd, &message, "快捷键不可用", MB_OK | MB_ICONWARNING);
        }
    }

    unsafe fn add_tray_icon(&mut self) {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = self.icon;
        set_notify_tip(&mut data, "TODOList｜单击打开清单，右键查看菜单");
        self.tray_added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
    }

    unsafe fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        Shell_NotifyIconW(NIM_DELETE, &data);
        self.tray_added = false;
    }

    fn message_loop(&mut self) -> Result<(), String> {
        unsafe {
            let mut message: MSG = zeroed();
            loop {
                let result = GetMessageW(&mut message, null_mut(), 0, 0);
                if result == -1 {
                    return Err(format!("消息循环异常：{}", std::io::Error::last_os_error()));
                }
                if result == 0 {
                    return Ok(());
                }
                if message.message == WM_KEYDOWN {
                    let key = message.wParam as u16;
                    if matches!(self.mode, Mode::List | Mode::Add)
                        && GetKeyState(VK_CONTROL as i32) < 0
                    {
                        if key == b'D' as u16 {
                            self.edit_due();
                            continue;
                        }
                        if key == b'I' as u16 {
                            self.edit_images(None);
                            continue;
                        }
                    }
                    if key == VK_OEM_COMMA && GetKeyState(VK_CONTROL as i32) < 0 {
                        self.show_settings();
                        continue;
                    }
                    if self.mode == Mode::List
                        && key == b'F' as u16
                        && GetKeyState(VK_CONTROL as i32) < 0
                    {
                        self.focus_search();
                        continue;
                    }
                    if message.hwnd == self.search {
                        match key {
                            VK_ESCAPE => {
                                self.clear_search();
                                continue;
                            }
                            VK_DOWN | VK_RETURN => {
                                SetFocus(self.hwnd);
                                continue;
                            }
                            _ => {}
                        }
                    } else if message.hwnd == self.edit || message.hwnd == self.quick {
                        match key {
                            VK_RETURN => {
                                self.submit_input();
                                continue;
                            }
                            VK_ESCAPE => {
                                if self.mode == Mode::Add {
                                    self.cancel_add();
                                } else {
                                    self.cancel_edit();
                                }
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    unsafe fn handle_message(
        &mut self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if self.modal && matches!(message, WM_HOTKEY | WM_TRAY | WM_WAKE_EXISTING | WM_CLOSE) {
            return 0;
        }
        if message == self.taskbar_message && !self.isolated && self.taskbar_message != 0 {
            self.tray_added = false;
            self.add_tray_icon();
            return 0;
        }
        match message {
            WM_CREATE => match self.on_create(hwnd) {
                Ok(()) => 0,
                Err(error) => {
                    self.startup_error = Some(error);
                    -1
                }
            },
            WM_PAINT => {
                self.paint();
                0
            }
            WM_ERASEBKGND => 1,
            WM_TIMECHANGE => {
                self.schedule_date_refresh();
                self.invalidate();
                0
            }
            WM_TIMER if wparam == DATE_TIMER => {
                self.schedule_date_refresh();
                self.invalidate();
                0
            }
            WM_TIMER if wparam == edge::PANEL_TIMER => {
                self.on_panel_timer();
                0
            }
            WM_INPUT => {
                self.on_pointer_input();
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_PRINTCLIENT => {
                self.render(wparam as HDC, client_rect(hwnd));
                0
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                self.panel.reset_monitor();
                self.schedule_date_refresh();
                self.invalidate();
                if self.panel.open() && !self.modal {
                    self.hide_window();
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_SYSCOMMAND if wparam as u32 & 0xfff0 == SC_MINIMIZE => {
                self.hide_window();
                0
            }
            WM_SIZE => {
                if wparam as u32 == SIZE_MINIMIZED {
                    self.hide_window();
                } else {
                    self.layout_children();
                    self.clamp_scroll();
                    self.invalidate();
                }
                0
            }
            WM_DPICHANGED_MSG => {
                let new_dpi = (wparam & 0xffff) as i32;
                if new_dpi > 0 && new_dpi != self.dpi {
                    self.dpi = new_dpi;
                    if !self.edit.is_null() {
                        if let Err(error) = self.rebuild_fonts() {
                            self.show_error("无法更新界面字体", &error);
                        }
                    }
                    let suggested = &*(lparam as *const RECT);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    self.layout_children();
                    self.clamp_scroll();
                    self.invalidate();
                }
                0
            }
            WM_EXITSIZEMOVE => {
                if self.mode == Mode::List && !self.panel.open() && is_visible(hwnd) {
                    self.normal_rect = Some(window_rect(hwnd));
                }
                0
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam as *mut MINMAXINFO);
                let (client_width, client_height) = match self.mode {
                    Mode::List => (420, 430),
                    Mode::Preview => (340, 300),
                    Mode::Add => (420, 206),
                    Mode::Settings => (460, 506),
                };
                let (width, height) = self.window_size_for_client(client_width, client_height);
                info.ptMinTrackSize.x = width;
                info.ptMinTrackSize.y = height;
                0
            }
            WM_KEYDOWN => self.on_key(wparam as u16),
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xffff) as u16 as i16;
                let step = if delta > 0 { -2 } else { 2 };
                self.scroll_by(step);
                0
            }
            WM_MOUSEMOVE => {
                self.on_mouse_move(lparam);
                0
            }
            WM_MOUSELEAVE => {
                self.tracking_mouse = false;
                self.set_hover(HitTarget::None);
                0
            }
            WM_LBUTTONDOWN => {
                self.on_mouse_down(lparam);
                0
            }
            WM_LBUTTONUP => {
                self.on_mouse_up(lparam);
                0
            }
            WM_LBUTTONDBLCLK => {
                self.on_double_click(lparam);
                0
            }
            WM_CAPTURECHANGED => {
                self.dragging_scroll = false;
                self.pressed = HitTarget::None;
                if self.panel.open() {
                    self.on_pointer_input();
                }
                0
            }
            WM_SETCURSOR => {
                if (lparam & 0xffff) as u32 == HTCLIENT {
                    let cursor = if matches!(self.hovered, HitTarget::InlineBar | HitTarget::Search)
                    {
                        self.ibeam_cursor
                    } else if self.hovered.is_clickable() || self.dragging_scroll {
                        self.hand_cursor
                    } else {
                        self.arrow_cursor
                    };
                    if !cursor.is_null() {
                        SetCursor(cursor);
                        return 1;
                    }
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_COMMAND => {
                self.on_command(wparam);
                0
            }
            WM_HOTKEY => {
                match wparam as i32 {
                    HOTKEY_LIST => self.show_list(false),
                    HOTKEY_ADD => self.show_add(),
                    HOTKEY_PREVIEW => self.show_list(true),
                    _ => {}
                }
                0
            }
            WM_WAKE_EXISTING => {
                self.show_list(false);
                0
            }
            WM_TRAY => {
                self.on_tray(lparam);
                0
            }
            WM_CTLCOLOREDIT => {
                let device = wparam as HDC;
                let theme = self.theme();
                SetTextColor(device, theme.text.colorref());
                SetBkColor(device, theme.surface.colorref());
                self.surface_brush as LRESULT
            }
            WM_CLOSE => {
                self.hide_window();
                0
            }
            WM_DESTROY => {
                self.on_destroy();
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }

    unsafe fn on_destroy(&mut self) {
        KillTimer(self.hwnd, DATE_TIMER);
        self.panel.stop(self.hwnd);
        self.remove_tray_icon();
        self.unregister_hotkeys();
        if self.owns_icon {
            DestroyIcon(self.icon);
        }
        self.free_fonts();
        if !self.surface_brush.is_null() {
            DeleteObject(self.surface_brush as HGDIOBJ);
            self.surface_brush = null_mut();
        }
        PostQuitMessage(0);
    }

    unsafe fn on_key(&mut self, key: u16) -> LRESULT {
        if self.mode == Mode::Settings {
            self.settings_key(key);
            return 0;
        }
        if self.mode == Mode::Add {
            if key == VK_ESCAPE {
                self.cancel_add();
            }
            return 0;
        }
        let control_down = GetKeyState(VK_CONTROL as i32) < 0;
        let alt_down = GetKeyState(VK_MENU as i32) < 0;
        match key {
            VK_UP => self.move_selection(-1),
            VK_DOWN => self.move_selection(1),
            VK_RETURN | VK_SPACE => self.toggle_selected(),
            VK_DELETE => self.delete_selected(),
            VK_F2 => {
                if let Some(id) = self.selected_id {
                    self.start_edit(id);
                }
            }
            value if value == b'S' as u16 && !control_down && !alt_down => {
                if let Some(id) = self.selected_id {
                    self.star_id(id);
                }
            }
            VK_ESCAPE if self.mode == Mode::List && self.editing_id.is_some() => self.cancel_edit(),
            VK_ESCAPE if self.mode == Mode::List && GetWindowTextLengthW(self.search) > 0 => {
                self.clear_search()
            }
            VK_ESCAPE => self.hide_window(),
            value if (value == VK_INSERT || value == b'N' as u16) && !control_down && !alt_down => {
                self.new_todo();
            }
            value if value == b'Z' as u16 && control_down => self.undo_delete(),
            value if self.mode == Mode::List && !control_down && !alt_down => match value {
                VK_1 => self.set_filter(Filter::All),
                VK_2 => self.set_filter(Filter::Pending),
                VK_3 => self.set_filter(Filter::Done),
                VK_4 => self.set_filter(Filter::Important),
                _ => {}
            },
            _ => {}
        }
        0
    }

    unsafe fn on_command(&mut self, wparam: WPARAM) {
        let control_id = wparam & 0xffff;
        let code = ((wparam >> 16) & 0xffff) as u32;
        if control_id == SEARCH_ID && code == EN_CHANGE {
            self.refresh_view();
            self.scroll_row = 0;
            self.selected_id = self.id_at(0);
        }
        if matches!(code, EN_KILLFOCUS | EN_SETFOCUS) {
            if self.panel.open() && code == EN_KILLFOCUS {
                self.on_pointer_input();
            }
            if !self.modal && code == EN_KILLFOCUS && control_id != QUICK_ID {
                let input = if control_id == SEARCH_ID {
                    self.search
                } else {
                    self.edit
                };
                if GetWindowTextLengthW(input) == 0 {
                    ShowWindow(input, SW_HIDE);
                }
            }
            self.invalidate();
        }
    }

    unsafe fn on_tray(&mut self, lparam: LPARAM) {
        let event = lparam as u32;
        if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
            self.show_list(false);
            return;
        }
        if event != WM_RBUTTONUP {
            return;
        }

        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let open = wide("打开清单");
        let add = wide("快速添加");
        let preview = wide("快速预览");
        let theme_label = wide(if !self.settings.dark {
            "切换深色主题"
        } else {
            "切换浅色主题"
        });
        let exit = wide("退出");
        AppendMenuW(menu, MF_STRING, MENU_LIST as usize, open.as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_ADD as usize, add.as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_PREVIEW as usize, preview.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            MF_STRING,
            MENU_SETTINGS as usize,
            wide("设置").as_ptr(),
        );
        AppendMenuW(menu, MF_STRING, MENU_THEME as usize, theme_label.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, exit.as_ptr());

        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(self.hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            self.hwnd,
            null(),
        ) as u32;
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match command {
            MENU_LIST => self.show_list(false),
            MENU_ADD => self.show_add(),
            MENU_PREVIEW => self.show_list(true),
            MENU_THEME => self.toggle_theme(),
            MENU_SETTINGS => self.show_settings(),
            MENU_EXIT => {
                DestroyWindow(self.hwnd);
            }
            _ => {}
        }
    }

    fn hide_window(&mut self) {
        unsafe {
            if !self.tray_added && !self.isolated {
                self.add_tray_icon();
            }
            if self.mode == Mode::List
                && !self.panel.open()
                && is_visible(self.hwnd)
                && IsIconic(self.hwnd) == 0
                && IsZoomed(self.hwnd) == 0
            {
                self.normal_rect = Some(window_rect(self.hwnd));
            }
            KillTimer(self.hwnd, DATE_TIMER);
            self.hide_panel_or_window();
            self.view = ListView::default();
            self.release_idle_ui();
            // 撤销、活动导入和编辑都需要保留原有附件引用。
            if self.edit.is_null()
                && self.details.images.is_empty()
                && self.quick_details.images.is_empty()
                && self.store.as_ref().is_some_and(|store| !store.can_undo())
            {
                self.store = None;
            }
            self.watch_edge();
        }
    }

    unsafe fn change_mode(&mut self, mode: Mode) -> bool {
        if self.store.is_none() {
            match data_directory().and_then(TodoStore::load) {
                Ok(store) => self.store = Some(store),
                Err(error) => {
                    self.show_error("无法打开清单", &error);
                    return false;
                }
            }
        }
        if self.edit.is_null() {
            if let Err(error) = self.init_ui() {
                self.show_error("无法打开界面", &error);
                DestroyWindow(self.hwnd);
                return false;
            }
        }
        self.panel.stop(self.hwnd);
        KillTimer(self.hwnd, DATE_TIMER);
        if IsIconic(self.hwnd) != 0 || IsZoomed(self.hwnd) != 0 {
            ShowWindow(self.hwnd, SW_RESTORE);
        }
        if self.panel.open() {
            self.hide_panel_or_window();
        } else if self.mode == Mode::List && is_visible(self.hwnd) {
            self.normal_rect = Some(window_rect(self.hwnd));
        }
        self.mode = mode;
        self.hovered = HitTarget::None;
        self.pressed = HitTarget::None;
        self.dragging_scroll = false;
        let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
        let resize = WS_THICKFRAME | WS_MAXIMIZEBOX;
        let style = if matches!(mode, Mode::Add | Mode::Settings) {
            style & !resize
        } else {
            style | resize
        };
        SetWindowLongW(self.hwnd, GWL_STYLE, style as i32);
        true
    }

    unsafe fn schedule_date_refresh(&self) {
        KillTimer(self.hwnd, DATE_TIMER);
        if !matches!(self.mode, Mode::List | Mode::Preview) || !is_visible(self.hwnd) {
            return;
        }
        let due = self
            .store()
            .todos()
            .iter()
            .filter(|t| !t.done)
            .filter_map(|t| t.due);
        SetTimer(
            self.hwnd,
            DATE_TIMER,
            crate::time::next_refresh_ms(due),
            None,
        );
    }

    unsafe fn show_list(&mut self, preview: bool) {
        if !self.change_mode(if preview { Mode::Preview } else { Mode::List }) {
            return;
        }
        self.refresh_view();
        let rect = if preview {
            self.selected_id = self.id_at(0);
            self.scroll_row = 0;
            self.preview_rect()
        } else {
            self.normal_rect
                .unwrap_or_else(|| self.centered_rect(856, 602))
        };
        self.present(rect);
        self.schedule_date_refresh();
        self.ensure_selection();
        self.ensure_selected_visible();
        self.invalidate();
    }

    unsafe fn show_add(&mut self) {
        if !self.change_mode(Mode::Add) {
            return;
        }
        self.present(self.centered_rect(520, 206));
        SendMessageW(self.quick, EM_SETSEL, 0, -1);
    }

    unsafe fn present(&self, rect: RECT) {
        SetWindowPos(
            self.hwnd,
            if matches!(self.mode, Mode::List | Mode::Settings) {
                HWND_NOTOPMOST
            } else {
                HWND_TOPMOST
            },
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
        SetFocus(self.hwnd);
        self.layout_children();
        BringWindowToTop(self.hwnd);
        SetForegroundWindow(self.hwnd);
        if self.mode == Mode::Add {
            SetFocus(self.quick);
        }
        self.invalidate();
    }

    unsafe fn new_todo(&mut self) {
        if self.mode == Mode::List && self.editing_id.is_none() {
            self.focus_inline_edit();
        } else {
            self.show_add();
        }
    }

    unsafe fn focus_inline_edit(&self) {
        ShowWindow(self.edit, SW_SHOW);
        SetFocus(self.edit);
        SendMessageW(self.edit, EM_SETSEL, usize::MAX, -1);
    }

    unsafe fn focus_search(&self) {
        ShowWindow(self.search, SW_SHOW);
        SetFocus(self.search);
        SendMessageW(self.search, EM_SETSEL, 0, -1);
    }

    unsafe fn clear_search(&mut self) {
        SetWindowTextW(self.search, null());
        SetFocus(self.hwnd);
        ShowWindow(self.search, SW_HIDE);
    }

    unsafe fn start_edit(&mut self, id: u64) {
        if self.mode == Mode::Preview {
            self.show_list(false);
            self.reveal(id);
        }
        if self.editing_id != Some(id) {
            let todo = self
                .store()
                .todos()
                .iter()
                .find(|todo| todo.id == id)
                .unwrap();
            let images = match self.hold_images(&todo.images) {
                Ok(images) => images,
                Err(e) => {
                    self.show_error("读取图片失败", &e);
                    return;
                }
            };
            let details = Details {
                due: todo.due,
                images,
            };
            if let Some(previous) = self.editing_id {
                let current = self
                    .store()
                    .todos()
                    .iter()
                    .find(|todo| todo.id == previous)
                    .unwrap();
                if window_text(self.edit) != current.text
                    || self.details.due != current.due
                    || self.details.ids() != current.images
                {
                    let answer = MessageBoxW(
                        self.hwnd,
                        wide("当前待办有未保存的修改。放弃修改并编辑另一条待办？").as_ptr(),
                        wide(APP_NAME).as_ptr(),
                        MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                    );
                    if answer != IDOK {
                        self.focus_inline_edit();
                        return;
                    }
                }
            } else {
                self.draft = window_text(self.edit);
                self.draft_details = std::mem::take(&mut self.details);
            }
            let todo = self
                .store()
                .todos()
                .iter()
                .find(|todo| todo.id == id)
                .unwrap();
            let text = wide(&todo.text);
            self.details = details;
            self.editing_id = Some(id);
            self.selected_id = Some(id);
            SetWindowTextW(self.edit, text.as_ptr());
            self.layout_children();
        }
        self.focus_inline_edit();
        SendMessageW(self.edit, EM_SETSEL, 0, -1);
        self.invalidate();
    }

    unsafe fn cancel_edit(&mut self) {
        if self.editing_id.take().is_some() {
            SetWindowTextW(self.edit, wide(&self.draft).as_ptr());
            self.draft.clear();
            self.details = std::mem::take(&mut self.draft_details);
            self.layout_children();
        }
        SetFocus(self.hwnd);
        self.invalidate();
    }

    unsafe fn submit_input(&mut self) {
        let quick = self.mode == Mode::Add;
        let input = if quick { self.quick } else { self.edit };
        let Some(text) = normalize_input(&window_text(input)) else {
            MessageBeep(MB_ICONWARNING);
            SetFocus(input);
            return;
        };
        if !quick {
            if let Some(id) = self.editing_id {
                if let Err(error) = self.store.as_mut().unwrap().edit(
                    id,
                    text,
                    self.details.due,
                    self.details.ids(),
                ) {
                    self.show_error("编辑失败", &error);
                    return;
                }
                self.cancel_edit();
                self.refresh_view();
                self.ensure_selection();
                self.ensure_selected_visible();
                return;
            }
        }
        let important = !quick && self.filter == Filter::Important;
        let details = if quick {
            &mut self.quick_details
        } else {
            &mut self.details
        };
        match self
            .store
            .as_mut()
            .unwrap()
            .add(text, important, details.due, details.ids())
        {
            Ok(id) => {
                *details = Details::default();
                SetWindowTextW(input, null());
                self.reveal(id);
                if quick {
                    self.hide_window();
                } else {
                    self.focus_inline_edit();
                }
            }
            Err(error) => self.show_error("添加失败", &error),
        }
    }

    unsafe fn cancel_add(&mut self) {
        self.quick_details = Details::default();
        SetWindowTextW(self.quick, null());
        self.hide_window();
    }

    fn refresh_view(&mut self) {
        self.view = if self.mode == Mode::Preview {
            ListView::new(self.store().todos(), Filter::All, "")
        } else {
            let query = unsafe { window_text(self.search) };
            ListView::new(self.store().todos(), self.filter, &query)
        };
        self.hovered = HitTarget::None;
        self.clamp_scroll();
        unsafe {
            self.schedule_date_refresh();
            self.invalidate();
        }
    }

    fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.refresh_view();
        self.scroll_row = 0;
        self.selected_id = self.id_at(0);
    }

    fn id_at(&self, position: usize) -> Option<u64> {
        self.view
            .indices
            .get(position)
            .map(|&index| self.store().todos()[index].id)
    }

    fn position(&self, id: u64) -> Option<usize> {
        self.view
            .indices
            .iter()
            .position(|&i| self.store().todos()[i].id == id)
    }

    fn reveal(&mut self, id: u64) {
        self.refresh_view();
        if self.position(id).is_none() {
            if unsafe { GetWindowTextLengthW(self.search) } > 0 {
                unsafe {
                    self.clear_search();
                }
            }
            if self.position(id).is_none() {
                self.set_filter(Filter::All);
            }
        }
        self.selected_id = Some(id);
        self.ensure_selected_visible();
    }

    fn clamp_scroll(&mut self) {
        let maximum = self
            .view
            .indices
            .len()
            .saturating_sub(self.layout().visible_rows());
        self.scroll_row = self.scroll_row.min(maximum);
    }

    fn ensure_selection(&mut self) {
        if self.selected_id.and_then(|id| self.position(id)).is_none() {
            self.selected_id = self.id_at(0);
        }
    }

    fn move_selection(&mut self, change: isize) {
        let Some(position) = self.selected_id.and_then(|id| self.position(id)) else {
            return;
        };
        let next = position
            .saturating_add_signed(change)
            .min(self.view.indices.len() - 1);
        self.selected_id = self.id_at(next);
        self.ensure_selected_visible();
        unsafe {
            self.invalidate_rows();
        }
    }

    fn ensure_selected_visible(&mut self) {
        if let Some(position) = self.selected_id.and_then(|id| self.position(id)) {
            let rows = self.layout().visible_rows();
            self.scroll_row = self
                .scroll_row
                .clamp((position + 1).saturating_sub(rows), position);
        }
    }

    fn select_nearest(&mut self, old_position: usize) {
        self.selected_id = self.id_at(old_position.min(self.view.indices.len().saturating_sub(1)));
        self.ensure_selected_visible();
    }

    fn toggle_id(&mut self, id: u64) {
        let position = self.position(id).unwrap();
        match self.store.as_mut().unwrap().toggle(id) {
            Ok(()) => {
                self.refresh_view();
                self.select_nearest(position);
            }
            Err(error) => unsafe { self.show_error("更新失败", &error) },
        }
    }

    fn toggle_selected(&mut self) {
        if let Some(id) = self.selected_id {
            self.toggle_id(id);
        }
    }

    fn star_id(&mut self, id: u64) {
        let position = self.position(id).unwrap();
        match self.store.as_mut().unwrap().toggle_important(id) {
            Ok(()) => {
                self.refresh_view();
                self.select_nearest(self.position(id).unwrap_or(position));
            }
            Err(error) => unsafe { self.show_error("更新重要标记失败", &error) },
        }
    }

    fn delete_id(&mut self, id: u64) {
        let position = self.position(id).unwrap();
        match self.store.as_mut().unwrap().remove(id) {
            Ok(()) => {
                self.refresh_view();
                if self.editing_id == Some(id) {
                    unsafe {
                        self.cancel_edit();
                    }
                }
                self.select_nearest(position);
            }
            Err(error) => unsafe { self.show_error("删除失败", &error) },
        }
    }

    fn delete_selected(&mut self) {
        if let Some(id) = self.selected_id {
            self.delete_id(id);
        }
    }

    fn undo_delete(&mut self) {
        match self.store.as_mut().unwrap().undo_remove() {
            Ok(Some(id)) => self.reveal(id),
            Ok(None) => {}
            Err(error) => unsafe { self.show_error("撤销失败", &error) },
        }
    }

    unsafe fn scroll_by(&mut self, rows: i32) {
        if matches!(self.mode, Mode::Add | Mode::Settings) {
            return;
        }
        let previous = self.scroll_row;
        self.scroll_row = self.scroll_row.saturating_add_signed(rows as isize);
        self.clamp_scroll();
        if previous != self.scroll_row {
            self.hovered = HitTarget::None;
            self.invalidate_rows();
        }
    }

    fn px(&self, logical_pixels: i32) -> i32 {
        (logical_pixels * self.dpi + 48) / 96
    }

    fn pxf(&self, logical_pixels: f32) -> f32 {
        logical_pixels * self.dpi as f32 / 96.0
    }

    fn layout(&self) -> layout::Layout {
        let bounds = unsafe { client_rect(self.hwnd) };
        layout::Layout::new(bounds.right, bounds.bottom, self.dpi, self.mode)
    }
    fn scrollbar_rects(&self, card: RECT, total: usize, visible: usize) -> Option<(RECT, RECT)> {
        if total <= visible {
            return None;
        }
        let track_w = self.px(5).max(4);
        let track = RECT {
            left: card.right - self.px(8) - track_w + self.px(2),
            top: card.top + self.px(10),
            right: card.right - self.px(6),
            bottom: card.bottom - self.px(10),
        };
        let track_h = (track.bottom - track.top).max(1);
        let thumb_h = ((track_h as i64 * visible as i64 / total as i64) as i32)
            .max(self.px(26))
            .min(track_h);
        let max_scroll = total.saturating_sub(visible).max(1);
        let travel = (track_h - thumb_h).max(0);
        let thumb_top =
            track.top + (travel as i64 * self.scroll_row as i64 / max_scroll as i64) as i32;
        let thumb = RECT {
            left: track.left,
            top: thumb_top,
            right: track.right,
            bottom: thumb_top + thumb_h,
        };
        Some((track, thumb))
    }

    fn hit_test(&self, x: i32, y: i32) -> HitTarget {
        let l = self.layout();
        let hit = |rect| pt_in_rect(rect, x, y);
        if matches!(self.mode, Mode::List | Mode::Add) {
            if hit(l.due_button()) {
                return HitTarget::SetDeadline;
            }
            if hit(l.image_button()) {
                return HitTarget::Images;
            }
        }
        if self.mode == Mode::Settings {
            return self.settings_hit(&l, x, y);
        }
        if self.mode == Mode::List && hit(l.settings()) {
            return HitTarget::Settings;
        }
        if self.panel.open() && hit(l.hide_panel()) {
            return HitTarget::HidePanel;
        }
        if self.mode == Mode::Add {
            let (cancel, submit) = l.add_actions();
            if hit(submit) {
                return HitTarget::AddSubmitBtn;
            }
            if hit(cancel) {
                return HitTarget::AddCancelBtn;
            }
            if hit(l.composer()) {
                return HitTarget::InlineBar;
            }
            return HitTarget::None;
        }
        if hit(l.theme()) {
            return HitTarget::ThemeToggle;
        }
        if hit(l.preview()) {
            return if self.mode == Mode::Preview || self.panel.open() {
                HitTarget::ExpandToList
            } else {
                HitTarget::Preview
            };
        }
        if self.mode == Mode::List {
            if hit(l.search()) {
                if hit(l.clear_search()) && unsafe { GetWindowTextLengthW(self.search) } > 0 {
                    return HitTarget::ClearSearch;
                }
                return HitTarget::Search;
            }
            if hit(l.submit()) {
                return HitTarget::InlineSubmit;
            }
            if self.editing_id.is_some() && hit(l.cancel_edit()) {
                return HitTarget::CancelEdit;
            }
            if hit(l.composer()) {
                return HitTarget::InlineBar;
            }
            for (i, filter) in Filter::ALL.into_iter().enumerate() {
                if hit(l.filter(i)) {
                    return HitTarget::FilterTab(filter);
                }
            }
        }
        if self.store().can_undo() && hit(l.undo().1) {
            return HitTarget::UndoBtn;
        }
        let card = l.card();
        if !hit(card) {
            return HitTarget::None;
        }
        if self.view.indices.is_empty() {
            if self.show_empty_button() && hit(l.empty_button()) {
                return HitTarget::EmptyAddBtn;
            }
            return HitTarget::None;
        }
        let visible = l.visible_rows();
        let scrollbar = self.scrollbar_rects(card, self.view.indices.len(), visible);
        if let Some((track, thumb)) = scrollbar {
            if x >= track.left - self.px(4) && y >= track.top && y < track.bottom {
                return if y >= thumb.top && y < thumb.bottom {
                    HitTarget::ScrollbarThumb
                } else {
                    HitTarget::ScrollbarTrack
                };
            }
        }
        for offset in 0..visible {
            let row = l.row(offset, scrollbar.is_some());
            if !hit(row) {
                continue;
            }
            let Some(&index) = self.view.indices.get(self.scroll_row + offset) else {
                break;
            };
            let todo = &self.store().todos()[index];
            let id = todo.id;
            if !todo.images.is_empty() && hit(l.image_badge(row)) {
                return HitTarget::PreviewImages(id);
            }
            let plain = todo.plain();
            let (edit, delete, star) = l.row_actions(row, plain);
            if x < l.checkbox_right(row) {
                return HitTarget::RowCheckbox(id);
            }
            if hit(star) {
                return HitTarget::RowStar(id);
            }
            if self.show_actions(id) {
                if hit(edit) {
                    return HitTarget::RowEdit(id);
                }
                if hit(delete) {
                    return HitTarget::RowDelete(id);
                }
            }
            return HitTarget::RowBody(id);
        }
        HitTarget::None
    }

    fn show_actions(&self, id: u64) -> bool {
        self.hovered.row_id() == Some(id) || self.selected_id == Some(id)
    }

    fn searching(&self) -> bool {
        self.mode == Mode::List && unsafe { GetWindowTextLengthW(self.search) } > 0
    }

    fn show_empty_button(&self) -> bool {
        self.mode == Mode::Preview || (!self.searching() && self.filter != Filter::Done)
    }
    unsafe fn on_mouse_move(&mut self, lparam: LPARAM) {
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            if TrackMouseEvent(&mut tme) != 0 {
                self.tracking_mouse = true;
            }
        }

        let x = (lparam & 0xffff) as u16 as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;

        if self.dragging_scroll {
            let card = self.layout().card();
            let total = self.view.indices.len();
            let visible = self.layout().visible_rows();
            if let Some((track, thumb)) = self.scrollbar_rects(card, total, visible) {
                let travel = ((track.bottom - track.top) - (thumb.bottom - thumb.top)).max(1);
                let max_scroll = total.saturating_sub(visible);
                let desired_top = (y - self.drag_scroll_offset_y - track.top).clamp(0, travel);
                let next_row = ((desired_top as i64 * max_scroll as i64 + travel as i64 / 2)
                    / travel as i64) as usize;
                if next_row != self.scroll_row {
                    self.scroll_row = next_row.min(max_scroll);
                    self.invalidate_rows();
                }
            }
            return;
        }

        let target = self.hit_test(x, y);
        self.set_hover(target);
    }

    unsafe fn set_hover(&mut self, target: HitTarget) {
        if self.hovered == target {
            return;
        }
        let previous = std::mem::replace(&mut self.hovered, target);
        let l = self.layout();
        for hit in [previous, target] {
            let region = if let Some(id) = hit.row_id() {
                let visible = l.visible_rows();
                let Some(offset) = self
                    .view
                    .indices
                    .iter()
                    .skip(self.scroll_row)
                    .take(visible)
                    .position(|&i| self.store().todos()[i].id == id)
                else {
                    continue;
                };
                let mut row = l.row(offset, self.view.indices.len() > visible);
                row.bottom += 1;
                row
            } else {
                match hit {
                    HitTarget::None | HitTarget::InlineBar | HitTarget::Search => continue,
                    HitTarget::SetDeadline => l.due_button(),
                    HitTarget::Images => l.image_button(),
                    HitTarget::InlineSubmit => l.submit(),
                    HitTarget::CancelEdit => l.cancel_edit(),
                    HitTarget::ClearSearch => l.clear_search(),
                    HitTarget::FilterTab(filter) => l.filter(filter as usize),
                    HitTarget::ThemeToggle => l.theme(),
                    HitTarget::Settings => l.settings(),
                    HitTarget::HidePanel => l.hide_panel(),
                    HitTarget::Setting(setting) => l.setting_rect(setting),
                    HitTarget::ExpandToList | HitTarget::Preview => l.preview(),
                    HitTarget::EmptyAddBtn => l.empty_button(),
                    HitTarget::UndoBtn => l.undo().1,
                    HitTarget::AddSubmitBtn => l.add_actions().1,
                    HitTarget::AddCancelBtn => l.add_actions().0,
                    _ => l.card(),
                }
            };
            InvalidateRect(self.hwnd, &region, 0);
        }
    }

    unsafe fn on_mouse_down(&mut self, lparam: LPARAM) {
        let x = (lparam & 0xffff) as u16 as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
        let target = self.hit_test(x, y);
        self.pressed = target;

        match target {
            HitTarget::Search => {
                self.focus_search();
            }
            HitTarget::InlineBar => {
                if self.mode == Mode::List {
                    self.focus_inline_edit();
                } else {
                    SetFocus(self.quick);
                }
            }
            HitTarget::RowCheckbox(id) => {
                SetFocus(self.hwnd);
                self.selected_id = Some(id);
                self.toggle_id(id);
                self.pressed = HitTarget::None;
            }
            HitTarget::RowBody(id) => {
                SetFocus(self.hwnd);
                if self.selected_id != Some(id) {
                    self.selected_id = Some(id);
                    self.invalidate_rows();
                }
            }
            HitTarget::ScrollbarThumb => {
                let card = self.layout().card();
                let total = self.view.indices.len();
                let visible = self.layout().visible_rows();
                if let Some((_, thumb)) = self.scrollbar_rects(card, total, visible) {
                    self.dragging_scroll = true;
                    self.drag_scroll_offset_y = y - thumb.top;
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::ScrollbarTrack => {
                let card = self.layout().card();
                let total = self.view.indices.len();
                let visible = self.layout().visible_rows();
                if let Some((track, thumb)) = self.scrollbar_rects(card, total, visible) {
                    let thumb_h = thumb.bottom - thumb.top;
                    let travel = ((track.bottom - track.top) - thumb_h).max(1);
                    let max_scroll = total.saturating_sub(visible);
                    let desired = (y - track.top - thumb_h / 2).clamp(0, travel);
                    self.scroll_row = ((desired as i64 * max_scroll as i64 + travel as i64 / 2)
                        / travel as i64) as usize;
                    self.invalidate_rows();
                }
            }
            HitTarget::None => {
                if self.mode != Mode::Add {
                    SetFocus(self.hwnd);
                }
            }
            _ => {
                SetCapture(self.hwnd);
                self.invalidate();
            }
        }
    }

    unsafe fn on_mouse_up(&mut self, lparam: LPARAM) {
        if self.dragging_scroll {
            self.dragging_scroll = false;
            ReleaseCapture();
            self.invalidate_rows();
            return;
        }
        let pressed = self.pressed;
        self.pressed = HitTarget::None;
        if GetCapture() == self.hwnd {
            ReleaseCapture();
        }

        let x = (lparam & 0xffff) as u16 as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
        let target = self.hit_test(x, y);
        self.hovered = target;

        if pressed != target {
            self.invalidate();
            return;
        }

        match target {
            HitTarget::SetDeadline => self.edit_due(),
            HitTarget::Images => self.edit_images(None),
            HitTarget::PreviewImages(id) => self.edit_images(Some(id)),
            HitTarget::ThemeToggle => self.toggle_theme(),
            HitTarget::Settings => self.show_settings(),
            HitTarget::Setting(setting) => self.apply_setting(setting),
            HitTarget::HidePanel => self.hide_window(),
            HitTarget::ExpandToList => self.show_list(false),
            HitTarget::Preview => self.show_list(true),
            HitTarget::InlineSubmit => {
                self.focus_inline_edit();
                if GetWindowTextLengthW(self.edit) > 0 {
                    self.submit_input();
                }
            }
            HitTarget::CancelEdit => self.cancel_edit(),
            HitTarget::ClearSearch => self.clear_search(),
            HitTarget::FilterTab(filter) => {
                SetFocus(self.hwnd);
                self.set_filter(filter);
            }
            HitTarget::RowEdit(id) => self.start_edit(id),
            HitTarget::RowStar(id) => {
                SetFocus(self.hwnd);
                self.star_id(id);
            }
            HitTarget::RowDelete(id) => {
                SetFocus(self.hwnd);
                self.delete_id(id);
            }
            HitTarget::EmptyAddBtn => self.new_todo(),
            HitTarget::UndoBtn => {
                SetFocus(self.hwnd);
                self.undo_delete();
            }
            HitTarget::AddSubmitBtn => self.submit_input(),
            HitTarget::AddCancelBtn => self.cancel_add(),
            HitTarget::RowBody(_) | HitTarget::ScrollbarTrack => {}
            _ => self.invalidate(),
        }
    }

    unsafe fn on_double_click(&mut self, lparam: LPARAM) {
        let x = (lparam & 0xffff) as u16 as i16 as i32;
        let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
        if let HitTarget::RowBody(id) = self.hit_test(x, y) {
            self.start_edit(id);
        }
    }

    unsafe fn layout_children(&self) {
        if self.edit.is_null() {
            return;
        }
        let l = self.layout();
        for (input, area, height) in [
            (self.edit, l.input(self.editing_id.is_some()), 22),
            (self.search, l.search_input(), 21),
            (self.quick, l.input(false), 22),
        ] {
            let show = if input == self.quick {
                self.mode == Mode::Add
            } else {
                self.mode == Mode::List && (GetFocus() == input || GetWindowTextLengthW(input) != 0)
            };
            let h = self.px(height);
            MoveWindow(
                input,
                area.left,
                (area.bottom + area.top - h) / 2 + self.px(1),
                (area.right - area.left).max(1),
                h,
                1,
            );
            ShowWindow(input, if show { SW_SHOW } else { SW_HIDE });
        }
    }
    unsafe fn invalidate_rows(&self) {
        InvalidateRect(self.hwnd, &self.layout().card(), 0);
    }

    unsafe fn invalidate(&self) {
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn show_error(&self, action: &str, error: &str) {
        message_box(
            self.hwnd,
            &format!("{action}：\n{error}"),
            APP_NAME,
            MB_OK | MB_ICONERROR,
        );
    }

    fn window_size_for_client(&self, client_width: i32, client_height: i32) -> (i32, i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: self.px(client_width),
            bottom: self.px(client_height),
        };
        unsafe {
            let style = if matches!(self.mode, Mode::Add | Mode::Settings) {
                WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX)
            } else {
                WS_OVERLAPPEDWINDOW
            };
            crate::theme::adjust_window_rect(&mut rect, style, self.dpi);
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    fn centered_rect(&self, client_width: i32, client_height: i32) -> RECT {
        let (width, height) = self.window_size_for_client(client_width, client_height);
        let work = work_area();
        let width = width.min(work.right - work.left);
        let height = height.min(work.bottom - work.top);
        let left = work.left + (work.right - work.left - width) / 2;
        let top = work.top + (work.bottom - work.top - height) / 2;
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    fn preview_rect(&self) -> RECT {
        let (width, height) = self.window_size_for_client(400, 410);
        let work = work_area();
        let margin = self.px(18);
        RECT {
            left: work.right - width - margin,
            top: work.bottom - height - margin,
            right: work.right - margin,
            bottom: work.bottom - margin,
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize as _);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as isize as *mut App;
    let result = if pointer.is_null() {
        DefWindowProcW(hwnd, message, wparam, lparam)
    } else {
        (*pointer).handle_message(hwnd, message, wparam, lparam)
    };
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    result
}

#[inline]
fn pt_in_rect(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

unsafe fn message_box(hwnd: HWND, message: &str, title: &str, flags: u32) {
    let message = wide(message);
    let title = wide(title);
    MessageBoxW(hwnd, message.as_ptr(), title.as_ptr(), flags);
}

unsafe fn window_text(hwnd: HWND) -> String {
    let length = GetWindowTextLengthW(hwnd).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
}

fn set_notify_tip(data: &mut NOTIFYICONDATAW, value: &str) {
    let encoded = wide(value);
    let mut buffer = [0u16; 128];
    let length = encoded.len().min(buffer.len()).saturating_sub(1);
    buffer[..length].copy_from_slice(&encoded[..length]);
    unsafe {
        std::ptr::write_unaligned(std::ptr::addr_of_mut!(data.szTip), buffer);
    }
}

unsafe fn is_visible(hwnd: HWND) -> bool {
    IsWindowVisible(hwnd) != 0
}

unsafe fn window_rect(hwnd: HWND) -> RECT {
    let mut rect: RECT = zeroed();
    GetWindowRect(hwnd, &mut rect);
    rect
}

unsafe fn client_rect(hwnd: HWND) -> RECT {
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    rect
}

fn work_area() -> RECT {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 1024,
        bottom: 768,
    };
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect as *mut _ as *mut c_void, 0);
    }
    rect
}
