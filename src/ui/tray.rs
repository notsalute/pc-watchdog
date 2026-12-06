use std::mem::{size_of, zeroed};
use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::frame::percent;
use super::{with_app, App, APP_NAME, CMD_AUTO_KILL, CMD_EXIT, CMD_SHOW, WM_TRAY};
use crate::util::{copy_wide, wide};

impl App {
    pub(super) fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = 1;
        nid
    }

    pub(super) fn add_tray_icon(&self) {
        let mut nid = self.tray_data();
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = self.small_icon;
        copy_wide(&mut nid.szTip, APP_NAME);
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    }

    pub(super) fn remove_tray_icon(&self) {
        let nid = self.tray_data();
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }

    pub(super) fn balloon(&self, title: &str, text: &str, warning: bool) {
        let mut nid = self.tray_data();
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, text);
        nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    pub(super) fn update_tray_tip(&self) {
        let m = &self.dog.metrics;
        let mut nid = self.tray_data();
        nid.uFlags = NIF_TIP;
        let tip = format!(
            "{APP_NAME}\nCPU {}  RAM {}  Disk {}",
            percent(m.cpu),
            percent(m.ram),
            percent(m.disk)
        );
        copy_wide(&mut nid.szTip, &tip);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }
}

pub(super) fn show_tray_menu(hwnd: HWND) {
    let auto_kill = with_app(|a| a.settings.auto_kill).unwrap_or(false);
    unsafe {
        let menu = CreatePopupMenu();
        let open = wide("Open PC Watchdog");
        let kill = wide("Auto-kill the culprit");
        let exit = wide("Exit");
        AppendMenuW(menu, MF_STRING, CMD_SHOW, open.as_ptr());
        AppendMenuW(
            menu,
            MF_STRING | if auto_kill { MF_CHECKED } else { 0 },
            CMD_AUTO_KILL,
            kill.as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, CMD_EXIT, exit.as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}
