use std::mem::{size_of, zeroed};
use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::theme::dp;
use super::{with_app, Tab, Target, APP_NAME, CMD_BROWSE, CMD_RUNNING};
use crate::startup;
use crate::util::{self, wide};

pub(super) fn message(hwnd: HWND, text: &str, flags: u32) -> i32 {
    let text = wide(text);
    let title = wide(APP_NAME);
    unsafe { MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), flags) }
}

pub(super) fn invalidate(hwnd: HWND) {
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

pub(super) fn show_window(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    invalidate(hwnd);
}

pub(super) fn hide_to_tray(hwnd: HWND) {
    unsafe { ShowWindow(hwnd, SW_HIDE) };
    util::release_memory();
    with_app(|app| {
        if !app.shown_tray_hint {
            app.shown_tray_hint = true;
            app.balloon(
                APP_NAME,
                "Still watching in the background. Click the tray icon to open it.",
                false,
            );
        }
    });
}

pub(super) fn toggle_startup(hwnd: HWND) {
    let Some((admin, enabled)) = with_app(|a| (a.admin, a.startup_on)) else {
        return;
    };
    let result = match (admin, enabled) {
        (true, true) => startup::remove(),
        (true, false) => startup::install(&startup::current_user()),
        (false, enabled) => match startup::change_as_admin(hwnd, !enabled) {
            true => Ok(()),
            false => Err(String::new()),
        },
    };
    if let Err(reason) = result {
        let mut text = if enabled {
            "Couldn't remove PC Watchdog from startup."
        } else {
            "Couldn't add PC Watchdog to startup."
        }
        .to_string();
        if !reason.is_empty() {
            text += "\n\nWindows said:\n";
            text += &reason;
        }
        message(hwnd, &text, MB_ICONWARNING);
    }
    let installed = startup::is_installed();
    with_app(|a| a.startup_on = installed);
}

pub(super) fn pick_program(hwnd: HWND) {
    let Some((programs, anchor)) = with_app(|a| (a.dog.killable_programs(&a.never_kill), a.add_button)) else {
        return;
    };
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        let running = CreatePopupMenu();
        let browse = wide("Browse for an .exe file...");
        AppendMenuW(menu, MF_STRING, CMD_BROWSE, browse.as_ptr());
        if programs.is_empty() {
            let none = wide("(nothing to add)");
            AppendMenuW(running, MF_STRING | MF_GRAYED, 0, none.as_ptr());
        }
        for (i, name) in programs.iter().take(400).enumerate() {
            let label = wide(name);
            AppendMenuW(running, MF_STRING, CMD_RUNNING + i, label.as_ptr());
        }
        let label = wide("Pick a running program");
        AppendMenuW(menu, MF_POPUP, running as usize, label.as_ptr());
        let mut pt = POINT {
            x: anchor.left,
            y: anchor.bottom + dp(4),
        };
        ClientToScreen(hwnd, &mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        ) as usize;
        DestroyMenu(menu);
        cmd
    };

    let name = match chosen {
        CMD_BROWSE => browse_for_exe(hwnd),
        n if n >= CMD_RUNNING => programs.get(n - CMD_RUNNING).cloned(),
        _ => None,
    };
    if let Some(name) = name {
        if let Some(Err(why)) = with_app(|a| a.never_kill.add(&name)) {
            message(hwnd, &why, MB_ICONINFORMATION);
        }
    }
}

pub(super) fn browse_for_exe(hwnd: HWND) -> Option<String> {
    let mut file = [0u16; 520];
    let filter: Vec<u16> = "Programs (*.exe)\0*.exe\0All files\0*.*\0\0".encode_utf16().collect();
    let title = wide("Choose a program PC Watchdog must never kill");
    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let path = util::from_wide(&file);
    path.rsplit(['\\', '/']).next().map(str::to_string)
}

pub(super) fn restart_as_admin(hwnd: HWND) {
    if startup::relaunch_as_admin(hwnd) {
        with_app(|a| a.lock.take());
        unsafe { DestroyWindow(hwnd) };
    }
}

pub(super) fn open_folder(hwnd: HWND) {
    let Some(dir) = with_app(|a| a.dir.display().to_string()) else {
        return;
    };
    let verb = wide("open");
    let dir = wide(&dir);
    unsafe { ShellExecuteW(hwnd, verb.as_ptr(), dir.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

pub(super) fn activate(hwnd: HWND, target: Target) {
    match target {
        Target::Tab(tab) => {
            with_app(|a| a.tab = tab);
        }
        Target::AutoKill => {
            with_app(|a| {
                a.settings.auto_kill = !a.settings.auto_kill;
                a.save_settings();
            });
        }
        Target::ProtectForeground => {
            with_app(|a| {
                a.settings.protect_foreground = !a.settings.protect_foreground;
                a.save_settings();
            });
        }
        Target::Startup => toggle_startup(hwnd),
        Target::Limit(r, up) => {
            with_app(|a| {
                a.settings.nudge_limit(r, up);
                a.save_settings();
            });
        }
        Target::Seconds(r, up) => {
            with_app(|a| {
                a.settings.nudge_secs(r, up);
                a.save_settings();
            });
        }
        Target::Row(i) => {
            with_app(|a| a.expanded = if a.expanded == Some(i) { None } else { Some(i) });
        }
        Target::ClearHistory => {
            if message(hwnd, "Clear the whole lag history?", MB_YESNO | MB_ICONQUESTION) == IDYES {
                with_app(|a| {
                    a.history.clear();
                    a.expanded = None;
                    a.scroll[Tab::History as usize] = 0;
                });
            }
        }
        Target::AddProgram => pick_program(hwnd),
        Target::Remove(i) => {
            with_app(|a| a.never_kill.remove(i));
        }
        Target::FixAdmin => {
            restart_as_admin(hwnd);
            return;
        }
        Target::OpenFolder => open_folder(hwnd),
        Target::Exit => {
            unsafe { DestroyWindow(hwnd) };
            return;
        }
    }
    invalidate(hwnd);
}
