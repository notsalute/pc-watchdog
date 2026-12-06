mod actions;
mod frame;
mod pages;
mod theme;
mod tray;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::gdiplus::{self, Canvas};
use crate::history::History;
use crate::lag::Watchdog;
use crate::monitor::Resource;
use crate::settings::{NeverKill, Settings};
use crate::startup;
use crate::util::{self, exe_dir, wide, InstanceLock};
use actions::{activate, hide_to_tray, invalidate, show_window};
use frame::{rect, Frame};
use theme::{color, dp, Fonts, DPI};
use tray::show_tray_menu;

const CLASS_NAME: &str = "PCWatchdogMainWindow";
const APP_NAME: &str = "PC Watchdog";
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW_ME: u32 = WM_APP + 2;
const CMD_SHOW: usize = 200;
const CMD_AUTO_KILL: usize = 201;
const CMD_EXIT: usize = 202;
const CMD_BROWSE: usize = 300;
const CMD_RUNNING: usize = 1000;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Live,
    History,
    NeverKill,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Live, Tab::History, Tab::NeverKill, Tab::Settings];

    fn title(self) -> &'static str {
        match self {
            Tab::Live => "Live",
            Tab::History => "History",
            Tab::NeverKill => "Never kill",
            Tab::Settings => "Settings",
        }
    }

    fn scrolls(self) -> bool {
        matches!(self, Tab::History | Tab::NeverKill)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Tab(Tab),
    AutoKill,
    ProtectForeground,
    Startup,
    Limit(Resource, bool),
    Seconds(Resource, bool),
    Row(usize),
    ClearHistory,
    AddProgram,
    Remove(usize),
    FixAdmin,
    OpenFolder,
    Exit,
}

struct Hit {
    rect: RECT,
    target: Target,
}

struct App {
    hwnd: HWND,
    lock: Option<InstanceLock>,
    dir: PathBuf,
    settings: Settings,
    never_kill: NeverKill,
    history: History,
    dog: Watchdog,
    admin: bool,
    startup_on: bool,
    shown_tray_hint: bool,
    small_icon: HICON,
    fonts: Fonts,
    tab: Tab,
    scroll: [i32; 4],
    content_height: [i32; 4],
    view_height: i32,
    expanded: Option<usize>,
    add_button: RECT,
    hits: Vec<Hit>,
    clip: RECT,
    hover: Option<Target>,
    tracking_mouse: bool,
}

impl App {
    fn save_settings(&self) {
        self.settings.save(&self.dir.join("settings.ini"));
    }

    fn hit(&mut self, r: RECT, target: Target) {
        let mut visible = rect(0, 0, 0, 0);
        if unsafe { IntersectRect(&mut visible, &r, &self.clip) } != 0 {
            self.hits.push(Hit { rect: visible, target });
        }
    }

    fn hovered(&self, target: Target) -> bool {
        self.hover == Some(target)
    }

    fn target_at(&self, x: i32, y: i32) -> Option<Target> {
        let p = POINT { x, y };
        self.hits
            .iter()
            .rev()
            .find(|h| unsafe { PtInRect(&h.rect, p) } != 0)
            .map(|h| h.target)
    }

    fn tab_index(&self) -> usize {
        self.tab as usize
    }

    fn scroll_by(&mut self, delta: i32) {
        let i = self.tab_index();
        let max = (self.content_height[i] - self.view_height).max(0);
        self.scroll[i] = (self.scroll[i] + delta).clamp(0, max);
    }

    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }

    fn tick(&mut self) {
        let visible = self.visible();
        for event in self.dog.tick(visible, &self.settings, &self.never_kill) {
            self.balloon(
                &format!("{} - lag detected", event.problem),
                &format!("{}\n{}", event.program, event.action),
                true,
            );
            self.history.push(event);
        }
        self.update_tray_tip();
        if visible {
            unsafe { InvalidateRect(self.hwnd, null(), 0) };
        }
    }

    fn paint(&mut self, target: HDC) {
        let mut client = rect(0, 0, 0, 0);
        unsafe { GetClientRect(self.hwnd, &mut client) };
        let (w, h) = (client.right, client.bottom);
        if w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let hdc = CreateCompatibleDC(target);
            let bitmap = CreateCompatibleBitmap(target, w, h);
            let old_bitmap = SelectObject(hdc, bitmap);
            let old_font = SelectObject(hdc, self.fonts.body);
            SetBkMode(hdc, TRANSPARENT as i32);
            let bg = CreateSolidBrush(color::BG);
            FillRect(hdc, &client, bg);
            DeleteObject(bg);

            let frame = Frame {
                hdc,
                canvas: Canvas::new(hdc),
            };
            self.draw(&frame, client);
            drop(frame);

            BitBlt(target, 0, 0, w, h, hdc, 0, 0, SRCCOPY);
            SelectObject(hdc, old_font);
            SelectObject(hdc, old_bitmap);
            DeleteObject(bitmap);
            DeleteDC(hdc);
        }
    }
}

fn point_from(lparam: LPARAM) -> (i32, i32) {
    ((lparam & 0xFFFF) as i16 as i32, ((lparam >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
    if taskbar_created != 0 && msg == taskbar_created {
        with_app(|a| a.add_tray_icon());
        return 0;
    }
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_app(|a| a.paint(hdc));
            EndPaint(hwnd, &ps);
            0
        }
        WM_SIZE => {
            if wparam as u32 == SIZE_MINIMIZED {
                hide_to_tray(hwnd);
            }
            0
        }
        WM_TIMER => {
            with_app(App::tick);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = point_from(lparam);
            with_app(|a| {
                if !a.tracking_mouse {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                    a.tracking_mouse = true;
                }
                let hover = a.target_at(x, y);
                if hover != a.hover {
                    a.hover = hover;
                    invalidate(hwnd);
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            with_app(|a| {
                a.tracking_mouse = false;
                if a.hover.take().is_some() {
                    invalidate(hwnd);
                }
            });
            0
        }
        WM_SETCURSOR => {
            let over_something =
                (lparam & 0xFFFF) as u32 == HTCLIENT && with_app(|a| a.hover.is_some()).unwrap_or(false);
            if over_something {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point_from(lparam);
            if let Some(Some(target)) = with_app(|a| a.target_at(x, y)) {
                activate(hwnd, target);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            with_app(|a| {
                if a.tab.scrolls() {
                    a.scroll_by(-delta * dp(60) / WHEEL_DELTA as i32);
                    invalidate(hwnd);
                }
            });
            0
        }
        WM_KEYDOWN => {
            let key = wparam as u16;
            if key == VK_ESCAPE {
                hide_to_tray(hwnd);
                return 0;
            }
            if key == VK_TAB && GetKeyState(VK_CONTROL as i32) < 0 {
                let back = GetKeyState(VK_SHIFT as i32) < 0;
                with_app(|a| {
                    let n = Tab::ALL.len();
                    let i = (a.tab_index() + if back { n - 1 } else { 1 }) % n;
                    a.tab = Tab::ALL[i];
                });
                invalidate(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            match wparam & 0xFFFF {
                CMD_SHOW => show_window(hwnd),
                CMD_AUTO_KILL => {
                    with_app(|a| {
                        a.settings.auto_kill = !a.settings.auto_kill;
                        a.save_settings();
                    });
                    invalidate(hwnd);
                }
                CMD_EXIT => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_TRAY => {
            let event = (lparam & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_window(hwnd),
                NIN_BALLOONUSERCLICK => {
                    with_app(|a| a.tab = Tab::History);
                    show_window(hwnd);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_SHOW_ME => {
            show_window(hwnd);
            0
        }
        WM_CLOSE => {
            hide_to_tray(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            with_app(|a| a.remove_tray_icon());
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn dark_title_bar(hwnd: HWND) {
    let dark: i32 = 1;
    let caption = color::BG;
    let text = color::TEXT;
    let border = color::LINE;
    unsafe {
        DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const _, 4);
        DwmSetWindowAttribute(hwnd, 35, &caption as *const _ as *const _, 4);
        DwmSetWindowAttribute(hwnd, 36, &text as *const _ as *const _, 4);
        DwmSetWindowAttribute(hwnd, 34, &border as *const _ as *const _, 4);
    }
}

pub fn focus_existing_window() {
    let class = wide(CLASS_NAME);
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_SHOW_ME, 0, 0);
        }
    }
}

pub fn run(start_hidden: bool, lock: InstanceLock) {
    unsafe {
        SetProcessDPIAware();
        let screen = GetDC(null_mut());
        DPI.store(GetDeviceCaps(screen, LOGPIXELSY as i32), Ordering::Relaxed);
        ReleaseDC(null_mut(), screen);
    }
    let _gdiplus = gdiplus::Session::start();

    let dir = exe_dir();
    let settings = Settings::load(&dir.join("settings.ini"));
    let never_kill = NeverKill::load(dir.join("ignore.txt"));
    let history = History::load(dir.join("history.txt"));
    let startup_on = startup::is_installed();
    let admin = util::is_elevated();

    let instance = unsafe { GetModuleHandleW(null()) };
    let icon = |size: i32| unsafe { LoadImageW(instance, 1 as _, IMAGE_ICON, size, size, 0) as HICON };
    let (big_icon, small_icon) = unsafe { (icon(GetSystemMetrics(SM_CXICON)), icon(GetSystemMetrics(SM_CXSMICON))) };

    let class = wide(CLASS_NAME);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: big_icon,
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
        hIconSm: small_icon,
    };
    unsafe { RegisterClassExW(&wc) };

    let taskbar = wide("TaskbarCreated");
    TASKBAR_CREATED.store(unsafe { RegisterWindowMessageW(taskbar.as_ptr()) }, Ordering::Relaxed);

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut frame = rect(0, 0, dp(400), dp(560));
    unsafe { AdjustWindowRectEx(&mut frame, style, 0, 0) };
    let title = wide(if admin { APP_NAME } else { "PC Watchdog  (not admin)" });
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            frame.right - frame.left,
            frame.bottom - frame.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    dark_title_bar(hwnd);
    unsafe {
        ChangeWindowMessageFilterEx(hwnd, TASKBAR_CREATED.load(Ordering::Relaxed), MSGFLT_ALLOW, null_mut());
        ChangeWindowMessageFilterEx(hwnd, WM_SHOW_ME, MSGFLT_ALLOW, null_mut());
        ChangeWindowMessageFilterEx(hwnd, WM_TRAY, MSGFLT_ALLOW, null_mut());
    }

    let app = App {
        hwnd,
        lock: Some(lock),
        dir,
        settings,
        never_kill,
        history,
        dog: Watchdog::new(),
        admin,
        startup_on,
        shown_tray_hint: false,
        small_icon,
        fonts: Fonts::new(),
        tab: Tab::Live,
        scroll: [0; 4],
        content_height: [0; 4],
        view_height: 0,
        expanded: None,
        add_button: rect(0, 0, 0, 0),
        hits: Vec::new(),
        clip: rect(0, 0, 0, 0),
        hover: None,
        tracking_mouse: false,
    };
    app.add_tray_icon();
    APP.with(|cell| *cell.borrow_mut() = Some(app));

    if start_hidden {
        util::release_memory();
    } else {
        show_window(hwnd);
    }
    unsafe {
        if SetCoalescableTimer(hwnd, 1, 1000, None, 100) == 0 {
            SetTimer(hwnd, 1, 1000, None);
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    APP.with(|cell| cell.borrow_mut().take());
}
