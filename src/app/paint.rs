use super::landscape::landscape;
use super::layout::{rect, Layout};
use super::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const WHITE: Color = Color::new(255, 255, 255);

fn center(r: RECT) -> (f32, f32) {
    (
        (r.left + r.right) as f32 * 0.5,
        (r.top + r.bottom) as f32 * 0.5,
    )
}

fn inset(r: RECT, x: i32, y: i32) -> RECT {
    rect(r.left + x, r.top + y, r.right - x, r.bottom - y)
}

fn local_date() -> String {
    let mut now = unsafe { zeroed() };
    unsafe {
        GetLocalTime(&mut now);
    }
    let day = ["日", "一", "二", "三", "四", "五", "六"][now.wDayOfWeek as usize];
    format!("{}月{}日  星期{day}", now.wMonth, now.wDay)
}

impl App {
    pub(super) unsafe fn paint(&self) {
        let mut paint = zeroed();
        let dc = BeginPaint(self.hwnd, &mut paint);
        if dc.is_null() {
            return;
        }
        self.render(dc, paint.rcPaint);
        EndPaint(self.hwnd, &paint);
    }

    pub(super) unsafe fn render(&self, dc: HDC, bounds: RECT) {
        if self.edit.is_null() {
            return;
        }
        if let Some(mut canvas) = Canvas::new(dc, bounds) {
            self.draw(&mut canvas, &self.layout(), bounds);
            canvas.present_to(dc);
        }
    }

    unsafe fn draw(&self, c: &mut Canvas, l: &Layout, bounds: RECT) {
        let t = self.theme();
        c.fill_rect_alpha(bounds, t.surface, 1.0);
        if self.mode == Mode::Settings {
            self.paint_settings(c, l, t);
            return;
        }
        if self.mode == Mode::Add {
            self.paint_add(c, l, t);
            self.paint_details(c, l, t);
            return;
        }
        let intersects = |r: RECT| {
            r.left < bounds.right
                && r.right > bounds.left
                && r.top < bounds.bottom
                && r.bottom > bounds.top
        };
        if self.mode == Mode::List {
            if l.wide() && bounds.left < l.sidebar {
                c.fill_rect_alpha(rect(0, 0, l.sidebar, l.height), t.bg_top, 1.);
                c.fill_rect_alpha(rect(l.sidebar - 1, 0, l.sidebar, l.height), t.divider, 1.);
                if bounds.top < self.px(70) {
                    self.brand(
                        c,
                        rect(self.px(22), self.px(6), l.sidebar, self.px(68)),
                        t,
                        false,
                    );
                }
            }
            if bounds.top < self.px(144) && bounds.right > l.sidebar {
                self.paint_header(c, l, t);
            }
            if intersects(l.settings()) || (self.panel.open() && intersects(l.hide_panel())) {
                self.paint_settings_button(c, l, t);
            }
            if intersects(RECT {
                bottom: l.filter(3).bottom,
                right: l.filter(3).right,
                ..l.filter(0)
            }) {
                self.paint_filters(c, l, t);
            }
            if intersects(inset(l.search(), -self.px(4), -self.px(4))) {
                self.paint_search(c, l, t);
            }
            if intersects(l.details()) {
                self.paint_details(c, l, t);
            }
            if intersects(inset(l.composer(), -self.px(20), -self.px(22))) {
                self.paint_composer(c, l, t);
            }
        } else if bounds.top < self.px(52) {
            let header = rect(l.margin, 0, l.theme().left, self.px(52));
            self.brand(c, header, t, true);
            let count = self.view.counts[Filter::Pending as usize];
            c.draw_text(
                rect(l.margin + self.px(146), 0, header.right, header.bottom),
                &format!("{count} 项待完成"),
                self.small_font,
                t.text_secondary,
                DT_LEFT,
            );
            c.draw_hline(0, l.width, header.bottom - 1, t.divider, 1.0);
        }
        if intersects(l.card()) {
            self.paint_rows(c, l, t, bounds);
        }
        if bounds.bottom > l.card().bottom
            || (l.wide() && bounds.left < l.sidebar && bounds.bottom > l.height - self.px(110))
            || (self.mode == Mode::Preview && bounds.top < self.px(52))
        {
            self.paint_footer(c, l, t);
        }
    }

    unsafe fn brand(&self, c: &mut Canvas, area: RECT, t: Theme, small: bool) {
        let size = self.px(if small { 24 } else { 32 });
        let top = (area.top + area.bottom - size) / 2;
        let badge = rect(area.left, top, area.left + size, top + size);
        c.fill_round_rect_gradient_h(badge, size as f32 * 0.28, t.accent, t.accent_end);
        let (x, y) = center(badge);
        c.draw_check_aa(x, y, size as f32 * 0.62, size as f32 * 0.102, WHITE);
        let text = RECT {
            left: badge.right + self.px(10),
            ..area
        };
        c.draw_text(text, APP_NAME, self.subtitle_font, t.text, DT_LEFT);
    }

    unsafe fn paint_header(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let area = rect(l.sidebar, 0, l.width, self.px(144));
        landscape(c, area, t.is_dark);
        let left = l.sidebar + l.margin;
        let top = self.px(if l.wide() { 23 } else { 10 });
        let title = rect(left, top, left + self.px(200), top + self.px(40));
        c.draw_text(title, self.filter.title(), self.title_font, t.text, DT_LEFT);
        if l.wide() {
            let subtitle = rect(left, self.px(64), title.right, self.px(92));
            c.draw_text(
                subtitle,
                &local_date(),
                self.label_font,
                t.text_secondary,
                DT_LEFT,
            );
        }
    }

    unsafe fn paint_filters(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        for (i, filter) in Filter::ALL.into_iter().enumerate() {
            let r = l.filter(i);
            let active = self.filter == filter;
            if active || self.hovered == HitTarget::FilterTab(filter) {
                let bg = if active {
                    t.accent_soft
                } else {
                    t.surface_subtle
                };
                c.draw_round_rect(r, self.pxf(9.), Some((bg, 1.)), None);
            }
            let color = if active {
                t.accent_text
            } else {
                t.text_secondary
            };
            let count = self.view.counts[i];
            if l.wide() {
                let x = (r.left + self.px(23)) as f32;
                let y = center(r).1;
                self.filter_icon(c, filter, x, y, if active { color } else { t.text_muted });
                let text = rect(r.left + self.px(43), r.top, r.right - self.px(50), r.bottom);
                c.draw_text(text, filter.title(), self.body_font, color, DT_LEFT);
                let right = r.right - self.px(15);
                let number = rect(text.right, r.top, right, r.bottom);
                c.draw_text(
                    number,
                    &count.to_string(),
                    self.small_bold_font,
                    if active { color } else { t.text_muted },
                    DT_RIGHT,
                );
            } else {
                let label = match filter {
                    Filter::All => "全部",
                    Filter::Important => "重要",
                    _ => filter.title(),
                };
                let n = format!("{label}  {count}");
                let font = if active {
                    self.small_bold_font
                } else {
                    self.small_font
                };
                let text = if c.measure_text(&n, font).cx + self.px(6) > r.right - r.left {
                    label
                } else {
                    &n
                };
                c.draw_text(r, text, font, color, DT_CENTER);
            }
        }
    }

    fn filter_icon(&self, c: &mut Canvas, filter: Filter, x: f32, y: f32, color: Color) {
        let s = self.pxf(1.);
        match filter {
            Filter::All => {
                for dy in [-5., 0., 5.] {
                    c.draw_circle(x - 7. * s, y + dy * s, 1.35 * s, Some((color, 1.)), None);
                    c.draw_line_aa(
                        (x - 2. * s, y + dy * s),
                        (x + 7. * s, y + dy * s),
                        1.65 * s,
                        color,
                        1.,
                    );
                }
            }
            Filter::Pending => {
                c.draw_circle(x, y, 8. * s, None, Some((color, 1., 1.5 * s)));
                c.draw_line_aa((x, y - 4. * s), (x, y), 1.5 * s, color, 1.);
                c.draw_line_aa((x, y), (x + 3. * s, y + 2. * s), 1.5 * s, color, 1.);
            }
            Filter::Important => self.star(c, x, y, color, false),
            Filter::Done => {
                c.draw_circle(x, y, 8. * s, None, Some((color, 1., 1.5 * s)));
                c.draw_check_aa(x, y, 9.5 * s, 1.5 * s, color);
            }
        }
    }

    fn star(&self, c: &mut Canvas, x: f32, y: f32, color: Color, filled: bool) {
        let points: [(f32, f32); 10] = std::array::from_fn(|i| {
            let a = std::f32::consts::PI * i as f32 / 5.;
            let r = self.pxf(if i % 2 == 0 { 8.4 } else { 4.5 });
            (x + r * a.sin(), y - r * a.cos())
        });
        if filled {
            c.fill_polygon(&points, color);
        }
        for (i, &(x0, y0)) in points.iter().enumerate() {
            let (x1, y1) = points[(i + 1) % points.len()];
            c.draw_line_aa((x0, y0), (x1, y1), self.pxf(1.45), color, 1.);
        }
    }

    fn input_frame(&self, c: &mut Canvas, r: RECT, t: Theme, focused: bool, search: bool) {
        let radius = self.pxf(if search { 9. } else { 12. });
        if !search {
            c.draw_soft_shadow(
                r,
                radius,
                self.pxf(4.),
                self.pxf(12.),
                t.shadow,
                if t.is_dark { 0.38 } else { 0.16 },
            );
        }
        if focused {
            c.draw_round_rect(
                inset(r, -self.px(3), -self.px(3)),
                radius + self.pxf(3.),
                Some((t.accent, 0.13)),
                None,
            );
        }
        let border = if focused {
            (t.accent, 1., self.pxf(1.5))
        } else {
            (t.border, 1., self.pxf(1.))
        };
        c.draw_round_rect(r, radius, Some((t.surface, 1.)), Some(border));
    }

    unsafe fn paint_search(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let bar = l.search();
        let focused = GetFocus() == self.search;
        self.input_frame(c, bar, t, focused, true);
        let x = (bar.left + self.px(16)) as f32;
        let y = center(bar).1;
        let s = self.pxf(1.);
        let color = if focused { t.accent_text } else { t.text_muted };
        c.draw_circle(x - s, y - s, 5.8 * s, None, Some((color, 1., 1.5 * s)));
        c.draw_line_aa(
            (x + 3. * s, y + 3. * s),
            (x + 6.6 * s, y + 6.6 * s),
            1.6 * s,
            color,
            1.,
        );
        if self.searching() {
            let (x, y) = center(l.clear_search());
            let color = if self.hovered == HitTarget::ClearSearch {
                t.accent_text
            } else {
                t.text_muted
            };
            c.draw_cross_aa(x, y, 4. * s, 1.6 * s, color, 1.);
        } else if !focused {
            c.draw_text(
                l.search_input(),
                "搜索待办",
                self.label_font,
                t.text_muted,
                DT_LEFT,
            );
            c.draw_text(
                inset(bar, self.px(12), 0),
                "Ctrl+F",
                self.small_font,
                t.text_muted,
                DT_RIGHT,
            );
        }
    }

    unsafe fn primary_button(
        &self,
        c: &mut Canvas,
        r: RECT,
        target: HitTarget,
        label: &str,
        plus: bool,
    ) {
        let t = self.theme();
        let start = if self.hovered == target || self.pressed == target {
            t.accent_hover
        } else {
            t.accent
        };
        c.fill_round_rect_gradient_h(r, self.pxf(8.), start, t.accent_end);
        let text = if plus {
            let (x, y) = center(r);
            c.draw_plus_aa(x - self.pxf(17.), y, self.pxf(5.), self.pxf(1.7), WHITE);
            RECT {
                left: r.left + self.px(18),
                ..r
            }
        } else {
            r
        };
        c.draw_text(text, label, self.label_font, WHITE, DT_CENTER);
    }

    unsafe fn paint_composer(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let editing = self.editing_id.is_some();
        let focused = GetFocus() == self.edit;
        self.input_frame(c, l.composer(), t, focused, false);
        if !focused && GetWindowTextLengthW(self.edit) == 0 {
            let cue = if editing {
                "输入待办内容"
            } else if self.filter == Filter::Important {
                "添加重要事项"
            } else {
                "添加一条待办，按 Enter 保存"
            };
            c.draw_text(
                l.input(editing),
                cue,
                self.input_font,
                t.text_muted,
                DT_LEFT,
            );
        }
        if editing {
            self.hover_button(c, l.cancel_edit(), HitTarget::CancelEdit, t);
            c.draw_text(
                l.cancel_edit(),
                "取消",
                self.label_font,
                t.text_secondary,
                DT_CENTER,
            );
        }
        self.primary_button(
            c,
            l.submit(),
            HitTarget::InlineSubmit,
            if editing { "保存" } else { "添加" },
            !editing,
        );
    }

    unsafe fn paint_add(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let full = rect(0, 0, l.width, l.height);
        c.fill_rect_alpha(full, t.bg_top, 1.0);
        let title = rect(l.margin, self.px(4), l.width - l.margin, self.px(54));
        c.draw_text(title, "快速添加待办", self.subtitle_font, t.text, DT_LEFT);
        c.draw_text(title, "Ctrl+Alt+N", self.small_font, t.text_muted, DT_RIGHT);
        self.input_frame(c, l.composer(), t, true, false);
        let (cancel, submit) = l.add_actions();
        c.draw_text(
            RECT {
                left: l.margin,
                right: cancel.left - self.px(10),
                ..cancel
            },
            "Enter 保存    Esc 取消",
            self.small_font,
            t.text_muted,
            DT_LEFT,
        );
        let bg = if self.hovered == HitTarget::AddCancelBtn {
            t.surface_subtle_hover
        } else {
            t.surface_subtle
        };
        c.draw_round_rect(cancel, self.pxf(8.), Some((bg, 1.)), None);
        c.draw_text(cancel, "取消", self.label_font, t.text_secondary, DT_CENTER);
        self.primary_button(c, submit, HitTarget::AddSubmitBtn, "添加待办", false);
    }

    fn small_icon(&self, c: &mut Canvas, x: f32, y: f32, image: bool, color: Color) {
        let s = self.pxf(1.);
        let line = |c: &mut Canvas, a: f32, b: f32, d: f32, e: f32| {
            c.draw_line_aa(
                (x + a * s, y + b * s),
                (x + d * s, y + e * s),
                1.4 * s,
                color,
                1.,
            )
        };
        let r = rect(
            (x - 7. * s) as i32,
            (y - 6. * s) as i32,
            (x + 7. * s) as i32,
            (y + 6. * s) as i32,
        );
        c.draw_round_rect(r, s * 2., None, Some((color, 1., 1.4 * s)));
        if image {
            c.draw_circle(x - 3. * s, y - 2. * s, 1.2 * s, Some((color, 1.)), None);
            line(c, -5.8, 3., -2., 0.);
            line(c, -2., 0., 0., 1.6);
            line(c, 0., 1.6, 3., -1.7);
            line(c, 3., -1.7, 6., 1.);
        } else {
            for a in [-3., 3.] {
                line(c, a, -7., a, -4.);
            }
            line(c, -6., -1.8, 6., -1.8);
            line(c, -3., 1.8, -1., 1.8);
        }
    }

    unsafe fn paint_details(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let details = if self.mode == Mode::Add {
            &self.quick_details
        } else {
            &self.details
        };
        for image in [false, true] {
            let (r, target) = if image {
                (l.image_button(), HitTarget::Images)
            } else {
                (l.due_button(), HitTarget::SetDeadline)
            };
            let count = details.images.len();
            let active = if image {
                count > 0
            } else {
                details.due.is_some()
            };
            let label = if image {
                if count > 0 {
                    format!("图片  {count}")
                } else {
                    "添加图片".into()
                }
            } else {
                details
                    .due
                    .map_or_else(|| "截止时间".into(), |due| format!("{}  截止", due.local()))
            };
            let color = if active || self.hovered == target {
                t.accent_text
            } else {
                t.text_secondary
            };
            let w =
                (c.measure_text(&label, self.small_font).cx + self.px(42)).min(r.right - r.left);
            let x = if image { r.right - w } else { r.left };
            let button = rect(x, r.top, x + w, r.bottom);
            if active || self.hovered == target {
                c.draw_round_rect(
                    button,
                    self.pxf(8.),
                    Some((
                        if active {
                            t.accent_soft
                        } else {
                            t.surface_subtle
                        },
                        1.,
                    )),
                    None,
                );
            }
            self.small_icon(c, (x + self.px(16)) as f32, center(r).1, image, color);
            c.draw_text(
                RECT {
                    left: x + self.px(31),
                    ..button
                },
                &label,
                self.small_font,
                color,
                DT_LEFT,
            );
        }
    }

    unsafe fn paint_metadata(
        &self,
        c: &mut Canvas,
        l: &Layout,
        t: Theme,
        row: RECT,
        todo: &crate::store::Todo,
        clock: &crate::time::Clock,
    ) {
        let mut text = l.detail_line(row, !todo.images.is_empty());
        if !todo.images.is_empty() {
            let badge = l.image_badge(row);
            let hovered = self.hovered == HitTarget::PreviewImages(todo.id);
            if hovered {
                c.draw_round_rect(badge, self.pxf(6.), Some((t.accent_soft, 1.)), None);
            }
            let color = if hovered {
                t.accent_text
            } else {
                t.text_secondary
            };
            self.small_icon(
                c,
                (badge.left + self.px(13)) as f32,
                center(badge).1,
                true,
                color,
            );
            c.draw_text(
                RECT {
                    left: badge.left + self.px(26),
                    ..badge
                },
                &format!("{} 张", todo.images.len()),
                self.small_font,
                color,
                DT_LEFT,
            );
        }
        if let Some(due) = todo.due {
            let late = !todo.done && due.overdue(clock);
            let label = format!("{} {}", if late { "逾期" } else { "截止" }, due.local());
            c.draw_text(
                text,
                &label,
                self.small_font,
                if late {
                    t.danger
                } else if todo.done {
                    t.text_muted
                } else {
                    t.accent_text
                },
                DT_LEFT,
            );
            text.left += c.measure_text(&label, self.small_font).cx + self.px(16);
        }
        if let Some(created) = todo.created_at.and_then(crate::time::creation_text) {
            let label = format!("创建 {created}");
            if c.measure_text(&label, self.small_font).cx <= text.right - text.left {
                c.draw_text(text, &label, self.small_font, t.text_muted, DT_LEFT);
            }
        }
    }

    unsafe fn paint_rows(&self, c: &mut Canvas, l: &Layout, t: Theme, bounds: RECT) {
        let indices = &self.view.indices;
        if indices.is_empty() {
            self.paint_empty(c, l, t);
            return;
        }
        let visible = l.visible_rows();
        let scrollbar = self.scrollbar_rects(l.card(), indices.len(), visible);
        let clock = crate::time::Clock::now();
        for (offset, &index) in indices
            .iter()
            .skip(self.scroll_row)
            .take(visible)
            .enumerate()
        {
            let row = l.row(offset, scrollbar.is_some());
            if row.bottom <= bounds.top || row.top >= bounds.bottom {
                continue;
            }
            let todo = &self.store().todos()[index];
            let id = todo.id;
            let hovered = self.hovered.row_id() == Some(id);
            let selected = self.selected_id == Some(id);
            if selected || hovered {
                let bg = if selected {
                    t.surface_selected
                } else {
                    t.surface_hover
                };
                c.draw_round_rect(
                    inset(row, 0, self.px(1)),
                    self.pxf(9.),
                    Some((bg, 1.)),
                    None,
                );
            } else if offset > 0 {
                let previous = self.store().todos()[indices[self.scroll_row + offset - 1]].id;
                if !self.show_actions(previous) {
                    c.draw_hline(
                        l.checkbox_right(row),
                        row.right - self.px(10),
                        row.top,
                        t.divider,
                        1.,
                    );
                }
            }
            let x = (row.left + l.checkbox_right(row)) as f32 * 0.5;
            let plain = todo.plain();
            let y = if plain {
                center(row).1
            } else {
                (row.top + self.px(17)) as f32
            };
            let radius = self.pxf(if self.mode == Mode::Preview { 8. } else { 9. });
            if todo.done {
                c.draw_circle(x, y, radius, Some((t.done, 1.)), None);
                c.draw_check_aa(x, y, radius * 1.16, self.pxf(1.9), WHITE);
            } else {
                let ring = if self.hovered == HitTarget::RowCheckbox(id) || selected {
                    t.accent
                } else {
                    t.border_strong
                };
                c.draw_circle(x, y, radius, None, Some((ring, 1., self.pxf(1.6))));
            }
            let (edit, delete, star) = l.row_actions(row, plain);
            let (sx, sy) = center(star);
            let marked = todo.important || self.hovered == HitTarget::RowStar(id);
            self.star(
                c,
                sx,
                sy,
                if marked { t.star } else { t.border_strong },
                todo.important,
            );
            let right = if self.show_actions(id) {
                self.paint_actions(c, id, edit, delete, t);
                edit.left
            } else {
                star.left
            };
            let text = rect(
                l.checkbox_right(row),
                row.top,
                right - self.px(6),
                if plain {
                    row.bottom
                } else {
                    row.top + self.px(32)
                },
            );
            if !plain {
                self.paint_metadata(c, l, t, row, todo, &clock);
            }
            let font = if todo.done {
                self.done_font
            } else {
                self.body_font
            };
            c.draw_text(
                text,
                &todo.text,
                font,
                if todo.done { t.text_muted } else { t.text },
                DT_LEFT,
            );
        }
        if let Some((_, thumb)) = scrollbar {
            let active = self.dragging_scroll
                || matches!(
                    self.hovered,
                    HitTarget::ScrollbarThumb | HitTarget::ScrollbarTrack
                );
            c.draw_round_rect(
                thumb,
                self.pxf(3.),
                Some((t.text_muted, if active { 0.85 } else { 0.42 })),
                None,
            );
        }
    }

    fn paint_actions(&self, c: &mut Canvas, id: u64, edit: RECT, delete: RECT, t: Theme) {
        let s = self.pxf(1.);
        let color = if self.hovered == HitTarget::RowEdit(id) {
            c.draw_round_rect(
                inset(edit, self.px(1), self.px(1)),
                7. * s,
                Some((t.accent_soft, 1.)),
                None,
            );
            t.accent_text
        } else {
            t.text_muted
        };
        let (x, y) = center(edit);
        let pen = [
            (-6., 6.),
            (-5., 2.),
            (3.5, -6.5),
            (6.5, -3.5),
            (-2., 5.),
            (-6., 6.),
        ];
        for line in pen.windows(2) {
            let [(a, b), (d, e)] = [line[0], line[1]];
            c.draw_line_aa(
                (x + a * s, y + b * s),
                (x + d * s, y + e * s),
                1.45 * s,
                color,
                1.,
            );
        }
        c.draw_line_aa((x + s, y - 4. * s), (x + 4. * s, y - s), 1.4 * s, color, 1.);
        let color = if self.hovered == HitTarget::RowDelete(id) {
            c.draw_round_rect(
                inset(delete, self.px(1), self.px(1)),
                7. * s,
                Some((t.danger_soft, 1.)),
                None,
            );
            t.danger
        } else {
            t.text_muted
        };
        let (x, y) = center(delete);
        let bin = rect(
            x as i32 - self.px(5),
            y as i32 - self.px(4),
            x as i32 + self.px(5),
            y as i32 + self.px(7),
        );
        c.draw_round_rect(bin, 2. * s, None, Some((color, 1., 1.45 * s)));
        for dx in [-1.5, 1.5] {
            c.draw_line_aa(
                (x + dx * s, y - s),
                (x + dx * s, y + 4. * s),
                1.2 * s,
                color,
                1.,
            );
        }
        c.draw_line_aa(
            (x - 6.5 * s, y - 4. * s),
            (x + 6.5 * s, y - 4. * s),
            1.5 * s,
            color,
            1.,
        );
        c.draw_line_aa(
            (x - 2. * s, y - 6.5 * s),
            (x + 2. * s, y - 6.5 * s),
            1.5 * s,
            color,
            1.,
        );
    }

    unsafe fn paint_empty(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let card = l.card();
        let (cx, cy) = center(card);
        let show_button = self.show_empty_button();
        let (title, hint) = if self.searching() {
            ("没有匹配的待办", "换个关键词，或切换到其他分类")
        } else if self.mode == Mode::Preview {
            ("还没有待办", "")
        } else {
            match self.filter {
                Filter::Done => ("还没有完成的待办", "勾选待办左侧的圆圈，就能在这里看到它"),
                Filter::Pending if !self.store().todos().is_empty() => ("待办已全部完成", ""),
                Filter::Important => ("还没有重要事项", "点击待办右侧的星标，或直接在这里添加"),
                _ => ("还没有待办", ""),
            }
        };
        let compact = card.bottom - card.top < self.px(225);
        let offset = if show_button && !hint.is_empty() {
            -9
        } else if show_button {
            7
        } else {
            18
        };
        let top = (cy + self.pxf(offset as f32)).round() as i32;
        let title_area = rect(card.left, top - self.px(14), card.right, top + self.px(13));
        let icon_size = if compact { 0.60 } else { 1.0 };
        let icon_y = title_area.top as f32 - self.pxf(if compact { 28. } else { 54. });
        if card.bottom - card.top >= self.px(156) {
            self.empty_icon(c, cx, icon_y, self.pxf(icon_size), t);
        }
        c.draw_text(
            title_area,
            title,
            self.body_font,
            t.text_secondary,
            DT_CENTER,
        );
        if !hint.is_empty() {
            let tip = rect(
                card.left,
                title_area.bottom,
                card.right,
                title_area.bottom + self.px(22),
            );
            c.draw_text(tip, hint, self.small_font, t.text_muted, DT_CENTER);
        }
        if show_button {
            let button = l.empty_button();
            let bg = if self.hovered == HitTarget::EmptyAddBtn {
                t.surface_subtle_hover
            } else {
                t.accent_soft
            };
            c.draw_round_rect(button, self.pxf(8.), Some((bg, 1.)), None);
            let label = if self.mode == Mode::List && self.filter == Filter::Important {
                "+  添加重要事项"
            } else {
                "+  新建待办"
            };
            c.draw_text(
                button,
                label,
                self.small_bold_font,
                t.accent_text,
                DT_CENTER,
            );
        }
    }

    fn empty_icon(&self, c: &mut Canvas, x: f32, y: f32, s: f32, t: Theme) {
        let bounds = |a: f32, b: f32, d: f32, e: f32| {
            rect(
                (x + a * s).round() as i32,
                (y + b * s).round() as i32,
                (x + d * s).round() as i32,
                (y + e * s).round() as i32,
            )
        };
        c.draw_circle(x, y, 40. * s, Some((t.surface_selected, 1.)), None);
        for (a, b, r) in [
            (-53., 8., 3.),
            (47., -14., 2.6),
            (34., -34., 2.),
            (-38., 31., 2.),
        ] {
            c.draw_circle(x + a * s, y + b * s, r * s, Some((t.accent, 0.32)), None);
        }
        c.draw_plus_aa(x - 43. * s, y - 23. * s, 3.5 * s, 1.8 * s, t.accent);
        c.draw_plus_aa(x + 47. * s, y + 19. * s, 3. * s, 1.6 * s, t.star);
        let paper = bounds(-23., -28., 20., 28.);
        c.draw_soft_shadow(paper, 6. * s, 3. * s, 9. * s, t.accent, 0.21);
        c.draw_round_rect(
            paper,
            6. * s,
            Some((t.surface, 1.)),
            Some((t.accent, 0.42, 1.5 * s)),
        );
        c.fill_round_rect_gradient_h(
            bounds(-12., -32., 9., -23.),
            3.5 * s,
            t.accent,
            t.accent_end,
        );
        for (i, b) in [-12., 0., 12.].into_iter().enumerate() {
            if i < 2 {
                c.draw_check_aa(x - 12. * s, y + b * s, 8. * s, 1.9 * s, t.accent);
            } else {
                c.draw_circle(
                    x - 12. * s,
                    y + b * s,
                    3.4 * s,
                    None,
                    Some((t.border_strong, 1., 1.3 * s)),
                );
            }
            c.draw_line_aa(
                (x - 3. * s, y + b * s),
                (x + 10. * s, y + b * s),
                2.5 * s,
                t.border_strong,
                0.72,
            );
        }
        c.draw_circle(
            x + 18. * s,
            y + 20. * s,
            15. * s,
            Some((t.surface, 1.)),
            None,
        );
        c.draw_circle(
            x + 18. * s,
            y + 20. * s,
            13. * s,
            Some((t.accent, 1.)),
            None,
        );
        c.draw_check_aa(x + 18. * s, y + 20. * s, 15. * s, 2.5 * s, WHITE);
    }

    fn hover_button(&self, c: &mut Canvas, r: RECT, target: HitTarget, t: Theme) {
        if self.hovered == target || self.pressed == target {
            c.draw_round_rect(r, self.pxf(8.), Some((t.surface_subtle, 1.)), None);
        }
    }

    unsafe fn paint_footer(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let preview = self.mode == Mode::Preview;
        let theme = l.theme();
        let switch = l.preview();
        let theme_text = if t.is_dark {
            "浅色模式"
        } else {
            "深色模式"
        };
        self.hover_button(c, theme, HitTarget::ThemeToggle, t);
        let (x, y) = center(theme);
        let x = if preview {
            x
        } else {
            (theme.left + self.px(16)) as f32
        };
        if t.is_dark {
            c.draw_sun_aa(x, y, self.pxf(8.), t.text_secondary);
        } else {
            c.draw_moon_aa(x, y, self.pxf(9.), t.text_secondary);
        }
        if preview {
            self.hover_button(c, switch, HitTarget::ExpandToList, t);
            let (x, y) = center(switch);
            c.draw_expand_aa(x, y, self.pxf(5.5), self.pxf(1.8), t.text_secondary);
        } else {
            c.draw_text(
                RECT {
                    left: theme.left + self.px(31),
                    ..theme
                },
                theme_text,
                self.small_font,
                t.text_secondary,
                DT_LEFT,
            );
            self.hover_button(
                c,
                switch,
                if self.panel.open() {
                    HitTarget::ExpandToList
                } else {
                    HitTarget::Preview
                },
                t,
            );
            let top = (switch.top + switch.bottom) / 2 - self.px(6);
            let left = switch.left + self.px(12);
            let box_rect = rect(left, top, left + self.px(16), top + self.px(12));
            c.draw_round_rect(
                box_rect,
                self.pxf(2.),
                None,
                Some((t.text_secondary, 1., self.pxf(1.45))),
            );
            c.draw_round_rect(
                rect(
                    left + self.px(7),
                    top + self.px(5),
                    box_rect.right - self.px(2),
                    box_rect.bottom - self.px(2),
                ),
                self.pxf(1.),
                Some((t.text_secondary, 1.)),
                None,
            );
            c.draw_text(
                RECT {
                    left: switch.left + self.px(35),
                    ..switch
                },
                if self.panel.open() {
                    "展开"
                } else {
                    "预览"
                },
                self.small_font,
                t.text_secondary,
                DT_LEFT,
            );
            c.draw_hline(
                l.margin.min(self.px(18)),
                if l.wide() {
                    l.sidebar - self.px(18)
                } else {
                    l.width - l.margin
                },
                l.height - self.px(54),
                t.border,
                0.85,
            );
            if l.wide() || !self.store().can_undo() {
                self.paint_progress(c, l, t);
            }
        }
        if self.store().can_undo() {
            let (bar, button) = l.undo();
            c.draw_round_rect(bar, self.pxf(9.), Some((t.toast_bg, 1.)), None);
            let text = rect(
                bar.left + self.px(12),
                bar.top,
                button.left - self.px(6),
                bar.bottom,
            );
            c.draw_text(text, "已删除一条待办", self.small_font, WHITE, DT_LEFT);
            let bg = if self.hovered == HitTarget::UndoBtn {
                t.accent_hover
            } else {
                t.accent
            };
            c.draw_round_rect(button, self.pxf(6.), Some((bg, 1.)), None);
            c.draw_text(
                button,
                if l.wide() || preview {
                    "撤销 Ctrl+Z"
                } else {
                    "撤销"
                },
                self.small_font,
                WHITE,
                DT_CENTER,
            );
        } else if l.wide() || preview {
            let hint = if preview {
                "N  新建      空格  完成      Esc  收起"
            } else if self.editing_id.is_some() {
                "Enter  保存修改        Esc  取消编辑"
            } else if GetFocus() == self.search {
                "Enter  选择结果        Esc  清空搜索"
            } else {
                "N  新建       空格  完成       F2  编辑       S  标星       Del  删除"
            };
            let text = rect(l.sidebar, l.card().bottom, l.width, l.height);
            c.draw_text(text, hint, self.small_font, t.text_muted, DT_CENTER);
        }
    }

    unsafe fn paint_progress(&self, c: &mut Canvas, l: &Layout, t: Theme) {
        let total = self.store().todos().len();
        let done = self.store().completed_count();
        let percent = if total == 0 { 0 } else { done * 100 / total };
        let left = self.px(22);
        let right = if l.wide() {
            l.sidebar - left
        } else {
            l.theme().left - self.px(12)
        };
        let top = l.height - self.px(if l.wide() { 110 } else { 47 });
        let label = rect(left, top, right, top + self.px(22));
        c.draw_text(
            label,
            "完成进度",
            self.small_font,
            t.text_secondary,
            DT_LEFT,
        );
        c.draw_text(
            label,
            &format!("{percent}%"),
            self.small_bold_font,
            t.accent_text,
            DT_RIGHT,
        );
        let y = label.bottom + self.px(5);
        let track = rect(left, y, right, y + self.px(6));
        c.draw_round_rect(track, self.pxf(3.), Some((t.border, 1.)), None);
        if done > 0 {
            let length = ((right - left) as i64 * done as i64 / total as i64) as i32;
            let fill = RECT {
                right: left + length.max(1),
                ..track
            };
            c.fill_round_rect_gradient_h(
                fill,
                self.pxf(3.),
                t.accent,
                if total == done { t.done } else { t.accent_end },
            );
        }
    }
}
