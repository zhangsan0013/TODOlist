use super::*;
use windows_sys::Win32::UI::Input::{
    RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE,
};

pub(super) const PANEL_TIMER: usize = 2;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Side {
    Left,
    Right,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Pending {
    Show(Side),
    Hide,
}

#[derive(Default)]
pub(super) struct Panel {
    side: Option<Side>,
    monitor: Option<MONITORINFO>,
    pending: Option<Pending>,
    listening: bool,
    wait_for_leave: bool,
}

fn edge_at(edge: Edge, p: POINT, screen: RECT, work: RECT) -> Option<Side> {
    if p.y < work.top || p.y >= work.bottom {
        return None;
    }
    if matches!(edge, Edge::Left | Edge::Both) && p.x == screen.left {
        Some(Side::Left)
    } else if matches!(edge, Edge::Right | Edge::Both) && p.x == screen.right - 1 {
        Some(Side::Right)
    } else {
        None
    }
}

fn panel_rect(side: Side, work: RECT, width: i32) -> RECT {
    let width = width.min(work.right - work.left);
    let left = if side == Side::Left {
        work.left
    } else {
        work.right - width
    };
    RECT {
        left,
        right: left + width,
        ..work
    }
}

impl Panel {
    pub(super) fn open(&self) -> bool {
        self.side.is_some()
    }

    pub(super) fn reset_monitor(&mut self) {
        self.monitor = None;
    }

    unsafe fn monitor_at(&mut self, p: POINT) -> Option<MONITORINFO> {
        if let Some(info) = self.monitor {
            if pt_in_rect(info.rcMonitor, p.x, p.y) {
                return Some(info);
            }
        }
        let handle = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(handle, &mut info) == 0 {
            return None;
        }
        self.monitor = Some(info);
        Some(info)
    }

    // 只订阅鼠标事件。鼠标静止时不轮询，也不在屏幕边缘放置拦截点击的窗口。
    unsafe fn listen(&mut self, hwnd: HWND, enable: bool) -> Result<(), String> {
        if self.listening == enable {
            return Ok(());
        }
        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if enable {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if enable { hwnd } else { null_mut() },
        };
        if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        self.listening = enable;
        Ok(())
    }

    pub(super) unsafe fn stop(&mut self, hwnd: HWND) {
        if self.pending.take().is_some() {
            KillTimer(hwnd, PANEL_TIMER);
        }
        if let Err(error) = self.listen(hwnd, false) {
            message_box(
                hwnd,
                &format!("无法停止边缘唤醒：{error}"),
                APP_NAME,
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

impl App {
    pub(super) unsafe fn watch_edge(&mut self) {
        if self.settings.edge == Edge::Off || (self.panel.open() && !self.settings.auto_hide) {
            return;
        }
        if let Err(error) = self.panel.listen(self.hwnd, true) {
            self.show_error("无法监听屏幕边缘", &error);
        }
    }

    unsafe fn pointer_action(&mut self) -> Option<Pending> {
        if self.modal {
            return None;
        }
        let mut p = POINT::default();
        if GetCursorPos(&mut p) == 0 {
            return None;
        }
        if self.panel.open() {
            if pt_in_rect(window_rect(self.hwnd), p.x, p.y) || GetCapture() == self.hwnd {
                return None;
            }
            let focus = GetFocus();
            if focus == self.edit || focus == self.search || IsWindowEnabled(self.hwnd) == 0 {
                return None;
            }
            return Some(Pending::Hide);
        }
        let info = self.panel.monitor_at(p)?;
        let side = edge_at(self.settings.edge, p, info.rcMonitor, info.rcWork);
        if side.is_none() {
            self.panel.wait_for_leave = false;
        }
        if self.panel.wait_for_leave || side.is_none() || IsWindowEnabled(self.hwnd) == 0 {
            return None;
        }
        if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .iter()
            .any(|&key| GetAsyncKeyState(key as i32) < 0)
        {
            return None;
        }
        side.map(Pending::Show)
    }

    pub(super) unsafe fn on_pointer_input(&mut self) {
        if !self.panel.listening {
            return;
        }
        let action = self.pointer_action();
        if action == self.panel.pending {
            return;
        }
        self.panel.pending = action;
        if let Some(action) = action {
            let delay = if action == Pending::Hide {
                450
            } else {
                self.settings.delay_ms
            };
            SetTimer(self.hwnd, PANEL_TIMER, delay, None);
        } else {
            KillTimer(self.hwnd, PANEL_TIMER);
        }
    }

    pub(super) unsafe fn on_panel_timer(&mut self) {
        KillTimer(self.hwnd, PANEL_TIMER);
        let Some(action) = self.panel.pending.take() else {
            return;
        };
        if self.pointer_action() != Some(action) {
            return;
        }
        match action {
            Pending::Show(side) => self.open_panel(side),
            Pending::Hide => {
                self.hide_window();
                self.panel.wait_for_leave = false;
            }
        }
    }

    unsafe fn open_panel(&mut self, side: Side) {
        let work = self.panel.monitor.unwrap().rcWork;
        if !self.change_mode(Mode::List) {
            return;
        }
        self.panel.side = Some(side);
        SetWindowLongW(self.hwnd, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN) as i32);
        SetWindowLongW(self.hwnd, GWL_EXSTYLE, WS_EX_TOOLWINDOW as i32);
        self.refresh_view();
        self.ensure_selection();
        // 先移动到鼠标所在显示器，跨屏后使用目标显示器的 DPI 确定宽度。
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            work.left,
            work.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let r = panel_rect(side, work, self.px(448));
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        );
        self.ensure_selected_visible();
        self.layout_children();
        slide(self.hwnd, side, false);
        self.schedule_date_refresh();
        self.invalidate();
        self.watch_edge();
        self.on_pointer_input();
    }

    pub(super) unsafe fn hide_panel_or_window(&mut self) {
        self.panel.stop(self.hwnd);
        if let Some(side) = self.panel.side {
            slide(self.hwnd, side, true);
            self.panel.side = None;
            self.panel.wait_for_leave = true;
            SetWindowLongW(
                self.hwnd,
                GWL_STYLE,
                (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN) as i32,
            );
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, 0);
        } else {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        SetWindowPos(
            self.hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

unsafe fn slide(hwnd: HWND, side: Side, hide: bool) {
    let mut animate = 0i32;
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        &mut animate as *mut _ as *mut c_void,
        0,
    );
    let direction = if (side == Side::Left) != hide {
        AW_HOR_POSITIVE
    } else {
        AW_HOR_NEGATIVE
    };
    let flags = AW_SLIDE | direction | if hide { AW_HIDE } else { 0 };
    if animate == 0 || AnimateWindow(hwnd, 160, flags) == 0 {
        ShowWindow(hwnd, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::layout::rect;

    #[test]
    fn detect_configured_monitor_edges_excluding_taskbar() {
        let screen = rect(-1920, -80, 0, 1000);
        let work = rect(-1920, -80, 0, 960);
        let left = POINT { x: -1920, y: 12 };
        let right = POINT { x: -1, y: 12 };
        assert_eq!(edge_at(Edge::Both, left, screen, work), Some(Side::Left));
        assert_eq!(edge_at(Edge::Right, right, screen, work), Some(Side::Right));
        assert_eq!(edge_at(Edge::Left, right, screen, work), None);
        assert_eq!(edge_at(Edge::Off, left, screen, work), None);
        assert_eq!(
            edge_at(Edge::Both, POINT { x: -2, ..right }, screen, work),
            None
        );
        assert_eq!(
            edge_at(Edge::Both, POINT { y: 968, ..right }, screen, work),
            None
        );
        assert_eq!(panel_rect(Side::Right, work, 448).left, -448);
        assert_eq!(panel_rect(Side::Left, work, 448).right, -1472);
        assert_eq!(panel_rect(Side::Left, work, 448).bottom, 960);
    }
}
