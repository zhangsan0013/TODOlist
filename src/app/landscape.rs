use super::layout::rect;
use crate::canvas::{Canvas, Color};
use windows_sys::Win32::Foundation::RECT;

// 地平线与输入框对齐。插画靠右，宽窗口多出的空间留给标题。
pub(super) fn landscape(c: &mut Canvas, area: RECT, dark: bool) {
    let s = (area.bottom - area.top) as f32 / 144.0;
    let sx = ((area.right - area.left) as f32 / 480.0).min(s * 1.15);
    let x = |n: i32| area.right as f32 - (480 - n) as f32 * sx;
    let y = |n: i32| area.top as f32 + n as f32 * s;
    let color = |day, night| {
        let value: u32 = if dark { night } else { day };
        Color::new((value >> 16) as u8, (value >> 8) as u8, value as u8)
    };
    let sky = color(0xc2e0ff, 0x162751);
    let horizon = color(0xeaf4ff, 0x465c9a);
    let mist = color(0xedf5ff, 0x202f4a);
    let cloud = color(0xffffff, 0x566ca2);
    let distant = color(0xb0d1fa, 0x40588f);
    let ridge = color(0x83b3ef, 0x344e82);
    let rock = color(0x649bdf, 0x263f70);
    let foreground = color(0x437ac3, 0x182d53);
    c.fill_vertical_gradient(area, sky, horizon);
    let poly = |c: &mut Canvas, vertices: &[(i32, i32)], fill| {
        let points = vertices
            .iter()
            .map(|&(a, b)| (x(a), y(b)))
            .collect::<Vec<_>>();
        c.fill_polygon(&points, fill);
    };
    c.draw_circle(x(405), y(42), 24.0 * s, Some((cloud, 0.23)), None);
    c.draw_circle(
        x(405),
        y(42),
        17.0 * s,
        Some((color(0xffdf98, 0xffefbe), 1.0)),
        None,
    );
    if dark {
        c.draw_circle(
            x(410),
            y(36),
            14.0 * s,
            Some((color(0xffffff, 0x253866), 1.0)),
            None,
        );
        for (a, b) in [
            (107, 20),
            (180, 52),
            (225, 13),
            (313, 21),
            (390, 11),
            (455, 29),
            (472, 12),
            (367, 40),
        ] {
            c.draw_plus_aa(x(a), y(b), 2.0 * s, s, color(0xffffff, 0xffefbe));
        }
    }
    for (a, b, k) in [
        (128, 57, 0.83),
        (314, 40, 0.58),
        (428, 56, 0.84),
        (192, 79, 0.46),
    ] {
        let scale = sx.min(s) * k;
        let (cx, cy) = (x(a), y(b));
        for (dx, r) in [(-19.0, 6.0), (0.0, 10.5), (13.0, 6.0)] {
            c.draw_circle(
                cx + dx * scale,
                cy + (3.5 - r) * scale,
                r * scale,
                Some((cloud, 0.88)),
                None,
            );
        }
        c.draw_line_aa(
            (cx - 33.0 * scale, cy),
            (cx + 27.0 * scale, cy),
            7.0 * scale,
            cloud,
            0.95,
        );
    }
    poly(
        c,
        &[
            (0, 122),
            (96, 99),
            (144, 74),
            (154, 77),
            (163, 72),
            (200, 90),
            (242, 68),
            (276, 90),
            (338, 72),
            (367, 91),
            (427, 62),
            (480, 80),
            (480, 144),
            (0, 144),
        ],
        distant,
    );
    poly(
        c,
        &[
            (60, 134),
            (177, 101),
            (208, 83),
            (227, 94),
            (246, 90),
            (269, 96),
            (305, 72),
            (317, 75),
            (355, 48),
            (379, 69),
            (391, 66),
            (425, 90),
            (460, 71),
            (480, 77),
            (480, 144),
            (60, 144),
        ],
        ridge,
    );
    poly(
        c,
        &[
            (355, 48),
            (379, 69),
            (391, 66),
            (425, 90),
            (462, 108),
            (380, 113),
            (369, 87),
            (350, 76),
        ],
        rock,
    );
    poly(
        c,
        &[
            (320, 73),
            (355, 48),
            (379, 69),
            (391, 66),
            (405, 76),
            (390, 72),
            (378, 79),
            (357, 64),
            (352, 69),
            (346, 64),
            (334, 72),
            (332, 69),
        ],
        color(0xf4faff, 0xa1b7df),
    );
    poly(
        c,
        &[
            (134, 144),
            (211, 112),
            (257, 104),
            (296, 92),
            (339, 101),
            (359, 97),
            (393, 86),
            (447, 94),
            (480, 78),
            (480, 144),
        ],
        rock,
    );
    poly(
        c,
        &[
            (166, 144),
            (242, 123),
            (268, 115),
            (304, 112),
            (350, 117),
            (405, 108),
            (449, 96),
            (480, 89),
            (480, 144),
        ],
        foreground,
    );
    for (a, b, h) in [
        (286, 115, 10),
        (294, 114, 15),
        (304, 115, 9),
        (408, 109, 11),
        (420, 106, 19),
        (431, 104, 15),
        (439, 103, 10),
        (449, 102, 27),
        (461, 98, 17),
        (469, 99, 30),
        (478, 94, 15),
    ] {
        let r = h / 4;
        poly(
            c,
            &[
                (a - r, b),
                (a - r / 2, b - h / 3),
                (a - r + 1, b - h / 3),
                (a, b - h),
                (a + r - 1, b - h / 3),
                (a + r / 2, b - h / 3),
                (a + r, b),
            ],
            foreground,
        );
    }
    for (a, b, k) in [(172, 36, 0.85), (190, 25, 1.12), (207, 32, 0.6)] {
        let bird = color(0x5080b6, 0x96acd6);
        for direction in [-1.0, 1.0] {
            c.draw_line_aa(
                (x(a), y(b)),
                (x(a) + direction * s * 4.4 * k, y(b) - s * 2.7 * k),
                1.35 * s,
                bird,
                1.0,
            );
        }
    }
    balloon(c, x(257), y(38), s.min(sx), dark);
    // 文字下保留纯色底，并将远景自然过渡到左侧留白。
    let start = area.left.max(x(50) as i32);
    let end = x(225) as i32;
    c.fill_rect_alpha(rect(area.left, area.top, start, area.bottom), mist, 1.0);
    for col in start..end {
        let t = (col - start) as f32 / (end - start) as f32;
        c.fill_rect_alpha(
            rect(col, area.top, col + 1, area.bottom),
            mist,
            1.0 - t * t * (3.0 - 2.0 * t),
        );
    }
}

fn balloon(c: &mut Canvas, x: f32, y: f32, s: f32, dark: bool) {
    let paint = |c: &mut Canvas, vertices: &[(f32, f32)], color| {
        let points = vertices
            .iter()
            .map(|&(a, b)| (x + a * s, y + b * s))
            .collect::<Vec<_>>();
        c.fill_polygon(&points, color);
    };
    let orange = if dark {
        Color::new(229, 112, 81)
    } else {
        Color::new(253, 128, 79)
    };
    let ivory = Color::new(255, 238, 201);
    let basket = Color::new(155, 78, 60);
    for d in [-1.0, 1.0] {
        c.draw_line_aa(
            (x + d * 6.0 * s, y + 28.0 * s),
            (x + d * 3.0 * s, y + 36.0 * s),
            s,
            basket,
            1.0,
        );
    }
    paint(c, &[(-4., 35.), (4., 35.), (3., 40.), (-3., 40.)], basket);
    let outline = [
        (-21., 0.),
        (-20., -6.),
        (-17., -12.),
        (-12., -17.),
        (-6., -20.),
        (0., -21.),
        (6., -20.),
        (12., -17.),
        (17., -12.),
        (20., -6.),
        (21., 0.),
        (20., 7.),
        (17., 14.),
        (6., 29.),
        (-6., 29.),
        (-17., 14.),
        (-20., 7.),
    ];
    paint(c, &outline, orange);
    paint(
        c,
        &[
            (0., -21.),
            (6., -20.),
            (12., -17.),
            (17., -12.),
            (20., -6.),
            (21., 0.),
            (20., 7.),
            (17., 14.),
            (6., 29.),
            (0., 29.),
        ],
        Color::new(223, 81, 59),
    );
    paint(
        c,
        &[
            (0., -21.),
            (6., -19.),
            (11., -12.),
            (14., -4.),
            (14., 5.),
            (11., 14.),
            (4., 29.),
            (-4., 29.),
            (-11., 14.),
            (-14., 5.),
            (-14., -4.),
            (-11., -12.),
            (-6., -19.),
        ],
        ivory,
    );
    paint(
        c,
        &[
            (0., -21.),
            (3., -17.),
            (5., -9.),
            (6., 2.),
            (5., 13.),
            (2., 29.),
            (-2., 29.),
            (-5., 13.),
            (-6., 2.),
            (-5., -9.),
            (-3., -17.),
        ],
        orange,
    );
    c.draw_line_aa(
        (x - 5.0 * s, y + 29.0 * s),
        (x + 5.0 * s, y + 29.0 * s),
        2.1 * s,
        basket,
        1.0,
    );
}
