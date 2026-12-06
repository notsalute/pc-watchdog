use std::ffi::c_void;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
struct StartupInput {
    version: u32,
    debug_callback: usize,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut Handle) -> i32;
    fn GdipDeleteGraphics(graphics: Handle) -> i32;
    fn GdipSetSmoothingMode(graphics: Handle, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(graphics: Handle, mode: i32) -> i32;
    fn GdipSetClipRectI(graphics: Handle, x: i32, y: i32, w: i32, h: i32, combine: i32) -> i32;
    fn GdipResetClip(graphics: Handle) -> i32;
    fn GdipCreatePath(fill_mode: i32, path: *mut Handle) -> i32;
    fn GdipDeletePath(path: Handle) -> i32;
    fn GdipAddPathArc(path: Handle, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipAddPathRectangle(path: Handle, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipAddPathLine(path: Handle, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipAddPathLine2(path: Handle, points: *const PointF, count: i32) -> i32;
    fn GdipClosePathFigure(path: Handle) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut Handle) -> i32;
    fn GdipCreateLineBrush(a: *const PointF, b: *const PointF, c1: u32, c2: u32, wrap: i32, brush: *mut Handle) -> i32;
    fn GdipDeleteBrush(brush: Handle) -> i32;
    fn GdipFillPath(graphics: Handle, brush: Handle, path: Handle) -> i32;
    fn GdipFillEllipse(graphics: Handle, brush: Handle, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut Handle) -> i32;
    fn GdipDeletePen(pen: Handle) -> i32;
    fn GdipSetPenDashStyle(pen: Handle, style: i32) -> i32;
    fn GdipSetPenLineJoin(pen: Handle, join: i32) -> i32;
    fn GdipDrawLine(graphics: Handle, pen: Handle, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipDrawLines(graphics: Handle, pen: Handle, points: *const PointF, count: i32) -> i32;
}

pub fn argb(color: COLORREF, alpha: u8) -> u32 {
    let r = color & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = (color >> 16) & 0xFF;
    (u32::from(alpha) << 24) | (r << 16) | (g << 8) | b
}

pub struct Session(usize);

impl Session {
    pub fn start() -> Self {
        let input = StartupInput {
            version: 1,
            debug_callback: 0,
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0;
        unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        Self(token)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) };
    }
}

struct Path(Handle);

impl Path {
    fn new() -> Self {
        let mut p = null_mut();
        unsafe { GdipCreatePath(0, &mut p) };
        Self(p)
    }

    fn rounded(r: &RECT, radius: f32) -> Self {
        let path = Self::new();
        let (x, y) = (r.left as f32, r.top as f32);
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let d = (radius * 2.0).min(w).min(h);
        unsafe {
            if d <= 0.0 {
                GdipAddPathRectangle(path.0, x, y, w, h);
            } else {
                GdipAddPathArc(path.0, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path.0, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path.0, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path.0, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path.0);
            }
        }
        path
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe { GdipDeletePath(self.0) };
    }
}

struct Brush(Handle);

impl Brush {
    fn solid(color: u32) -> Self {
        let mut b = null_mut();
        unsafe { GdipCreateSolidFill(color, &mut b) };
        Self(b)
    }

    fn vertical(top: f32, bottom: f32, from: u32, to: u32) -> Self {
        let a = PointF { x: 0.0, y: top };
        let b = PointF { x: 0.0, y: bottom };
        let mut brush = null_mut();
        unsafe { GdipCreateLineBrush(&a, &b, from, to, 0, &mut brush) };
        Self(brush)
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe { GdipDeleteBrush(self.0) };
    }
}

struct Pen(Handle);

impl Pen {
    fn new(color: u32, width: f32) -> Self {
        let mut p = null_mut();
        unsafe { GdipCreatePen1(color, width, 0, &mut p) };
        Self(p)
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe { GdipDeletePen(self.0) };
    }
}

pub struct Canvas(Handle);

impl Canvas {
    pub fn new(hdc: HDC) -> Self {
        let mut g = null_mut();
        unsafe {
            GdipCreateFromHDC(hdc, &mut g);
            GdipSetSmoothingMode(g, 4);
            GdipSetPixelOffsetMode(g, 4);
        }
        Self(g)
    }

    pub fn clip(&self, r: &RECT) {
        unsafe { GdipSetClipRectI(self.0, r.left, r.top, r.right - r.left, r.bottom - r.top, 0) };
    }

    pub fn unclip(&self) {
        unsafe { GdipResetClip(self.0) };
    }

    pub fn round_rect(&self, r: &RECT, radius: i32, color: COLORREF, alpha: u8) {
        let path = Path::rounded(r, radius as f32);
        let brush = Brush::solid(argb(color, alpha));
        unsafe { GdipFillPath(self.0, brush.0, path.0) };
    }

    pub fn circle(&self, cx: f32, cy: f32, radius: f32, color: COLORREF, alpha: u8) {
        let brush = Brush::solid(argb(color, alpha));
        unsafe { GdipFillEllipse(self.0, brush.0, cx - radius, cy - radius, radius * 2.0, radius * 2.0) };
    }

    pub fn dashed_line(&self, x1: f32, y: f32, x2: f32, color: COLORREF, alpha: u8) {
        let pen = Pen::new(argb(color, alpha), 1.0);
        unsafe {
            GdipSetPenDashStyle(pen.0, 1);
            GdipDrawLine(self.0, pen.0, x1, y, x2, y);
        }
    }

    pub fn area(&self, points: &[PointF], top: f32, bottom: f32, color: COLORREF, width: f32) {
        if points.len() < 2 {
            return;
        }
        let (first, last) = (points[0], points[points.len() - 1]);
        let path = Path::new();
        let fill = Brush::vertical(top - 1.0, bottom + 1.0, argb(color, 80), argb(color, 0));
        let pen = Pen::new(argb(color, 255), width);
        unsafe {
            GdipAddPathLine2(path.0, points.as_ptr(), points.len() as i32);
            GdipAddPathLine(path.0, last.x, last.y, last.x, bottom);
            GdipAddPathLine(path.0, last.x, bottom, first.x, bottom);
            GdipClosePathFigure(path.0);
            GdipFillPath(self.0, fill.0, path.0);
            GdipSetPenLineJoin(pen.0, 2);
            GdipDrawLines(self.0, pen.0, points.as_ptr(), points.len() as i32);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.0) };
    }
}
