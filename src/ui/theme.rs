use std::sync::atomic::{AtomicI32, Ordering};

use windows_sys::Win32::Foundation::COLORREF;
use windows_sys::Win32::Graphics::Gdi::*;

use crate::monitor::Resource;
use crate::util::wide;

pub(super) static DPI: AtomicI32 = AtomicI32::new(96);

pub(super) fn dp(v: i32) -> i32 {
    v * DPI.load(Ordering::Relaxed) / 96
}

pub(super) fn dpf(v: i32) -> f32 {
    dp(v) as f32
}

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub(super) mod color {
    use super::rgb;
    use windows_sys::Win32::Foundation::COLORREF;

    pub const BG: COLORREF = rgb(16, 18, 23);
    pub const CARD: COLORREF = rgb(25, 28, 35);
    pub const CARD_HOVER: COLORREF = rgb(32, 36, 45);
    pub const LINE: COLORREF = rgb(38, 42, 52);
    pub const CHIP: COLORREF = rgb(33, 37, 46);
    pub const TEXT: COLORREF = rgb(232, 234, 238);
    pub const SOFT: COLORREF = rgb(196, 200, 208);
    pub const MUTED: COLORREF = rgb(128, 134, 146);
    pub const ACCENT: COLORREF = rgb(52, 211, 153);
    pub const ACCENT_HOVER: COLORREF = rgb(94, 228, 178);
    pub const ON_ACCENT: COLORREF = rgb(10, 30, 22);
    pub const CPU: COLORREF = rgb(96, 165, 250);
    pub const RAM: COLORREF = rgb(167, 139, 250);
    pub const DISK: COLORREF = rgb(251, 191, 36);
    pub const RED: COLORREF = rgb(248, 113, 113);
    pub const AMBER: COLORREF = rgb(251, 191, 36);
    pub const OFF: COLORREF = rgb(58, 63, 75);
    pub const WHITE: COLORREF = rgb(255, 255, 255);
}

pub(super) fn resource_color(r: Resource) -> COLORREF {
    match r {
        Resource::Cpu => color::CPU,
        Resource::Ram => color::RAM,
        Resource::Disk => color::DISK,
    }
}

pub(super) const LINE: u32 = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
pub(super) const CENTER: u32 = LINE | DT_CENTER;
pub(super) const RIGHT: u32 = LINE | DT_RIGHT;
pub(super) const WRAP: u32 = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX;

pub(super) struct Fonts {
    pub(super) body: HFONT,
    pub(super) bold: HFONT,
    pub(super) small: HFONT,
    pub(super) small_bold: HFONT,
    pub(super) tiny: HFONT,
    pub(super) big: HFONT,
}

impl Fonts {
    pub(super) fn new() -> Self {
        let make = |px: i32, weight: i32| unsafe {
            let face = wide("Segoe UI");
            CreateFontW(
                -dp(px),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_TT_PRECIS as u32,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                face.as_ptr(),
            )
        };
        Self {
            body: make(13, FW_NORMAL as i32),
            bold: make(13, FW_SEMIBOLD as i32),
            small: make(12, FW_NORMAL as i32),
            small_bold: make(12, FW_SEMIBOLD as i32),
            tiny: make(11, FW_SEMIBOLD as i32),
            big: make(26, FW_SEMIBOLD as i32),
        }
    }
}

pub(super) fn problem_color(problem: &str) -> COLORREF {
    if problem.starts_with("CPU") {
        color::CPU
    } else if problem.starts_with("RAM") {
        color::RAM
    } else {
        color::DISK
    }
}

pub(super) fn action_color(action: &str) -> COLORREF {
    if action.starts_with("Killed") {
        color::ACCENT
    } else if action.starts_with("Kill failed") {
        color::RED
    } else {
        color::MUTED
    }
}
