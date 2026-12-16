use crate::wide;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

/// RGB color stored as `(r, g, b)` for clear channel math and easy conversion to Win32 `COLORREF`
/// or DIB `0x00RRGGBB` (BGRA little-endian) pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }

    #[inline(always)]
    pub const fn bgra_opaque(self) -> u32 {
        (self.b as u32) | ((self.g as u32) << 8) | ((self.r as u32) << 16) | 0xFF00_0000
    }

    #[inline(always)]
    pub fn lerp(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Color {
            r: (self.r as f32 * inv + other.r as f32 * t + 0.5) as u8,
            g: (self.g as f32 * inv + other.g as f32 * t + 0.5) as u8,
            b: (self.b as f32 * inv + other.b as f32 * t + 0.5) as u8,
        }
    }
}

/// Top-down 32-bit BGRA DIB surface backed by an `HDC`, allowing fast analytical SDF anti-aliased
/// 2D vector drawing directly into pixels while still supporting native ClearType `DrawTextW`.
pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
    gdi_dirty: bool,
}

impl Canvas {
    pub unsafe fn new(reference_dc: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let dc = CreateCompatibleDC(reference_dc);
        if dc.is_null() {
            return None;
        }
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height; // top-down DIB
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
            return None;
        }
        let old_bitmap = SelectObject(dc, bitmap);
        Some(Self {
            dc,
            bitmap,
            old_bitmap,
            pixels: bits as *mut u32,
            width,
            height,
            gdi_dirty: false,
        })
    }

    pub fn dc(&mut self) -> HDC {
        self.gdi_dirty = true;
        self.dc
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    #[inline]
    fn ensure_cpu_sync(&mut self) {
        if self.gdi_dirty {
            unsafe {
                GdiFlush();
            }
            self.gdi_dirty = false;
        }
    }

    pub unsafe fn present_to(&self, target_dc: HDC) {
        BitBlt(
            target_dc,
            0,
            0,
            self.width,
            self.height,
            self.dc,
            0,
            0,
            SRCCOPY,
        );
    }

    pub fn fill_vertical_gradient(&mut self, rect: RECT, top: Color, bottom: Color) {
        self.ensure_cpu_sync();
        let x0 = rect.left.max(0);
        let y0 = rect.top.max(0);
        let x1 = rect.right.min(self.width);
        let y1 = rect.bottom.min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let span = (rect.bottom - rect.top).max(1) as f32;
        let stride = self.width as usize;
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(self.pixels, stride * self.height as usize) };
        for y in y0..y1 {
            let t = (y - rect.top) as f32 / span;
            let pixel = top.lerp(bottom, t).bgra_opaque();
            let row =
                &mut pixels[y as usize * stride + x0 as usize..y as usize * stride + x1 as usize];
            row.fill(pixel);
        }
    }

    #[inline(always)]
    fn blend_pixel_unchecked(&mut self, x: i32, y: i32, color: Color, alpha: f32) {
        if alpha <= 0.002 {
            return;
        }
        let idx = y as usize * self.width as usize + x as usize;
        unsafe {
            let dst = *self.pixels.add(idx);
            if alpha >= 0.998 {
                *self.pixels.add(idx) = color.bgra_opaque();
                return;
            }
            let a = (alpha * 256.0 + 0.5) as u32;
            let inv = 256 - a;
            let db = dst & 0xFF;
            let dg = (dst >> 8) & 0xFF;
            let dr = (dst >> 16) & 0xFF;
            let ob = (color.b as u32 * a + db * inv) >> 8;
            let og = (color.g as u32 * a + dg * inv) >> 8;
            let or = (color.r as u32 * a + dr * inv) >> 8;
            *self.pixels.add(idx) = ob | (og << 8) | (or << 16) | 0xFF00_0000;
        }
    }

    pub fn fill_rect_alpha(&mut self, rect: RECT, color: Color, alpha: f32) {
        if alpha <= 0.002 {
            return;
        }
        self.ensure_cpu_sync();
        let x0 = rect.left.max(0);
        let y0 = rect.top.max(0);
        let x1 = rect.right.min(self.width);
        let y1 = rect.bottom.min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        if alpha >= 0.998 {
            let pixel = color.bgra_opaque();
            let stride = self.width as usize;
            let pixels = unsafe {
                std::slice::from_raw_parts_mut(self.pixels, stride * self.height as usize)
            };
            for y in y0..y1 {
                let row = &mut pixels
                    [y as usize * stride + x0 as usize..y as usize * stride + x1 as usize];
                row.fill(pixel);
            }
        } else {
            for y in y0..y1 {
                for x in x0..x1 {
                    self.blend_pixel_unchecked(x, y, color, alpha);
                }
            }
        }
    }

    pub fn draw_hline(&mut self, x0: i32, x1: i32, y: i32, color: Color, alpha: f32) {
        self.fill_rect_alpha(
            RECT {
                left: x0,
                top: y,
                right: x1,
                bottom: y + 1,
            },
            color,
            alpha,
        );
    }

    /// Draws a smooth, diffused elevation shadow behind a rounded rectangle.
    pub fn draw_soft_shadow(
        &mut self,
        rect: RECT,
        radius: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        max_alpha: f32,
    ) {
        if max_alpha <= 0.002 || blur <= 0.5 {
            return;
        }
        self.ensure_cpu_sync();
        let w = (rect.right - rect.left) as f32;
        let h = (rect.bottom - rect.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let cx = rect.left as f32 + w * 0.5;
        let cy = rect.top as f32 + h * 0.5 + offset_y;
        let hx = (w * 0.5 - 1.0).max(0.5);
        let hy = (h * 0.5 - 1.0).max(0.5);
        let r = radius.min(hx).min(hy).max(0.0);

        let pad = (blur * 1.35).ceil() as i32;
        let x0 = (rect.left - pad).max(0);
        let y0 = ((rect.top as f32 + offset_y).floor() as i32 - pad).max(0);
        let x1 = (rect.right + pad).min(self.width);
        let y1 = ((rect.bottom as f32 + offset_y).ceil() as i32 + pad).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        // Skip pixels completely hidden inside the opaque card interior (inset by radius)
        let inner_x0 = rect.left + radius.ceil() as i32;
        let inner_x1 = rect.right - radius.ceil() as i32;
        let inner_y0 = rect.top + radius.ceil() as i32;
        let inner_y1 = rect.bottom - radius.ceil() as i32;

        let inv_blur = 1.0 / blur;
        for y in y0..y1 {
            let py = y as f32 + 0.5 - cy;
            let row_inside_y = y >= inner_y0 && y < inner_y1;
            for x in x0..x1 {
                if row_inside_y && x >= inner_x0 && x < inner_x1 {
                    continue;
                }
                let px = x as f32 + 0.5 - cx;
                let dist = sd_rounded_box(px, py, hx, hy, r);
                if dist >= blur * 1.35 {
                    continue;
                }
                // Smooth cubic falloff outside the box
                let t = ((dist + blur * 0.15) * inv_blur).clamp(0.0, 1.35) / 1.35;
                let falloff = (1.0 - t) * (1.0 - t) * (1.0 - t);
                let alpha = max_alpha * falloff;
                if alpha > 0.002 {
                    self.blend_pixel_unchecked(x, y, color, alpha);
                }
            }
        }
    }

    /// Draws an analytical sub-pixel anti-aliased rounded rectangle with optional border.
    pub fn draw_round_rect(
        &mut self,
        rect: RECT,
        radius: f32,
        fill: Option<(Color, f32)>,
        border: Option<(Color, f32, f32)>,
    ) {
        self.ensure_cpu_sync();
        let w = (rect.right - rect.left) as f32;
        let h = (rect.bottom - rect.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let cx = rect.left as f32 + w * 0.5;
        let cy = rect.top as f32 + h * 0.5;
        let hx = w * 0.5;
        let hy = h * 0.5;
        let r = radius.min(hx).min(hy).max(0.0);

        let x0 = (rect.left - 1).max(0);
        let y0 = (rect.top - 1).max(0);
        let x1 = (rect.right + 1).min(self.width);
        let y1 = (rect.bottom + 1).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let border_w = border.map(|(_, _, bw)| bw).unwrap_or(0.0);
        // Fast path interior bounds where SDF is strictly <= -(border_w + 1.5)
        let inset_x = (r.max(border_w) + 2.0).ceil() as i32;
        let inset_y = (r.max(border_w) + 2.0).ceil() as i32;
        let fast_x0 = (rect.left + inset_x).clamp(x0, x1);
        let fast_x1 = (rect.right - inset_x).clamp(x0, x1);
        let fast_y0 = (rect.top + inset_y).clamp(y0, y1);
        let fast_y1 = (rect.bottom - inset_y).clamp(y0, y1);

        if let Some((fill_color, fill_alpha)) = fill {
            if fast_x0 < fast_x1 && fast_y0 < fast_y1 && fill_alpha >= 0.998 {
                let pixel = fill_color.bgra_opaque();
                let stride = self.width as usize;
                let pixels = unsafe {
                    std::slice::from_raw_parts_mut(self.pixels, stride * self.height as usize)
                };
                for y in fast_y0..fast_y1 {
                    let row = &mut pixels[y as usize * stride + fast_x0 as usize
                        ..y as usize * stride + fast_x1 as usize];
                    row.fill(pixel);
                }
            }
        }

        let has_fast_fill =
            fill.is_some_and(|(_, a)| a >= 0.998) && fast_x0 < fast_x1 && fast_y0 < fast_y1;

        for y in y0..y1 {
            let py = y as f32 + 0.5 - cy;
            let in_fast_y = has_fast_fill && y >= fast_y0 && y < fast_y1;
            for x in x0..x1 {
                if in_fast_y && x >= fast_x0 && x < fast_x1 {
                    continue;
                }
                let px = x as f32 + 0.5 - cx;
                let dist = sd_rounded_box(px, py, hx, hy, r);
                if dist > 0.75 {
                    continue;
                }
                let outer_cov = (0.5 - dist).clamp(0.0, 1.0);
                if let Some((fill_color, fill_alpha)) = fill {
                    if let Some((border_color, border_alpha, bw)) = border {
                        let inner_cov = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                        let ring_cov = (outer_cov - inner_cov).max(0.0);
                        if inner_cov > 0.002 {
                            self.blend_pixel_unchecked(x, y, fill_color, inner_cov * fill_alpha);
                        }
                        if ring_cov > 0.002 {
                            // Composite fill under translucent border when border has alpha < 1
                            if border_alpha < 0.998 && fill_alpha > 0.002 {
                                self.blend_pixel_unchecked(x, y, fill_color, ring_cov * fill_alpha);
                            }
                            self.blend_pixel_unchecked(x, y, border_color, ring_cov * border_alpha);
                        }
                    } else {
                        self.blend_pixel_unchecked(x, y, fill_color, outer_cov * fill_alpha);
                    }
                } else if let Some((border_color, border_alpha, bw)) = border {
                    let inner_cov = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                    let ring_cov = (outer_cov - inner_cov).max(0.0);
                    if ring_cov > 0.002 {
                        self.blend_pixel_unchecked(x, y, border_color, ring_cov * border_alpha);
                    }
                }
            }
        }
    }

    /// Draws an anti-aliased horizontal gradient rounded rectangle (for CTAs & progress bars).
    pub fn fill_round_rect_gradient_h(
        &mut self,
        rect: RECT,
        radius: f32,
        left_color: Color,
        right_color: Color,
    ) {
        self.ensure_cpu_sync();
        let w = (rect.right - rect.left) as f32;
        let h = (rect.bottom - rect.top) as f32;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let cx = rect.left as f32 + w * 0.5;
        let cy = rect.top as f32 + h * 0.5;
        let hx = w * 0.5;
        let hy = h * 0.5;
        let r = radius.min(hx).min(hy).max(0.0);

        let x0 = (rect.left - 1).max(0);
        let y0 = (rect.top - 1).max(0);
        let x1 = (rect.right + 1).min(self.width);
        let y1 = (rect.bottom + 1).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let inv_w = 1.0 / w.max(1.0);

        for y in y0..y1 {
            let py = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let px = x as f32 + 0.5 - cx;
                let dist = sd_rounded_box(px, py, hx, hy, r);
                if dist > 0.75 {
                    continue;
                }
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let t = ((x - rect.left) as f32 * inv_w).clamp(0.0, 1.0);
                let color = left_color.lerp(right_color, t);
                self.blend_pixel_unchecked(x, y, color, cov);
            }
        }
    }

    /// Draws an anti-aliased circle with optional fill and stroke.
    pub fn draw_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        fill: Option<(Color, f32)>,
        border: Option<(Color, f32, f32)>,
    ) {
        self.ensure_cpu_sync();
        let x0 = (cx - radius - 2.0).floor() as i32;
        let y0 = (cy - radius - 2.0).floor() as i32;
        let x1 = (cx + radius + 2.0).ceil() as i32;
        let y1 = (cy + radius + 2.0).ceil() as i32;
        let x0 = x0.max(0);
        let y0 = y0.max(0);
        let x1 = x1.min(self.width);
        let y1 = y1.min(self.height);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let dist = (dx * dx + dy * dy).sqrt() - radius;
                if dist > 0.75 {
                    continue;
                }
                let outer_cov = (0.5 - dist).clamp(0.0, 1.0);
                if let Some((fill_color, fill_alpha)) = fill {
                    if let Some((border_color, border_alpha, bw)) = border {
                        let inner_cov = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                        let ring_cov = (outer_cov - inner_cov).max(0.0);
                        if inner_cov > 0.002 {
                            self.blend_pixel_unchecked(x, y, fill_color, inner_cov * fill_alpha);
                        }
                        if ring_cov > 0.002 {
                            self.blend_pixel_unchecked(x, y, border_color, ring_cov * border_alpha);
                        }
                    } else {
                        self.blend_pixel_unchecked(x, y, fill_color, outer_cov * fill_alpha);
                    }
                } else if let Some((border_color, border_alpha, bw)) = border {
                    let inner_cov = (0.5 - (dist + bw)).clamp(0.0, 1.0);
                    let ring_cov = (outer_cov - inner_cov).max(0.0);
                    if ring_cov > 0.002 {
                        self.blend_pixel_unchecked(x, y, border_color, ring_cov * border_alpha);
                    }
                }
            }
        }
    }

    /// Draws an anti-aliased rounded-cap line segment using exact point-to-segment SDF.
    pub fn draw_line_aa(
        &mut self,
        (x0, y0): (f32, f32),
        (x1, y1): (f32, f32),
        thickness: f32,
        color: Color,
        alpha: f32,
    ) {
        self.ensure_cpu_sync();
        let half = (thickness * 0.5).max(0.5);
        let pad = half + 1.5;
        let min_x = (x0.min(x1) - pad).floor().max(0.0) as i32;
        let max_x = (x0.max(x1) + pad).ceil().min(self.width as f32) as i32;
        let min_y = (y0.min(y1) - pad).floor().max(0.0) as i32;
        let max_y = (y0.max(y1) + pad).ceil().min(self.height as f32) as i32;

        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let t = if len_sq > 1e-6 {
                    (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let proj_x = x0 + dx * t;
                let proj_y = y0 + dy * t;
                let dist = ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt() - half;
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel_unchecked(x, y, color, cov * alpha);
                }
            }
        }
    }

    /// Draws a smooth anti-aliased two-segment checkmark with a single union SDF (no overlap seam).
    pub fn draw_check_aa(&mut self, cx: f32, cy: f32, size: f32, thickness: f32, color: Color) {
        self.ensure_cpu_sync();
        let ax = cx - size * 0.36;
        let ay = cy + size * 0.02;
        let bx = cx - size * 0.08;
        let by = cy + size * 0.30;
        let ex = cx + size * 0.38;
        let ey = cy - size * 0.28;

        let half = (thickness * 0.5).max(0.75);
        let pad = half + 1.5;
        let min_x = (ax.min(ex) - pad).floor().max(0.0) as i32;
        let max_x = (ax.max(ex) + pad).ceil().min(self.width as f32) as i32;
        let min_y = (ay.min(by).min(ey) - pad).floor().max(0.0) as i32;
        let max_y = (ay.max(by).max(ey) + pad).ceil().min(self.height as f32) as i32;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let d1 = sd_segment(px, py, ax, ay, bx, by);
                let d2 = sd_segment(px, py, bx, by, ex, ey);
                let dist = d1.min(d2) - half;
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel_unchecked(x, y, color, cov);
                }
            }
        }
    }

    /// Draws a smooth anti-aliased plus icon (`+`) without center double-blending.
    pub fn draw_plus_aa(&mut self, cx: f32, cy: f32, arm: f32, thickness: f32, color: Color) {
        self.ensure_cpu_sync();
        let half = (thickness * 0.5).max(0.75);
        let pad = arm + half + 1.5;
        let min_x = (cx - pad).floor().max(0.0) as i32;
        let max_x = (cx + pad).ceil().min(self.width as f32) as i32;
        let min_y = (cy - pad).floor().max(0.0) as i32;
        let max_y = (cy + pad).ceil().min(self.height as f32) as i32;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let d1 = sd_segment(px, py, cx - arm, cy, cx + arm, cy);
                let d2 = sd_segment(px, py, cx, cy - arm, cx, cy + arm);
                let dist = d1.min(d2) - half;
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel_unchecked(x, y, color, cov);
                }
            }
        }
    }

    /// Draws a smooth anti-aliased cross icon (`×`) without center double-blending.
    pub fn draw_cross_aa(
        &mut self,
        cx: f32,
        cy: f32,
        arm: f32,
        thickness: f32,
        color: Color,
        alpha: f32,
    ) {
        self.ensure_cpu_sync();
        let half = (thickness * 0.5).max(0.65);
        let pad = arm + half + 1.5;
        let min_x = (cx - pad).floor().max(0.0) as i32;
        let max_x = (cx + pad).ceil().min(self.width as f32) as i32;
        let min_y = (cy - pad).floor().max(0.0) as i32;
        let max_y = (cy + pad).ceil().min(self.height as f32) as i32;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let d1 = sd_segment(px, py, cx - arm, cy - arm, cx + arm, cy + arm);
                let d2 = sd_segment(px, py, cx + arm, cy - arm, cx - arm, cy + arm);
                let dist = d1.min(d2) - half;
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel_unchecked(x, y, color, cov * alpha);
                }
            }
        }
    }

    /// Draws a minimal sun icon (for switching to Light theme).
    pub fn draw_sun_aa(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        let core = radius * 0.44;
        self.draw_circle(cx, cy, core, Some((color, 1.0)), None);
        let r0 = radius * 0.70;
        let r1 = radius * 0.98;
        let stroke = (radius * 0.16).max(1.3);
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::FRAC_PI_4;
            let cos = angle.cos();
            let sin = angle.sin();
            self.draw_line_aa(
                (cx + cos * r0, cy + sin * r0),
                (cx + cos * r1, cy + sin * r1),
                stroke,
                color,
                1.0,
            );
        }
    }

    /// Draws a minimal crescent moon icon (for switching to Dark theme).
    pub fn draw_moon_aa(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        self.ensure_cpu_sync();
        let outer_r = radius * 0.85;
        let cut_r = outer_r * 0.82;
        let cut_cx = cx + outer_r * 0.42;
        let cut_cy = cy - outer_r * 0.34;
        let pad = outer_r + 2.0;
        let min_x = (cx - pad).floor().max(0.0) as i32;
        let max_x = (cx + pad).ceil().min(self.width as f32) as i32;
        let min_y = (cy - pad).floor().max(0.0) as i32;
        let max_y = (cy + pad).ceil().min(self.height as f32) as i32;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let d_outer = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - outer_r;
                let d_cut = ((px - cut_cx).powi(2) + (py - cut_cy).powi(2)).sqrt() - cut_r;
                let dist = d_outer.max(-d_cut);
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel_unchecked(x, y, color, cov);
                }
            }
        }
    }

    /// Draws a small expand icon (`↗`) for switching from Preview to full List mode.
    pub fn draw_expand_aa(&mut self, cx: f32, cy: f32, arm: f32, thickness: f32, color: Color) {
        self.draw_line_aa(
            (cx - arm, cy + arm),
            (cx + arm, cy - arm),
            thickness,
            color,
            1.0,
        );
        self.draw_line_aa(
            (cx + arm * 0.05, cy - arm),
            (cx + arm, cy - arm),
            thickness,
            color,
            1.0,
        );
        self.draw_line_aa(
            (cx + arm, cy - arm),
            (cx + arm, cy - arm * 0.05),
            thickness,
            color,
            1.0,
        );
    }

    // 扫描线只覆盖图形内部，边缘按三个子采样的像素覆盖率混合。
    pub fn fill_polygon(&mut self, points: &[(f32, f32)], color: Color) {
        self.ensure_cpu_sync();
        let mut top = self.height;
        let mut bottom = 0;
        let mut left = self.width;
        let mut right = 0;
        for &(x, y) in points {
            top = top.min(y.floor() as i32);
            bottom = bottom.max(y.ceil() as i32);
            left = left.min(x.floor() as i32);
            right = right.max(x.ceil() as i32);
        }
        left = left.max(0);
        right = right.min(self.width);
        if right <= left {
            return;
        }
        let mut crossings = Vec::with_capacity(points.len());
        let mut coverage = vec![0.0f32; (right - left) as usize];
        for y in top.max(0)..bottom.min(self.height) {
            coverage.fill(0.0);
            for sample in [1.0 / 6.0, 0.5, 5.0 / 6.0] {
                let sy = y as f32 + sample;
                crossings.clear();
                let mut prev = points[points.len() - 1];
                for &next in points {
                    if (prev.1 > sy) != (next.1 > sy) {
                        crossings
                            .push(prev.0 + (next.0 - prev.0) * (sy - prev.1) / (next.1 - prev.1));
                    }
                    prev = next;
                }
                crossings.sort_unstable_by(f32::total_cmp);
                for span in crossings.chunks_exact(2) {
                    for x in (span[0].floor() as i32).max(left)..(span[1].ceil() as i32).min(right)
                    {
                        let overlap = span[1].min(x as f32 + 1.0) - span[0].max(x as f32);
                        coverage[(x - left) as usize] += overlap / 3.0;
                    }
                }
            }
            for (offset, &alpha) in coverage.iter().enumerate() {
                self.blend_pixel_unchecked(left + offset as i32, y, color, alpha);
            }
        }
    }

    /// Draws ClearType text onto the backing GDI DC.
    pub unsafe fn draw_text(
        &mut self,
        mut rect: RECT,
        text: &str,
        font: HFONT,
        color: Color,
        format: u32,
    ) {
        let dc = self.dc();
        let wide_text = wide(text);
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color.colorref());
        DrawTextW(
            dc,
            wide_text.as_ptr(),
            -1,
            &mut rect,
            format | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old_font);
    }

    pub unsafe fn measure_text(&mut self, text: &str, font: HFONT) -> SIZE {
        let dc = self.dc();
        let wide_text = wide(text);
        let mut size: SIZE = zeroed();
        let old_font = SelectObject(dc, font);
        GetTextExtentPoint32W(
            dc,
            wide_text.as_ptr(),
            wide_text.len().saturating_sub(1) as i32,
            &mut size,
        );
        SelectObject(dc, old_font);
        size
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_bitmap);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[inline(always)]
fn sd_rounded_box(px: f32, py: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = px.abs() - (hx - r);
    let qy = py.abs() - (hy - r);
    let out_x = qx.max(0.0);
    let out_y = qy.max(0.0);
    (out_x * out_x + out_y * out_y).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline(always)]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 1e-6 {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let qx = ax + dx * t;
    let qy = ay + dy * t;
    ((px - qx) * (px - qx) + (py - qy) * (py - qy)).sqrt()
}

/// Generates a crisp 32x32 anti-aliased RGBA app icon with a blue-indigo rounded squircle
/// and clean white checkmark (zero GDI jaggies in taskbar and system tray).
pub unsafe fn create_app_icon(accent_start: Color, accent_end: Color) -> HICON {
    let size = 32i32;
    let screen = GetDC(null_mut());
    if screen.is_null() {
        return null_mut();
    }
    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut c_void = null_mut();
    let color_bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let mask_bitmap = CreateBitmap(size, size, 1, 1, null());
    let mut icon = null_mut();

    if !color_bitmap.is_null() && !bits.is_null() && !mask_bitmap.is_null() {
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let cx = 16.0f32;
        let cy = 16.0f32;
        let hx = 14.5f32;
        let hy = 14.5f32;
        let radius = 7.5f32;

        // Checkmark points
        let ax = 9.2f32;
        let ay = 16.2f32;
        let bx = 14.0f32;
        let by = 21.0f32;
        let ex = 23.0f32;
        let ey = 11.4f32;
        let check_half = 1.65f32;

        for y in 0..size {
            let py = y as f32 + 0.5;
            for x in 0..size {
                let px = x as f32 + 0.5;
                let bg_dist = sd_rounded_box(px - cx, py - cy, hx, hy, radius);
                let bg_cov = (0.5 - bg_dist).clamp(0.0, 1.0);
                if bg_cov <= 0.002 {
                    pixels[(y * size + x) as usize] = 0;
                    continue;
                }
                let grad_t = ((px + py) / 64.0).clamp(0.0, 1.0);
                let base = accent_start.lerp(accent_end, grad_t);
                let d1 = sd_segment(px, py, ax, ay, bx, by);
                let d2 = sd_segment(px, py, bx, by, ex, ey);
                let check_cov = (0.5 - (d1.min(d2) - check_half)).clamp(0.0, 1.0);

                let r = (base.r as f32 * (1.0 - check_cov) + 255.0 * check_cov + 0.5) as u32;
                let g = (base.g as f32 * (1.0 - check_cov) + 255.0 * check_cov + 0.5) as u32;
                let b = (base.b as f32 * (1.0 - check_cov) + 255.0 * check_cov + 0.5) as u32;
                let a = (bg_cov * 255.0 + 0.5) as u32;
                // Premultiplied alpha for Win32 32-bit icons
                let pr = (r * a + 127) / 255;
                let pg = (g * a + 127) / 255;
                let pb = (b * a + 127) / 255;
                pixels[(y * size + x) as usize] = pb | (pg << 8) | (pr << 16) | (a << 24);
            }
        }

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bitmap,
            hbmColor: color_bitmap,
        };
        icon = CreateIconIndirect(&info);
    }

    if !mask_bitmap.is_null() {
        DeleteObject(mask_bitmap);
    }
    if !color_bitmap.is_null() {
        DeleteObject(color_bitmap);
    }
    ReleaseDC(null_mut(), screen);
    icon
}
