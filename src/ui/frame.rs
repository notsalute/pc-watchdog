use std::collections::VecDeque;

use windows_sys::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

use super::theme::{color, dp, dpf, WRAP};
use crate::gdiplus::{Canvas, PointF};
use crate::lag::GRAPH_LEN;

pub(super) struct Frame {
    pub(super) hdc: HDC,
    pub(super) canvas: Canvas,
}

impl Frame {
    pub(super) fn text(&self, s: &str, mut r: RECT, font: HFONT, color: COLORREF, format: u32) {
        let w: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            SelectObject(self.hdc, font);
            SetTextColor(self.hdc, color);
            DrawTextW(self.hdc, w.as_ptr(), w.len() as i32, &mut r, format);
        }
    }

    pub(super) fn width(&self, s: &str, font: HFONT) -> i32 {
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            SelectObject(self.hdc, font);
            GetTextExtentPoint32W(self.hdc, w.as_ptr(), w.len() as i32, &mut size);
        }
        size.cx
    }

    pub(super) fn wrapped_height(&self, s: &str, font: HFONT, width: i32) -> i32 {
        let w: Vec<u16> = s.encode_utf16().collect();
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        unsafe {
            SelectObject(self.hdc, font);
            DrawTextW(self.hdc, w.as_ptr(), w.len() as i32, &mut r, WRAP | DT_CALCRECT);
        }
        r.bottom
    }

    pub(super) fn card(&self, r: RECT, fill: COLORREF) {
        self.canvas.round_rect(&r, dp(12), fill, 255);
    }

    pub(super) fn divider(&self, left: i32, right: i32, y: i32) {
        self.canvas
            .round_rect(&rect(left, y, right, y + 1), 0, color::LINE, 255);
    }

    pub(super) fn switch(&self, r: RECT, on: bool) {
        let h = r.bottom - r.top;
        self.canvas
            .round_rect(&r, h / 2, if on { color::ACCENT } else { color::OFF }, 255);
        let radius = h as f32 / 2.0 - dpf(3);
        let cx = if on {
            r.right as f32 - dpf(3) - radius
        } else {
            r.left as f32 + dpf(3) + radius
        };
        self.canvas
            .circle(cx, (r.top + r.bottom) as f32 / 2.0, radius, color::WHITE, 255);
    }

    pub(super) fn graph(&self, r: RECT, values: &VecDeque<f32>, line: COLORREF, limit: i32) {
        let height = (r.bottom - r.top) as f32;
        let width = (r.right - r.left) as f32;
        if limit > 0 {
            let y = r.bottom as f32 - limit as f32 / 100.0 * height;
            self.canvas
                .dashed_line(r.left as f32, y, r.right as f32, color::RED, 110);
        }
        let n = values.len();
        let step = width / (GRAPH_LEN - 1) as f32;
        let points: Vec<PointF> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| PointF {
                x: r.right as f32 - (n - 1 - i) as f32 * step,
                y: r.bottom as f32 - v.min(100.0) / 100.0 * (height - 2.0) - 1.0,
            })
            .collect();
        self.canvas
            .area(&points, r.top as f32, r.bottom as f32, line, dpf(2) * 0.9);
    }
}

pub(super) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) fn percent(v: Option<f64>) -> String {
    v.map_or_else(|| "--".into(), |v| format!("{v:.0}%"))
}

pub(super) fn speed(bytes: f64) -> String {
    if bytes >= 1048576.0 {
        format!("{:.1} MB/s", bytes / 1048576.0)
    } else {
        format!("{:.0} KB/s", bytes / 1024.0)
    }
}

pub(super) fn bandwidth(bytes: f64) -> String {
    let mbps = bytes * 8.0 / 1e6;
    if mbps >= 1.0 {
        format!("{mbps:.1} Mbps")
    } else {
        format!("{:.0} Kbps", bytes * 8.0 / 1e3)
    }
}
