use std::fs;
use std::path::{Path, PathBuf};

use crate::lag::PROTECTED;
use crate::monitor::Resource;

#[derive(Clone)]
pub struct Settings {
    pub cpu_limit: i32,
    pub ram_limit: i32,
    pub disk_limit: i32,
    pub cpu_secs: i32,
    pub ram_secs: i32,
    pub disk_secs: i32,
    pub min_share: i32,
    pub cooldown: i32,
    pub auto_kill: bool,
    pub protect_foreground: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cpu_limit: 95,
            ram_limit: 95,
            disk_limit: 95,
            cpu_secs: 10,
            ram_secs: 5,
            disk_secs: 5,
            min_share: 30,
            cooldown: 15,
            auto_kill: true,
            protect_foreground: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut s = Self::default();
        let Ok(text) = fs::read_to_string(path) else {
            s.save(path);
            return s;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let Ok(v) = value.trim().parse::<i32>() else { continue };
            match key.trim() {
                "cpu_limit_percent" => s.cpu_limit = v.clamp(0, 100),
                "ram_limit_percent" => s.ram_limit = v.clamp(0, 100),
                "disk_limit_percent" => s.disk_limit = v.clamp(0, 100),
                "cpu_seconds" => s.cpu_secs = v.clamp(1, 60),
                "ram_seconds" => s.ram_secs = v.clamp(1, 60),
                "disk_seconds" => s.disk_secs = v.clamp(1, 60),
                "culprit_min_share_percent" => s.min_share = v.clamp(0, 100),
                "cooldown_seconds" => s.cooldown = v.max(0),
                "auto_kill" => s.auto_kill = v != 0,
                "protect_app_in_use" => s.protect_foreground = v != 0,
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, path: &Path) {
        let text = format!(
            "[watchdog]\r\n\
             cpu_limit_percent={}\r\n\
             ram_limit_percent={}\r\n\
             disk_limit_percent={}\r\n\
             cpu_seconds={}\r\n\
             ram_seconds={}\r\n\
             disk_seconds={}\r\n\
             culprit_min_share_percent={}\r\n\
             cooldown_seconds={}\r\n\
             auto_kill={}\r\n\
             protect_app_in_use={}\r\n",
            self.cpu_limit,
            self.ram_limit,
            self.disk_limit,
            self.cpu_secs,
            self.ram_secs,
            self.disk_secs,
            self.min_share,
            self.cooldown,
            u8::from(self.auto_kill),
            u8::from(self.protect_foreground),
        );
        let _ = fs::write(path, text);
    }

    pub fn limit(&self, r: Resource) -> i32 {
        match r {
            Resource::Cpu => self.cpu_limit,
            Resource::Ram => self.ram_limit,
            Resource::Disk => self.disk_limit,
        }
    }

    pub fn secs(&self, r: Resource) -> i32 {
        match r {
            Resource::Cpu => self.cpu_secs,
            Resource::Ram => self.ram_secs,
            Resource::Disk => self.disk_secs,
        }
    }

    pub fn nudge_limit(&mut self, r: Resource, up: bool) {
        let limit = match r {
            Resource::Cpu => &mut self.cpu_limit,
            Resource::Ram => &mut self.ram_limit,
            Resource::Disk => &mut self.disk_limit,
        };
        *limit = match (up, *limit) {
            (true, 0) => 50,
            (true, v) => (v + 5).min(100),
            (false, v) if v - 5 < 50 => 0,
            (false, v) => v - 5,
        };
    }

    pub fn nudge_secs(&mut self, r: Resource, up: bool) {
        let secs = match r {
            Resource::Cpu => &mut self.cpu_secs,
            Resource::Ram => &mut self.ram_secs,
            Resource::Disk => &mut self.disk_secs,
        };
        *secs = if up { (*secs + 1).min(60) } else { (*secs - 1).max(1) };
    }
}

pub struct NeverKill {
    path: PathBuf,
    names: Vec<String>,
}

impl NeverKill {
    pub fn load(path: PathBuf) -> Self {
        let mut list = Self {
            path,
            names: Vec::new(),
        };
        match fs::read_to_string(&list.path) {
            Ok(text) => {
                for line in text.trim_start_matches('\u{feff}').lines() {
                    let name = line.split('#').next().unwrap_or("").trim();
                    if !name.is_empty() && !list.contains(name) {
                        list.names.push(name.to_string());
                    }
                }
            }
            Err(_) => list.save(),
        }
        list
    }

    fn save(&self) {
        let mut text = String::from(
            "# Programs PC Watchdog must never kill, one exe name per line.\r\n\
             # Easiest to edit from the app: Never kill tab.\r\n\r\n",
        );
        for name in &self.names {
            text.push_str(name);
            text.push_str("\r\n");
        }
        let _ = fs::write(&self.path, text);
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    pub fn add(&mut self, name: &str) -> Result<(), String> {
        let lower = name.to_lowercase();
        if PROTECTED.contains(&lower.as_str()) {
            return Err(format!("{name} is a Windows program and is always protected."));
        }
        if self.contains(name) {
            return Err(format!("{name} is already on your list."));
        }
        self.names.push(name.to_string());
        self.names.sort_by_key(|n| n.to_lowercase());
        self.save();
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.names.len() {
            self.names.remove(index);
            self.save();
        }
    }
}
