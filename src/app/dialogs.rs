mod deadline;
mod gallery;

use super::*;
use crate::store::ImageFiles;
use windows_sys::Win32::Foundation::SYSTEMTIME;

#[repr(C, align(4))]
#[derive(Default)]
struct Template {
    dialog: DLGTEMPLATE,
    menu: u16,
    class: u16,
    title: u16,
}

struct Dialog {
    hwnd: HWND,
    dpi: i32,
    font: HFONT,
    brush: HBRUSH,
    theme: Theme,
}

impl Dialog {
    fn px(&self, n: i32) -> i32 {
        (self.dpi * n + 48) / 96
    }

    unsafe fn setup(&mut self, hwnd: HWND, title: &str, w: i32, h: i32) {
        self.hwnd = hwnd;
        self.dpi = window_dpi(hwnd);
        SetWindowTextW(hwnd, wide(title).as_ptr());
        apply_dwm_theme(hwnd, self.theme);
        let owner = GetParent(hwnd);
        let parent = window_rect(owner);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        let work = info.rcWork;
        let frame = window_rect(hwnd);
        let client = client_rect(hwnd);
        let width =
            (self.px(w) + frame.right - frame.left - client.right).min(work.right - work.left);
        let height =
            (self.px(h) + frame.bottom - frame.top - client.bottom).min(work.bottom - work.top);
        let x = ((parent.left + parent.right - width) / 2).clamp(work.left, work.right - width);
        let y = ((parent.top + parent.bottom - height) / 2).clamp(work.top, work.bottom - height);
        SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }

    unsafe fn control(
        &self,
        class: &str,
        label: &str,
        id: i32,
        style: u32,
        bounds: [i32; 4],
    ) -> Result<HWND, String> {
        let [x, y, w, h] = bounds.map(|v| self.px(v));
        let child = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(label).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            self.hwnd,
            id as HMENU,
            GetModuleHandleW(null()),
            null_mut(),
        );
        if child.is_null() {
            return Err(format!(
                "无法创建控件 {class}：{}",
                std::io::Error::last_os_error()
            ));
        }
        SendMessageW(child, WM_SETFONT, self.font as usize, 1);
        Ok(child)
    }

    unsafe fn button(&self, label: &str, id: i32, bounds: [i32; 4]) -> Result<(), String> {
        self.control(
            "BUTTON",
            label,
            id,
            WS_TABSTOP | BS_OWNERDRAW as u32,
            bounds,
        )?;
        if id == IDOK {
            SendMessageW(self.hwnd, DM_SETDEFID, IDOK as usize, 0);
        }
        Ok(())
    }

    unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) -> isize {
        let r = item.rcItem;
        let Some(mut canvas) = Canvas::new(item.hDC, r) else {
            return 0;
        };
        let t = self.theme;
        let primary = item.CtlID == IDOK as u32;
        let disabled = item.itemState & ODS_DISABLED != 0;
        let down = item.itemState & ODS_SELECTED != 0;
        let focus = item.itemState & ODS_FOCUS != 0;
        let (fill, ink) = if disabled {
            (t.surface_subtle, t.text_muted)
        } else if primary {
            (
                if down { t.accent_hover } else { t.accent },
                Color::new(255, 255, 255),
            )
        } else {
            (
                if down {
                    t.surface_subtle_hover
                } else {
                    t.surface_subtle
                },
                t.text_secondary,
            )
        };
        canvas.fill_rect_alpha(r, t.surface, 1.);
        canvas.draw_round_rect(
            r,
            self.px(7) as f32,
            Some((fill, if disabled { 0.55 } else { 1. })),
            focus.then_some((t.accent, 1., self.px(1) as f32)),
        );
        canvas.draw_text(r, &window_text(item.hwndItem), self.font, ink, DT_CENTER);
        canvas.present_to(item.hDC);
        1
    }

    unsafe fn color(&self, dc: HDC) -> isize {
        SetTextColor(dc, self.theme.text.colorref());
        SetBkColor(dc, self.theme.surface.colorref());
        self.brush as isize
    }
}

impl App {
    fn dialog_style(&self) -> Dialog {
        Dialog {
            hwnd: null_mut(),
            dpi: self.dpi,
            font: self.label_font,
            brush: self.surface_brush,
            theme: self.theme(),
        }
    }

    unsafe fn modal_dialog<T>(&mut self, proc: DLGPROC, data: &mut T) -> Result<bool, String> {
        let mut template = Template::default();
        template.dialog.style = WS_POPUP
            | WS_CAPTION
            | WS_CLIPCHILDREN
            | WS_SYSMENU
            | DS_MODALFRAME as u32
            | DS_CENTER as u32;
        let focus = GetFocus();
        self.modal = true;
        self.on_pointer_input();
        let code = DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            &template.dialog,
            self.hwnd,
            proc,
            data as *mut T as isize,
        );
        let error = std::io::Error::last_os_error();
        self.modal = false;
        if !focus.is_null() {
            SetFocus(focus);
        }
        self.on_pointer_input();
        self.invalidate();
        if code == -1 {
            return Err(format!("无法打开对话框：{error}"));
        }
        Ok(code == IDOK as isize)
    }

    fn current_details(&mut self) -> &mut Details {
        if self.mode == Mode::Add {
            &mut self.quick_details
        } else {
            &mut self.details
        }
    }

    pub(super) fn hold_images(&self, ids: &[String]) -> Result<Vec<ImageRef>, String> {
        let files = self.store().image_files();
        ids.iter().map(|id| files.hold(id)).collect()
    }

    pub(super) unsafe fn edit_due(&mut self) {
        let value = self.current_details().due;
        let created = if self.mode == Mode::List {
            self.editing_id
                .and_then(|id| self.store().todos().iter().find(|t| t.id == id))
                .and_then(|t| t.created_at)
                .and_then(crate::time::creation_text)
        } else {
            None
        };
        let mut dialog = deadline::Deadline::new(self.dialog_style(), value, created);
        match self.modal_dialog(Some(deadline::handle), &mut dialog) {
            Ok(true) => self.current_details().due = dialog.value,
            Err(error) => self.show_error("截止时间", &error),
            _ => {}
        }
    }

    pub(super) unsafe fn edit_images(&mut self, id: Option<u64>) {
        let items = if let Some(id) = id {
            let item = self
                .store()
                .todos()
                .iter()
                .find(|todo| todo.id == id)
                .unwrap();
            match self.hold_images(&item.images) {
                Ok(items) => items,
                Err(error) => {
                    self.show_error("无法打开图片", &error);
                    return;
                }
            }
        } else {
            self.current_details().images.clone()
        };
        let mut dialog = gallery::Gallery::new(
            self.dialog_style(),
            self.store().image_files(),
            items,
            id.is_none(),
        );
        match self.modal_dialog(Some(gallery::handle), &mut dialog) {
            Ok(true) if id.is_none() => self.current_details().images = dialog.items,
            Err(error) => self.show_error("待办图片", &error),
            _ => {}
        }
    }
}
