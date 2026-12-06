use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::util::{filetime, from_pwstr, wide};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resource {
    Cpu,
    Ram,
    Disk,
}

impl Resource {
    pub const ALL: [Resource; 3] = [Resource::Cpu, Resource::Ram, Resource::Disk];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Resource::Cpu => "CPU",
            Resource::Ram => "RAM",
            Resource::Disk => "Disk",
        }
    }
}

#[derive(Default, Clone)]
pub struct Metrics {
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub disk: Option<f64>,
    pub disk_name: String,
    pub disk_read: f64,
    pub disk_write: f64,
    pub net_down: f64,
    pub net_up: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
}

impl Metrics {
    pub fn get(&self, r: Resource) -> Option<f64> {
        match r {
            Resource::Cpu => self.cpu,
            Resource::Ram => self.ram,
            Resource::Disk => self.disk,
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CounterValue {
    status: u32,
    value: f64,
}

#[repr(C)]
struct CounterItem {
    name: *const u16,
    value: CounterValue,
}

const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[link(name = "pdh")]
extern "system" {
    fn PdhOpenQueryW(source: *const u16, user: usize, query: *mut isize) -> u32;
    fn PdhAddEnglishCounterW(query: isize, path: *const u16, user: usize, counter: *mut isize) -> u32;
    fn PdhCollectQueryData(query: isize) -> u32;
    fn PdhGetFormattedCounterValue(counter: isize, format: u32, kind: *mut u32, value: *mut CounterValue) -> u32;
    fn PdhGetFormattedCounterArrayW(
        counter: isize,
        format: u32,
        size: *mut u32,
        count: *mut u32,
        items: *mut CounterItem,
    ) -> u32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buffer: *mut c_void, length: u32, returned: *mut u32) -> i32;
}

pub struct SystemMonitor {
    query: isize,
    idle: isize,
    read: isize,
    write: isize,
    received: isize,
    sent: isize,
    buf: Vec<u64>,
    last_cpu: Option<(u64, u64)>,
}

impl SystemMonitor {
    pub fn new() -> Self {
        let mut m = Self {
            query: 0,
            idle: 0,
            read: 0,
            write: 0,
            received: 0,
            sent: 0,
            buf: Vec::new(),
            last_cpu: None,
        };
        if unsafe { PdhOpenQueryW(null(), 0, &mut m.query) } != 0 {
            m.query = 0;
            return m;
        }
        m.idle = m.counter("\\PhysicalDisk(*)\\% Idle Time");
        m.read = m.counter("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec");
        m.write = m.counter("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec");
        m.received = m.counter("\\Network Interface(*)\\Bytes Received/sec");
        m.sent = m.counter("\\Network Interface(*)\\Bytes Sent/sec");
        unsafe { PdhCollectQueryData(m.query) };
        m
    }

    fn counter(&self, path: &str) -> isize {
        let mut handle = 0;
        let path = wide(path);
        match unsafe { PdhAddEnglishCounterW(self.query, path.as_ptr(), 0, &mut handle) } {
            0 => handle,
            _ => 0,
        }
    }

    fn single(&self, counter: isize) -> f64 {
        if counter == 0 {
            return 0.0;
        }
        let mut v = CounterValue::default();
        let ok = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, null_mut(), &mut v) } == 0;
        if ok && v.status <= 1 {
            v.value
        } else {
            0.0
        }
    }

    fn each(&mut self, counter: isize, mut f: impl FnMut(&str, f64)) {
        if counter == 0 {
            return;
        }
        let (mut size, mut count) = (0u32, 0u32);
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut()) != PDH_MORE_DATA
            {
                return;
            }
            let words = (size as usize).div_ceil(8);
            if self.buf.len() < words {
                self.buf.resize(words, 0);
            }
            let items = self.buf.as_mut_ptr() as *mut CounterItem;
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
                return;
            }
            for item in std::slice::from_raw_parts(items, count as usize) {
                if item.value.status <= 1 {
                    f(&from_pwstr(item.name), item.value.value);
                }
            }
        }
    }

    pub fn sample(&mut self, m: &mut Metrics) {
        let mut idle: FILETIME = unsafe { zeroed() };
        let mut kernel: FILETIME = unsafe { zeroed() };
        let mut user: FILETIME = unsafe { zeroed() };
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0 {
            let idle = filetime(&idle);
            let total = filetime(&kernel) + filetime(&user);
            if let Some((last_idle, last_total)) = self.last_cpu {
                if total > last_total {
                    let busy = 1.0 - (idle - last_idle) as f64 / (total - last_total) as f64;
                    m.cpu = Some((busy * 100.0).clamp(0.0, 100.0));
                }
            }
            self.last_cpu = Some((idle, total));
        }

        let mut mem: MEMORYSTATUSEX = unsafe { zeroed() };
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
            m.ram = Some(f64::from(mem.dwMemoryLoad));
            m.ram_total_gb = mem.ullTotalPhys as f64 / GIB;
            m.ram_used_gb = (mem.ullTotalPhys - mem.ullAvailPhys) as f64 / GIB;
        }

        m.disk = None;
        m.disk_name.clear();
        if self.query == 0 || unsafe { PdhCollectQueryData(self.query) } != 0 {
            return;
        }

        let mut busiest: Option<(String, f64)> = None;
        self.each(self.idle, |name, idle| {
            if name == "_Total" {
                return;
            }
            let busy = (100.0 - idle).clamp(0.0, 100.0);
            if busiest.as_ref().map_or(true, |(_, b)| busy > *b) {
                busiest = Some((name.to_string(), busy));
            }
        });
        if let Some((name, busy)) = busiest {
            m.disk = Some(busy);
            m.disk_name = name;
        }

        m.disk_read = self.single(self.read);
        m.disk_write = self.single(self.write);
        let (mut down, mut up) = (0.0, 0.0);
        self.each(self.received, |_, v| down += v);
        self.each(self.sent, |_, v| up += v);
        m.net_down = down;
        m.net_up = up;
    }
}

#[derive(Clone)]
pub struct ProcSample {
    pub created: u64,
    pub cpu: u64,
    pub io: u64,
    pub private: usize,
    pub name: String,
}

pub type Processes = HashMap<u32, ProcSample>;

#[repr(C)]
struct UnicodeString {
    length: u16,
    capacity: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ProcessInfo {
    next_offset: u32,
    threads: u32,
    working_set_private: i64,
    hard_faults: u32,
    threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    pid: usize,
    parent_pid: usize,
    handles: u32,
    session: u32,
    key: usize,
    peak_virtual: usize,
    virtual_size: usize,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_non_paged: usize,
    quota_non_paged: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private_pages: usize,
    read_ops: i64,
    write_ops: i64,
    other_ops: i64,
    read_bytes: i64,
    write_bytes: i64,
    other_bytes: i64,
}

const _: () = assert!(size_of::<ProcessInfo>() == 0x100);

pub struct ProcScanner {
    buf: Vec<u64>,
}

impl ProcScanner {
    pub fn new() -> Self {
        Self {
            buf: vec![0; 64 * 1024],
        }
    }

    pub fn scan(&mut self, out: &mut Processes) -> bool {
        out.clear();
        let mut status = 0;
        for _ in 0..6 {
            let mut needed = 0u32;
            let bytes = (self.buf.len() * 8) as u32;
            status = unsafe { NtQuerySystemInformation(5, self.buf.as_mut_ptr().cast(), bytes, &mut needed) };
            if status as u32 == 0xC000_0004 {
                let want = (needed as usize + 65536) / 8;
                self.buf.resize(want.max(self.buf.len() * 2), 0);
                continue;
            }
            break;
        }
        if status < 0 {
            return false;
        }

        let base = self.buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            let info = unsafe { &*(base.add(offset) as *const ProcessInfo) };
            let pid = info.pid as u32;
            let name = if info.image_name.buffer.is_null() || info.image_name.length == 0 {
                if pid == 0 { "System Idle Process" } else { "System" }.to_string()
            } else {
                let chars = unsafe {
                    std::slice::from_raw_parts(info.image_name.buffer, usize::from(info.image_name.length) / 2)
                };
                String::from_utf16_lossy(chars)
            };
            out.insert(
                pid,
                ProcSample {
                    created: info.create_time as u64,
                    cpu: (info.user_time + info.kernel_time) as u64,
                    io: (info.read_bytes + info.write_bytes) as u64,
                    private: info.pagefile,
                    name,
                },
            );
            if info.next_offset == 0 {
                break;
            }
            offset += info.next_offset as usize;
        }
        true
    }
}

pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(handle);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

pub fn services_in(pid: u32) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return names;
        }
        let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            null_mut(),
            0,
            &mut needed,
            &mut count,
            &mut resume,
            null(),
        );
        let mut buf = vec![0u64; (needed as usize + 1024).div_ceil(8)];
        resume = 0;
        let ok = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_ACTIVE,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut needed,
            &mut count,
            &mut resume,
            null(),
        ) != 0;
        if ok {
            let services =
                std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
            for s in services.iter().filter(|s| s.ServiceStatusProcess.dwProcessId == pid) {
                names.push(from_pwstr(s.lpServiceName));
            }
        }
        CloseServiceHandle(scm);
    }
    names
}

pub fn kill(pid: u32, created: u64) -> Result<(), String> {
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            let err = GetLastError();
            return Err(if err == ERROR_ACCESS_DENIED {
                "access denied".into()
            } else {
                format!("error {err}")
            });
        }
        let mut times: [FILETIME; 4] = zeroed();
        let [c, e, k, u] = &mut times;
        if GetProcessTimes(handle, c, e, k, u) != 0 && filetime(c) != created {
            CloseHandle(handle);
            return Err("it already closed".into());
        }
        let ok = TerminateProcess(handle, 1) != 0;
        let err = GetLastError();
        CloseHandle(handle);
        match (ok, err) {
            (true, _) => Ok(()),
            (false, ERROR_ACCESS_DENIED) => Err("access denied (protected program)".into()),
            (false, err) => Err(format!("error {err}")),
        }
    }
}

pub fn foreground_pid() -> u32 {
    let mut pid = 0;
    unsafe {
        let hwnd = GetForegroundWindow();
        if !hwnd.is_null() {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
    }
    pid
}
