use super::layout::{rect, Layout};
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Dark,
    Startup,
    Hotkeys,
    Edge(Edge),
    Delay(u32),
    AutoHide,
    Cleanup,
    Back,
}

const ACTIONS: [Setting; 13] = [
    Setting::Dark,
    Setting::Startup,
    Setting::Hotkeys,
    Setting::Edge(Edge::Off),
    Setting::Edge(Edge::Left),
    Setting::Edge(Edge::Right),
    Setting::Edge(Edge::Both),
    Setting::Delay(150),
    Setting::Delay(350),
    Setting::Delay(650),
    Setting::AutoHide,
    Setting::Cleanup,
    Setting::Back,
];

impl Layout {
    pub(super) fn settings(&self) -> RECT {
        let right = if self.wide() {
            self.sidebar - self.px(12)
        } else {
            self.width - self.px(16)
        };
        let top = self.px(if self.wide() { 21 } else { 14 });
        rect(right - self.px(32), top, right, top + self.px(32))
    }

    pub(super) fn hide_panel(&self) -> RECT {
        let r = self.settings();
        let gap = self.px(40);
        rect(r.left - gap, r.top, r.right - gap, r.bottom)
    }

    fn row_settings(&self, index: i32) -> RECT {
        let available = self.height - self.px(142);
        let start = self.px(match index {
            0..=2 => 66,
            3..=5 => 80,
            _ => 94,
        });
        rect(
            self.margin,
            start + available * index / 7,
            self.width - self.margin,
            start + available * (index + 1) / 7,
        )
    }

    pub(super) fn setting_rect(&self, setting: Setting) -> RECT {
        let segment = |row, n, count| {
            let r = self.row_settings(row);
            let w = (r.right - r.left - self.px(175)).min(self.px(240));
            let x = r.right - self.px(13) - w;
            let y = (r.top + r.bottom) / 2;
            rect(
                x + w * n / count,
                y - self.px(15),
                x + w * (n + 1) / count,
                y + self.px(15),
            )
        };
        match setting {
            Setting::Dark => self.row_settings(0),
            Setting::Startup => self.row_settings(1),
            Setting::Hotkeys => self.row_settings(2),
            Setting::Edge(edge) => segment(3, edge as i32, 4),
            Setting::Delay(ms) => segment(
                4,
                match ms {
                    150 => 0,
                    350 => 1,
                    _ => 2,
                },
                3,
            ),
            Setting::AutoHide => self.row_settings(5),
            Setting::Cleanup => {
                let row = self.row_settings(6);
                let y = (row.top + row.bottom) / 2;
                rect(
                    row.right - self.px(108),
                    y - self.px(15),
                    row.right - self.px(12),
                    y + self.px(15),
                )
            }
            Setting::Back => rect(
                self.width - self.margin - self.px(96),
                self.px(16),
                self.width - self.margin,
                self.px(50),
            ),
        }
    }
}

impl App {
    pub(super) unsafe fn show_settings(&mut self) {
        let enabled = match settings::autostart_enabled() {
            Ok(value) => value,
            Err(error) => {
                self.show_error("无法读取启动设置", &error);
                return;
            }
        };
        if !self.change_mode(Mode::Settings) {
            return;
        }
        self.autostart = enabled;
        self.cleaned = None;
        self.refresh_cleanup();
        self.setting_focus = None;
        self.present(self.centered_rect(532, 568));
    }

    unsafe fn refresh_cleanup(&mut self) {
        match self.store().image_files().cache_size() {
            Ok(info) => self.cleanup = info,
            Err(e) => {
                self.cleanup = Cleanup {
                    failed: 1,
                    ..Default::default()
                };
                self.show_error("检查临时文件失败", &e);
            }
        }
    }

    fn enabled(&self, setting: Setting) -> bool {
        if setting == Setting::Cleanup {
            return self.cleanup.files > 0;
        }
        self.settings.edge != Edge::Off || !matches!(setting, Setting::AutoHide | Setting::Delay(_))
    }

    pub(super) fn settings_hit(&self, l: &Layout, x: i32, y: i32) -> HitTarget {
        ACTIONS
            .into_iter()
            .find(|&s| self.enabled(s) && pt_in_rect(l.setting_rect(s), x, y))
            .map_or(HitTarget::None, HitTarget::Setting)
    }

    pub(super) unsafe fn settings_key(&mut self, key: u16) {
        match key {
            VK_ESCAPE => self.show_list(false),
            VK_RETURN | VK_SPACE => {
                if let Some(index) = self.setting_focus {
                    self.apply_setting(ACTIONS[index]);
                }
            }
            VK_UP | VK_LEFT | VK_DOWN | VK_RIGHT | VK_TAB => {
                let back = key == VK_UP
                    || key == VK_LEFT
                    || (key == VK_TAB && GetKeyState(VK_SHIFT as i32) < 0);
                let n = ACTIONS.len();
                let mut index = self.setting_focus.unwrap_or(if back { 0 } else { n - 1 });
                loop {
                    index = (index + if back { n - 1 } else { 1 }) % n;
                    if self.enabled(ACTIONS[index]) {
                        break;
                    }
                }
                self.setting_focus = Some(index);
                self.invalidate();
            }
            _ => {}
        }
    }

    pub(super) unsafe fn apply_setting(&mut self, setting: Setting) {
        if !self.enabled(setting) {
            return;
        }
        let mut next = self.settings;
        match setting {
            Setting::Back => {
                self.show_list(false);
                return;
            }
            Setting::Startup => {
                match settings::set_autostart(!self.autostart) {
                    Ok(()) => {
                        self.autostart = !self.autostart;
                        self.invalidate();
                    }
                    Err(error) => self.show_error("自启动设置失败", &error),
                }
                return;
            }
            Setting::Cleanup => {
                match self.store().image_files().clear_cache() {
                    Ok(result) => self.cleaned = Some(result),
                    Err(e) => self.show_error("清理临时文件失败", &e),
                }
                self.refresh_cleanup();
                self.setting_focus = None;
                self.invalidate();
                return;
            }
            Setting::Dark => next.dark = !next.dark,
            Setting::Hotkeys => next.hotkeys = !next.hotkeys,
            Setting::Edge(edge) => next.edge = edge,
            Setting::Delay(delay) => next.delay_ms = delay,
            Setting::AutoHide => next.auto_hide = !next.auto_hide,
        }
        if next == self.settings {
            return;
        }
        if let Err(error) = next.save() {
            self.show_error("无法保存设置", &error);
            return;
        }
        let old = std::mem::replace(&mut self.settings, next);
        if old.dark != next.dark && !self.edit.is_null() {
            if let Err(error) = self.rebuild_surface_brush() {
                self.show_error("切换主题失败", &error);
            }
            apply_dwm_theme(self.hwnd, self.theme());
            for input in [self.edit, self.search, self.quick] {
                InvalidateRect(input, null(), 1);
            }
        }
        if old.hotkeys != next.hotkeys && !self.isolated {
            if next.hotkeys {
                self.register_hotkeys();
                self.warn_about_hotkeys();
            } else {
                self.unregister_hotkeys();
            }
        }
        self.invalidate();
    }

    pub(super) fn paint_settings_button(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let gear = l.settings();
        let hover = self.hovered == HitTarget::Settings;
        if hover || !l.wide() {
            c.draw_round_rect(
                gear,
                self.pxf(9.),
                Some((if hover { t.accent_soft } else { t.surface }, 0.94)),
                None,
            );
        }
        self.gear(
            c,
            gear,
            if hover {
                t.accent_text
            } else {
                t.text_secondary
            },
        );
        if self.panel.open() {
            let r = l.hide_panel();
            let bg = if self.hovered == HitTarget::HidePanel {
                t.accent_soft
            } else {
                t.surface
            };
            c.draw_round_rect(r, self.pxf(9.), Some((bg, 0.94)), None);
            c.draw_cross_aa(
                (r.left + r.right) as f32 * 0.5,
                (r.top + r.bottom) as f32 * 0.5,
                self.pxf(4.5),
                self.pxf(1.7),
                t.text_secondary,
                1.,
            );
        }
    }

    fn gear(&self, c: &mut Canvas, r: RECT, color: Color) {
        let s = self.pxf(1.);
        let x = (r.left + r.right) as f32 * 0.5;
        let y = (r.top + r.bottom) as f32 * 0.5;
        c.draw_circle(x, y, 7.4 * s, None, Some((color, 1., 2. * s)));
        c.draw_circle(x, y, 3.1 * s, None, Some((color, 1., 1.6 * s)));
        for i in 0..8 {
            let (dy, dx) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            c.draw_line_aa(
                (x + 6.8 * dx * s, y + 6.8 * dy * s),
                (x + 8.1 * dx * s, y + 8.1 * dy * s),
                2.7 * s,
                color,
                1.,
            );
        }
    }

    pub(super) unsafe fn paint_settings(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        c.fill_rect_alpha(rect(0, 0, l.width, l.height), t.bg_top, 1.);
        let title = rect(l.margin, self.px(16), l.margin + self.px(34), self.px(50));
        c.fill_round_rect_gradient_h(title, self.pxf(10.), t.accent, t.accent_end);
        self.gear(c, title, Color::new(255, 255, 255));
        c.draw_text(
            rect(title.right + self.px(12), title.top, l.width, title.bottom),
            "设置",
            self.subtitle_font,
            t.text,
            DT_LEFT,
        );
        let cleanup = if self.cleanup.failed > 0 {
            format!(
                "{} 项无法检查，可清理 {} B",
                self.cleanup.failed, self.cleanup.bytes
            )
        } else if let Some(done) = self.cleaned {
            format!(
                "已清理 {} 项，释放 {} B，失败 {} 项",
                done.files, done.bytes, done.failed
            )
        } else {
            format!(
                "未完成的导入  {} 项，预计释放 {} B",
                self.cleanup.files, self.cleanup.bytes
            )
        };
        let labels = [
            ("深色模式", "应用到清单、预览和快速添加窗口"),
            ("开机自启动", "登录 Windows 后静默启动到托盘"),
            ("全局快捷键", "按住 Ctrl+Alt，配合 T 打开、N 添加、P 预览"),
            ("屏幕边缘唤醒", "从托盘滑出清单"),
            ("悬停时间", "鼠标停留多久后滑出"),
            ("自动收起", "鼠标移出侧边栏后收回，输入时保持展开"),
            ("清理临时文件", cleanup.as_str()),
        ];
        for first in [0, 3, 6] {
            let group = RECT {
                bottom: l.row_settings((first + 2).min(6)).bottom,
                ..l.row_settings(first)
            };
            c.draw_round_rect(
                group,
                self.pxf(13.),
                Some((t.surface, 1.)),
                Some((t.border, 1., self.pxf(1.))),
            );
        }
        for (i, (name, hint)) in labels.into_iter().enumerate() {
            let r = l.row_settings(i as i32);
            let x = r.left + self.px(16);
            let y = (r.top + r.bottom) / 2;
            if i % 3 != 0 {
                c.draw_hline(x, r.right - self.px(16), r.top, t.divider, 1.);
            }
            let right = match i {
                3 => l.setting_rect(Setting::Edge(Edge::Off)).left - self.px(6),
                4 => l.setting_rect(Setting::Delay(150)).left - self.px(6),
                6 => r.right - self.px(115),
                _ => r.right - self.px(72),
            };
            let disabled = (4..=5).contains(&i) && self.settings.edge == Edge::Off;
            c.draw_text(
                rect(x, y - self.px(22), right, y + self.px(1)),
                name,
                self.body_font,
                if disabled { t.text_muted } else { t.text },
                DT_LEFT,
            );
            c.draw_text(
                rect(x, y + self.px(1), right, y + self.px(22)),
                hint,
                self.small_font,
                t.text_muted,
                DT_LEFT,
            );
        }
        for (index, action) in ACTIONS.into_iter().enumerate() {
            let r = l.setting_rect(action);
            let hovered = self.hovered == HitTarget::Setting(action);
            let focus = self.setting_focus == Some(index);
            let enabled = self.enabled(action);
            let ring = focus.then_some((t.accent, 1., self.pxf(1.6)));
            match action {
                Setting::Edge(_) | Setting::Delay(_) | Setting::Cleanup | Setting::Back => {
                    let (text, active) = match action {
                        Setting::Edge(side) => (
                            ["关闭", "左侧", "右侧", "双侧"][side as usize],
                            self.settings.edge == side,
                        ),
                        Setting::Delay(ms) => (
                            match ms {
                                150 => "150 ms",
                                350 => "350 ms",
                                _ => "650 ms",
                            },
                            self.settings.delay_ms == ms,
                        ),
                        Setting::Cleanup => ("立即清理", enabled),
                        _ => ("返回清单", true),
                    };
                    let gap = self.px(2);
                    let button = RECT {
                        left: r.left + gap,
                        right: r.right - gap,
                        ..r
                    };
                    let bg = if hovered {
                        t.surface_subtle_hover
                    } else if active {
                        t.accent_soft
                    } else {
                        t.surface_subtle
                    };
                    c.draw_round_rect(
                        button,
                        self.pxf(8.),
                        Some((bg, if enabled { 1. } else { 0.45 })),
                        ring,
                    );
                    let fg = if !enabled {
                        t.text_muted
                    } else if active {
                        t.accent_text
                    } else {
                        t.text_secondary
                    };
                    c.draw_text(button, text, self.small_bold_font, fg, DT_CENTER);
                }
                _ => {
                    let on = match action {
                        Setting::Dark => self.settings.dark,
                        Setting::Startup => self.autostart,
                        Setting::Hotkeys => self.settings.hotkeys,
                        _ => self.settings.auto_hide,
                    };
                    let right = r.right - self.px(17);
                    let cy = (r.top + r.bottom) / 2;
                    let left = right - self.px(40);
                    let track = rect(left, cy - self.px(11), right, cy + self.px(11));
                    let bg = if !enabled {
                        t.border
                    } else if on {
                        if hovered {
                            t.accent_hover
                        } else {
                            t.accent
                        }
                    } else if hovered {
                        t.text_muted
                    } else {
                        t.border_strong
                    };
                    c.draw_round_rect(track, self.pxf(11.), Some((bg, 1.)), None);
                    let cx = if on {
                        right - self.px(11)
                    } else {
                        left + self.px(11)
                    };
                    c.draw_circle(
                        cx as f32,
                        cy as f32,
                        self.pxf(8.),
                        Some((Color::new(255, 255, 255), 1.)),
                        None,
                    );
                    if focus {
                        let p = self.px(3);
                        c.draw_round_rect(
                            rect(left - p, track.top - p, right + p, track.bottom + p),
                            self.pxf(14.),
                            None,
                            ring,
                        );
                    }
                }
            }
        }
        let footer = rect(
            l.margin,
            l.row_settings(6).bottom,
            l.width - l.margin,
            l.height,
        );
        c.draw_text(
            footer,
            "更改自动保存",
            self.small_font,
            t.text_muted,
            DT_LEFT,
        );
        c.draw_text(
            footer,
            "Esc  返回清单",
            self.small_font,
            t.text_muted,
            DT_RIGHT,
        );
    }
}
