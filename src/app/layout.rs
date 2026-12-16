use super::{Mode, RECT};

pub(super) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) struct Layout {
    pub width: i32,
    pub height: i32,
    pub sidebar: i32,
    pub margin: i32,
    pub mode: Mode,
    dpi: i32,
}

impl Layout {
    pub fn new(width: i32, height: i32, dpi: i32, mode: Mode) -> Self {
        let mut layout = Self {
            width,
            height,
            dpi,
            mode,
            sidebar: 0,
            margin: 0,
        };
        if mode == Mode::List && width >= layout.px(704) {
            layout.sidebar = layout.px(206);
        }
        layout.margin = layout.px(match mode {
            Mode::Preview => 14,
            Mode::List if layout.wide() => 28,
            _ => 20,
        });
        layout
    }

    pub fn wide(&self) -> bool {
        self.sidebar != 0
    }

    pub(super) fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    pub fn composer(&self) -> RECT {
        let (top, bottom) = match self.mode {
            Mode::Add => (58, 106),
            _ if self.wide() => (114, 166),
            _ => (112, 160),
        };
        rect(
            self.sidebar + self.margin,
            self.px(top),
            self.width - self.margin,
            self.px(bottom),
        )
    }

    pub fn submit(&self) -> RECT {
        let bar = self.composer();
        let right = bar.right - self.px(7);
        rect(
            right - self.px(78),
            bar.top + self.px(7),
            right,
            bar.bottom - self.px(7),
        )
    }

    pub fn cancel_edit(&self) -> RECT {
        let submit = self.submit();
        rect(
            submit.left - self.px(62),
            submit.top,
            submit.left - self.px(6),
            submit.bottom,
        )
    }

    pub fn details(&self) -> RECT {
        let bar = self.composer();
        rect(
            bar.left,
            bar.bottom + self.px(7),
            bar.right,
            bar.bottom + self.px(35),
        )
    }

    pub fn due_button(&self) -> RECT {
        let area = self.details();
        RECT {
            right: area.left + self.px(190),
            ..area
        }
    }

    pub fn image_button(&self) -> RECT {
        let area = self.details();
        RECT {
            left: area.right - self.px(110),
            ..area
        }
    }

    pub fn image_badge(&self, row: RECT) -> RECT {
        rect(
            row.right - self.px(74),
            row.top + self.px(32),
            row.right - self.px(5),
            row.bottom - self.px(1),
        )
    }

    pub fn detail_line(&self, row: RECT, with_images: bool) -> RECT {
        rect(
            self.checkbox_right(row),
            row.top + self.px(29),
            if with_images {
                self.image_badge(row).left - self.px(3)
            } else {
                row.right - self.px(8)
            },
            row.bottom - self.px(3),
        )
    }

    pub fn search(&self) -> RECT {
        if self.wide() {
            rect(
                self.px(16),
                self.px(74),
                self.sidebar - self.px(16),
                self.px(110),
            )
        } else {
            rect(
                self.margin,
                self.px(60),
                self.margin + self.px(180),
                self.px(96),
            )
        }
    }

    pub fn clear_search(&self) -> RECT {
        let bar = self.search();
        rect(bar.right - self.px(30), bar.top, bar.right, bar.bottom)
    }

    pub fn input(&self, editing: bool) -> RECT {
        let mut bar = self.composer();
        bar.left += self.px(16);
        bar.right = if self.mode == Mode::Add {
            bar.right - self.px(16)
        } else if editing {
            self.cancel_edit().left - self.px(8)
        } else {
            self.submit().left - self.px(10)
        };
        bar
    }

    pub fn search_input(&self) -> RECT {
        let bar = self.search();
        rect(
            bar.left + self.px(32),
            bar.top,
            self.clear_search().left,
            bar.bottom,
        )
    }

    pub fn filter(&self, index: usize) -> RECT {
        let n = index as i32;
        if self.wide() {
            let top = self.px(130 + n * 46);
            rect(
                self.px(12),
                top,
                self.sidebar - self.px(12),
                top + self.px(41),
            )
        } else {
            let available = self.width - self.margin * 2;
            rect(
                self.margin + available * n / 4,
                self.px(202),
                self.margin + available * (n + 1) / 4,
                self.px(238),
            )
        }
    }

    pub fn theme(&self) -> RECT {
        if self.mode == Mode::Preview {
            let right = self.preview().left - self.px(6);
            rect(right - self.px(30), self.px(11), right, self.px(41))
        } else {
            let left = if self.wide() {
                self.px(12)
            } else {
                self.preview().left - self.px(102)
            };
            rect(
                left,
                self.height - self.px(44),
                left + self.px(96),
                self.height - self.px(10),
            )
        }
    }

    pub fn preview(&self) -> RECT {
        if self.mode == Mode::Preview {
            let right = self.width - self.margin;
            rect(right - self.px(30), self.px(11), right, self.px(41))
        } else {
            let right = if self.wide() {
                self.sidebar - self.px(12)
            } else {
                self.width - self.margin
            };
            rect(
                right - self.px(74),
                self.height - self.px(44),
                right,
                self.height - self.px(10),
            )
        }
    }

    pub fn card(&self) -> RECT {
        let (top, foot) = match self.mode {
            Mode::Preview => (52, 40),
            _ if self.wide() => (208, 46),
            _ => (246, 54),
        };
        rect(
            self.sidebar + self.margin - self.px(6),
            self.px(top),
            self.width - self.margin + self.px(6),
            self.height - self.px(foot),
        )
    }

    fn row_height(&self) -> i32 {
        self.px(if self.mode == Mode::Preview { 54 } else { 58 })
    }

    pub fn visible_rows(&self) -> usize {
        let card = self.card();
        ((card.bottom - card.top) / self.row_height()).max(1) as usize
    }

    pub fn row(&self, offset: usize, scroll: bool) -> RECT {
        let card = self.card();
        let top = card.top + offset as i32 * self.row_height();
        rect(
            card.left,
            top,
            card.right - if scroll { self.px(16) } else { 0 },
            top + self.row_height(),
        )
    }

    pub fn checkbox_right(&self, row: RECT) -> i32 {
        row.left + self.px(if self.mode == Mode::Preview { 38 } else { 44 })
    }

    pub fn row_actions(&self, row: RECT, plain: bool) -> (RECT, RECT, RECT) {
        let step = self.px(if self.mode == Mode::Preview { 26 } else { 32 });
        let top = row.top
            + (if plain {
                row.bottom - row.top
            } else {
                self.px(32)
            } - step)
                / 2;
        let button = |n| {
            let right = row.right - self.px(6) - step * n;
            rect(right - step, top, right, top + step)
        };
        (button(2), button(1), button(0))
    }

    pub fn empty_button(&self) -> RECT {
        let area = self.card();
        let x = (area.left + area.right) / 2;
        let y = (area.top + area.bottom) / 2 + self.px(32);
        rect(x - self.px(62), y, x + self.px(62), y + self.px(32))
    }

    pub fn undo(&self) -> (RECT, RECT) {
        let card = self.card();
        let narrow = !self.wide() && self.mode == Mode::List;
        let right = if narrow {
            self.theme().left - self.px(4)
        } else {
            card.right
        };
        let center = (self.sidebar + right + self.margin) / 2;
        let w = (right - self.sidebar - self.margin).min(self.px(if narrow { 206 } else { 248 }));
        let y = (card.bottom + self.height) / 2;
        let bar = rect(
            center - w / 2,
            y - self.px(16),
            center + w / 2,
            y + self.px(16),
        );
        let button = rect(
            bar.right - self.px(if narrow { 54 } else { 92 }),
            bar.top + self.px(3),
            bar.right - self.px(3),
            bar.bottom - self.px(3),
        );
        (bar, button)
    }

    pub fn add_actions(&self) -> (RECT, RECT) {
        let right = self.width - self.margin;
        let button = |start, end| {
            rect(
                right - self.px(start),
                self.px(152),
                right - self.px(end),
                self.px(188),
            )
        };
        (button(190, 114), button(104, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_fit_at_minimum_size_and_at_sidebar_breakpoint() {
        for dpi in [96, 120, 144, 192] {
            let px = |n| (n * dpi + 48) / 96;
            for w in [420, 540, 703, 704, 856] {
                let l = Layout::new(px(w), px(430), dpi, Mode::List);
                assert_eq!(l.wide(), w >= 704);
                assert!(l.input(true).right - l.input(true).left >= px(190));
                assert!(l.search().bottom < l.filter(0).top);
                assert!(l.composer().bottom < l.details().top);
                assert!(l.due_button().right < l.image_button().left);
                assert!(l.details().bottom < l.card().top);
                let first = l.row(0, true);
                assert!(l.detail_line(first, true).right < l.image_badge(first).left);
                if l.wide() {
                    assert!(l.filter(3).bottom < l.height - px(110));
                    assert!(l.filter(3).right < l.card().left);
                } else {
                    assert!(l.filter(3).bottom < l.card().top);
                    assert!(l.filter(0).top >= l.details().bottom);
                    assert!(l.undo().0.right <= l.theme().left);
                }
                assert!(l.theme().right < l.preview().left);
                assert!(l.empty_button().bottom <= l.card().bottom);
                assert!(l.row(l.visible_rows() - 1, true).bottom <= l.card().bottom);
                let row = l.row(0, true);
                assert!(l.row_actions(row, false).0.left > l.checkbox_right(row) + px(150));
            }
            let preview = Layout::new(px(340), px(300), dpi, Mode::Preview);
            assert!(preview.empty_button().bottom < preview.card().bottom);
            let add = Layout::new(px(420), px(206), dpi, Mode::Add);
            assert!(add.details().bottom < add.add_actions().0.top);
            assert!(add.add_actions().1.bottom < add.height);
        }
    }
}
