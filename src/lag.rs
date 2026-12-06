use std::collections::{HashMap, HashSet, VecDeque};

use windows_sys::Win32::System::SystemInformation::GetTickCount64;

use crate::history::LagEvent;
use crate::monitor::{self, Metrics, ProcScanner, Processes, Resource, SystemMonitor};
use crate::settings::{NeverKill, Settings};
use crate::util::{timestamp, windows_dir};

pub const GRAPH_LEN: usize = 90;

pub const PROTECTED: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "secure system",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "conhost.exe",
    "taskmgr.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "mpdefendercoreservice.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "searchindexer.exe",
    "runtimebroker.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "wudfhost.exe",
];

const SERVICE_HINTS: &[(&str, &str)] = &[
    ("wuauserv", "Windows Update is downloading or installing updates"),
    ("usosvc", "Windows Update is downloading or installing updates"),
    ("bits", "Background downloads (usually Windows Update)"),
    (
        "dosvc",
        "Delivery Optimization - Windows sharing updates with other PCs",
    ),
    ("sysmain", "SysMain (Superfetch) preloading apps into RAM"),
    ("wsearch", "Windows Search indexing your files"),
    ("diagtrack", "Windows telemetry / diagnostics"),
    ("windefend", "Windows Defender antivirus"),
];

const PROGRAM_HINTS: &[(&str, &str)] = &[
    ("msmpeng.exe", "Windows Defender antivirus is scanning files"),
    ("mpdefendercoreservice.exe", "Windows Defender antivirus"),
    ("searchindexer.exe", "Windows Search is indexing your files"),
    ("searchprotocolhost.exe", "Windows Search is indexing your files"),
    ("searchfilterhost.exe", "Windows Search is indexing your files"),
    ("tiworker.exe", "Windows Update is installing updates"),
    ("trustedinstaller.exe", "Windows Update is installing updates"),
    ("compattelrunner.exe", "Windows compatibility / telemetry scan"),
    ("mrt.exe", "Microsoft Malicious Software Removal Tool scan"),
    (
        "system",
        "Windows kernel or a driver (often paging because RAM is full)",
    ),
    (
        "memory compression",
        "RAM is nearly full and Windows is compressing memory",
    ),
    ("onedrive.exe", "OneDrive is syncing files"),
    ("steam.exe", "Steam is downloading, updating or verifying a game"),
    ("steamservice.exe", "Steam is installing or updating a game"),
    (
        "epicgameslauncher.exe",
        "Epic Games Launcher is downloading or verifying",
    ),
    ("dwm.exe", "Desktop Window Manager (draws the screen)"),
    ("audiodg.exe", "Windows audio engine (often an audio effect or driver)"),
    ("wmiprvse.exe", "WMI - some program is asking Windows for system info"),
    ("chrome.exe", "Google Chrome (a tab or extension)"),
    ("msedge.exe", "Microsoft Edge (a tab or extension)"),
    ("firefox.exe", "Firefox (a tab or extension)"),
    ("discord.exe", "Discord"),
];

fn hint(name: &str, services: &[String]) -> Option<&'static str> {
    let services: Vec<String> = services.iter().map(|s| s.to_lowercase()).collect();
    SERVICE_HINTS
        .iter()
        .find(|(svc, _)| services.iter().any(|s| s == svc))
        .or_else(|| PROGRAM_HINTS.iter().find(|(prog, _)| *prog == name))
        .map(|(_, text)| *text)
}

fn protection(pid: u32, name: &str, path: Option<&str>, never_kill: &NeverKill) -> Option<&'static str> {
    if pid <= 4 || PROTECTED.contains(&name) {
        return Some("Windows process");
    }
    if pid == std::process::id() {
        return Some("it's PC Watchdog");
    }
    if never_kill.contains(name) {
        return Some("on your never-kill list");
    }
    match path {
        None => Some("can't access it (needs admin)"),
        Some(p) if p.to_lowercase().starts_with(&windows_dir()) => Some("Windows process"),
        Some(_) => None,
    }
}

#[derive(Default)]
struct Pressure {
    secs: u32,
    peak: f64,
    wall_ms: f64,
    disk_name: String,
    usage: HashMap<u32, f64>,
}

#[derive(Default, Clone)]
pub struct Top {
    pub name: String,
    pub value: String,
}

pub struct Watchdog {
    system: SystemMonitor,
    scanner: ProcScanner,
    pub metrics: Metrics,
    pub graphs: [VecDeque<f32>; 3],
    pub busiest: Option<[Top; 3]>,
    pub cores: usize,
    prev: Processes,
    cur: Processes,
    have_prev: bool,
    last_tick: u64,
    cooldown_until: u64,
    pressure: [Pressure; 3],
}

impl Watchdog {
    pub fn new() -> Self {
        let mut dog = Self {
            system: SystemMonitor::new(),
            scanner: ProcScanner::new(),
            metrics: Metrics::default(),
            graphs: Default::default(),
            busiest: None,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            prev: HashMap::new(),
            cur: HashMap::new(),
            have_prev: false,
            last_tick: unsafe { GetTickCount64() },
            cooldown_until: 0,
            pressure: Default::default(),
        };
        dog.system.sample(&mut dog.metrics);
        dog
    }

    pub fn cooling_down(&self) -> bool {
        let now = unsafe { GetTickCount64() };
        now < self.cooldown_until
    }

    fn cpu_percent(&self, ticks: f64, ms: f64) -> f64 {
        ticks / (ms * 1e4 * self.cores as f64).max(1.0) * 100.0
    }

    pub fn tick(&mut self, visible: bool, settings: &Settings, never_kill: &NeverKill) -> Vec<LagEvent> {
        let now = unsafe { GetTickCount64() };
        self.system.sample(&mut self.metrics);
        for r in Resource::ALL {
            let graph = &mut self.graphs[r.index()];
            graph.push_back(self.metrics.get(r).unwrap_or(0.0) as f32);
            if graph.len() > GRAPH_LEN {
                graph.pop_front();
            }
        }

        let near_limit = Resource::ALL.into_iter().any(|r| {
            let limit = settings.limit(r);
            limit > 0 && self.metrics.get(r).is_some_and(|v| v >= f64::from(limit - 15))
        });
        let scanned = (visible || near_limit) && self.scanner.scan(&mut self.cur);
        let have_deltas = scanned && self.have_prev;
        let elapsed = (now - self.last_tick) as f64;
        let cooling = now < self.cooldown_until;

        let mut hot = [false; 3];
        for r in Resource::ALL {
            let value = self.metrics.get(r);
            let limit = settings.limit(r);
            let is_hot = !cooling && limit > 0 && value.is_some_and(|v| v >= f64::from(limit));
            hot[r.index()] = is_hot;
            let p = &mut self.pressure[r.index()];
            if !is_hot {
                *p = Pressure::default();
                continue;
            }
            p.secs += 1;
            let v = value.unwrap_or(0.0);
            if v >= p.peak {
                p.peak = v;
                if r == Resource::Disk {
                    p.disk_name = self.metrics.disk_name.clone();
                }
            }
            if have_deltas && r != Resource::Ram {
                p.wall_ms += elapsed;
            }
        }

        let (mut top_cpu, mut top_io, mut top_ram) = ((0u32, 0.0), (0u32, 0.0), (0u32, 0.0));
        if have_deltas {
            for (&pid, s) in &self.cur {
                if pid > 4 && s.private as f64 > top_ram.1 {
                    top_ram = (pid, s.private as f64);
                }
                let Some(old) = self.prev.get(&pid).filter(|o| pid != 0 && o.created == s.created) else {
                    continue;
                };
                let cpu = s.cpu.saturating_sub(old.cpu) as f64;
                let io = s.io.saturating_sub(old.io) as f64;
                if hot[Resource::Cpu.index()] && cpu > 0.0 {
                    *self.pressure[Resource::Cpu.index()].usage.entry(pid).or_default() += cpu;
                }
                if hot[Resource::Disk.index()] && io > 0.0 {
                    *self.pressure[Resource::Disk.index()].usage.entry(pid).or_default() += io;
                }
                if cpu > top_cpu.1 {
                    top_cpu = (pid, cpu);
                }
                if io > top_io.1 {
                    top_io = (pid, io);
                }
            }
        }

        if visible {
            self.busiest = (have_deltas && elapsed > 0.0).then(|| {
                let name = |pid: u32| self.cur.get(&pid).map(|s| s.name.clone()).unwrap_or_default();
                [
                    Top {
                        name: name(top_cpu.0),
                        value: format!("{:.0}%", self.cpu_percent(top_cpu.1, elapsed)),
                    },
                    Top {
                        name: name(top_io.0),
                        value: format!("{:.1} MB/s", top_io.1 / (elapsed / 1000.0) / 1048576.0),
                    },
                    Top {
                        name: name(top_ram.0),
                        value: format!("{:.1} GB", top_ram.1 / 1073741824.0),
                    },
                ]
            });
        }

        let events: Vec<LagEvent> = Resource::ALL
            .into_iter()
            .filter(|&r| self.pressure[r.index()].secs >= settings.secs(r) as u32)
            .map(|r| self.respond(r, settings, never_kill))
            .collect();
        if !events.is_empty() {
            self.pressure = Default::default();
            self.cooldown_until = now + settings.cooldown as u64 * 1000;
        }

        if scanned {
            std::mem::swap(&mut self.prev, &mut self.cur);
            self.have_prev = true;
        } else {
            self.prev.clear();
            self.have_prev = false;
        }
        self.last_tick = now;
        events
    }

    fn amount(&self, r: Resource, value: f64, wall_ms: f64) -> String {
        match r {
            Resource::Disk => format!(
                "{:.1} MB/s of disk/file I/O",
                value / (wall_ms / 1000.0).max(1.0) / 1048576.0
            ),
            Resource::Cpu => format!("{:.0}% of your CPU", self.cpu_percent(value, wall_ms)),
            Resource::Ram => format!("{:.0} MB of RAM", value / 1048576.0),
        }
    }

    fn respond(&self, r: Resource, settings: &Settings, never_kill: &NeverKill) -> LagEvent {
        let p = &self.pressure[r.index()];
        let mut ranked: Vec<(u32, f64)> = match r {
            Resource::Ram => self
                .cur
                .iter()
                .filter(|(&pid, s)| pid > 4 && s.private > 0)
                .map(|(&pid, s)| (pid, s.private as f64))
                .collect(),
            _ => p
                .usage
                .iter()
                .filter(|(pid, v)| **pid != 0 && **v > 0.0 && self.cur.contains_key(pid))
                .map(|(&pid, &v)| (pid, v))
                .collect(),
        };
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = ranked.iter().map(|x| x.1).sum();

        let secs = settings.secs(r);
        let mut details = match r {
            Resource::Disk => format!(
                "Your disk ({}) was {:.0}% busy for {}+ seconds.",
                p.disk_name, p.peak, secs
            ),
            Resource::Cpu => format!("Your CPU was {:.0}% busy for {}+ seconds.", p.peak, secs),
            Resource::Ram => format!("Your RAM was {:.0}% full for {}+ seconds.", p.peak, secs),
        };
        let mut event = LagEvent {
            time: timestamp(),
            problem: format!("{} {:.0}%", r.label(), p.peak),
            ..Default::default()
        };

        let Some(&(pid, used)) = ranked.first().filter(|_| total > 0.0) else {
            event.program = "(unknown)".into();
            event.action = "Not killed - no clear culprit".into();
            details.push_str("\r\nNo single program stood out (could be a driver, hardware, or a very short spike).");
            event.details = details;
            return event;
        };

        let proc = &self.cur[&pid];
        let share = (used / total).min(1.0);
        let path = monitor::process_path(pid);
        let name = proc.name.to_lowercase();
        let services = if name == "svchost.exe" {
            monitor::services_in(pid)
        } else {
            Vec::new()
        };

        event.program = proc.name.clone();
        if !services.is_empty() {
            event.program = format!("{} [{}]", proc.name, services.join(", "));
        }

        details += &format!(
            "\r\n\r\nCause: {} - {} ({:.0}% of the total load).",
            proc.name,
            self.amount(r, used, p.wall_ms),
            share * 100.0
        );
        if let Some(h) = hint(&name, &services) {
            details += &format!("\r\nWhat it is: {h}.");
        }
        if !services.is_empty() {
            details += &format!("\r\nWindows services inside it: {}", services.join(", "));
        }
        details += &format!("\r\nFile: {}", path.as_deref().unwrap_or("(unknown - access denied)"));
        details += &format!("\r\nPID: {pid}");
        let others: Vec<String> = ranked
            .iter()
            .skip(1)
            .take(3)
            .map(|&(pid, v)| format!("{} ({})", self.cur[&pid].name, self.amount(r, v, p.wall_ms)))
            .collect();
        if !others.is_empty() {
            details += &format!("\r\nAlso busy: {}", others.join(", "));
        }
        match (r, self.metrics.ram) {
            (Resource::Disk, Some(ram)) if ram >= 90.0 => {
                details += &format!(
                    "\r\nNote: RAM was {ram:.0}% full, so Windows was probably swapping memory to the disk. \
                     Closing programs (or more RAM) fixes this kind of disk lag."
                );
            }
            (Resource::Ram, _) => details += "\r\nTip: browsers with many tabs and games are the usual RAM hogs.",
            _ => {}
        }

        event.action = if share * 100.0 < f64::from(settings.min_share) {
            "Not killed - load spread over many programs".into()
        } else if let Some(reason) = protection(pid, &name, path.as_deref(), never_kill) {
            format!("Not killed - {reason}")
        } else if settings.protect_foreground && pid == monitor::foreground_pid() {
            "Not killed - it's the app you're using".into()
        } else if !settings.auto_kill {
            "Not killed - auto-kill is off".into()
        } else {
            match monitor::kill(pid, proc.created) {
                Ok(()) => "Killed".into(),
                Err(e) => format!("Kill failed - {e}"),
            }
        };
        details += &format!("\r\n\r\nResult: {}.", event.action);
        event.details = details;
        event
    }

    pub fn killable_programs(&mut self, never_kill: &NeverKill) -> Vec<String> {
        let mut procs = Processes::new();
        if !self.scanner.scan(&mut procs) {
            return Vec::new();
        }
        let windows = windows_dir();
        let me = std::process::id();
        let mut seen = HashSet::new();
        let mut names: Vec<String> = procs
            .iter()
            .filter(|(&pid, _)| pid > 4 && pid != me)
            .filter(|(_, p)| {
                let lower = p.name.to_lowercase();
                !PROTECTED.contains(&lower.as_str()) && !never_kill.contains(&p.name) && seen.insert(lower)
            })
            .filter(|(&pid, _)| {
                monitor::process_path(pid).is_some_and(|path| !path.to_lowercase().starts_with(&windows))
            })
            .map(|(_, p)| p.name.clone())
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }
}
