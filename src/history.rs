use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

const KEEP: usize = 300;

#[derive(Clone, Default)]
pub struct LagEvent {
    pub time: String,
    pub problem: String,
    pub program: String,
    pub action: String,
    pub details: String,
}

impl LagEvent {
    fn to_line(&self) -> String {
        let clean = |s: &str| s.replace('\r', "").replace('\n', "\\n").replace('\t', " ");
        format!(
            "{}\t{}\t{}\t{}\t{}\r\n",
            clean(&self.time),
            clean(&self.problem),
            clean(&self.program),
            clean(&self.action),
            clean(&self.details)
        )
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.splitn(5, '\t');
        Some(Self {
            time: parts.next()?.to_string(),
            problem: parts.next()?.to_string(),
            program: parts.next()?.to_string(),
            action: parts.next()?.to_string(),
            details: parts.next()?.replace("\\n", "\r\n"),
        })
    }

    pub fn short_time(&self) -> String {
        match (self.time.get(5..10), self.time.get(11..16)) {
            (Some(day), Some(clock)) => format!("{day}  {clock}"),
            _ => self.time.clone(),
        }
    }
}

pub struct History {
    path: PathBuf,
    pub events: Vec<LagEvent>,
}

impl History {
    pub fn load(path: PathBuf) -> Self {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let start = lines.len().saturating_sub(KEEP);
        let events = lines[start..]
            .iter()
            .filter_map(|l| LagEvent::from_line(l.trim_end_matches('\r')))
            .collect();
        if lines.len() > KEEP * 2 {
            let trimmed: String = lines[start..].iter().map(|l| format!("{l}\r\n")).collect();
            let _ = fs::write(&path, trimmed);
        }
        Self { path, events }
    }

    pub fn push(&mut self, event: LagEvent) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = f.write_all(event.to_line().as_bytes());
        }
        self.events.push(event);
    }

    pub fn clear(&mut self) {
        self.events.clear();
        let _ = fs::remove_file(&self.path);
    }
}
