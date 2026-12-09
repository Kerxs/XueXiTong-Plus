//! Run log: to the window (events) and to `chaoxing.log` in the data folder.
//!
//! Same rules as the Python version (api/logger.py): registered secrets (password, API keys,
//! tokens, push addresses) are replaced with `***` everywhere; the file holds DEBUG and up
//! (TRACE with CHAOXING_TRACE=1), is started anew at 10 MB, and old files are kept 30 days but
//! never more than 30 files.

use crate::event::{self, Event};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Success,
    Warning,
    Error,
    Critical,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Trace => "TRACE",
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Success => "SUCCESS",
            Level::Warning => "WARNING",
            Level::Error => "ERROR",
            Level::Critical => "CRITICAL",
        }
    }
}

pub const LOG_DAYS: u64 = 30;
pub const LOG_FILES_MAX: usize = 30;
pub const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
const PLACEHOLDERS: [&str; 6] = ["xxx", "xxxxxx", "none", "null", "true", "false"];

struct FileSink {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
    level: Level,
}

struct State {
    secrets: BTreeSet<String>,
    file: Option<FileSink>,
    console_level: Level,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    Mutex::new(State {
        secrets: BTreeSet::new(),
        file: None,
        console_level: Level::Debug,
    })
});

pub fn register_secret(value: &str) {
    let text = value.trim();
    if text.chars().count() >= 4 && !PLACEHOLDERS.contains(&text.to_lowercase().as_str()) {
        STATE.lock().secrets.insert(text.to_string());
    }
}

pub fn clear_secrets() {
    STATE.lock().secrets.clear();
}

pub fn redact(text: &str) -> String {
    let state = STATE.lock();
    redact_with(&state.secrets, text)
}

fn redact_with(secrets: &BTreeSet<String>, text: &str) -> String {
    if secrets.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let mut list: Vec<&String> = secrets.iter().collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    let mut out = text.to_string();
    for s in list {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "***");
        }
    }
    out
}

/// Start writing `chaoxing.log` in `dir` (the data folder).
pub fn init_file(dir: &Path) {
    let level = if std::env::var("CHAOXING_TRACE").as_deref() == Ok("1") {
        Level::Trace
    } else {
        Level::Debug
    };
    let mut state = STATE.lock();
    state.file = Some(FileSink {
        dir: dir.to_path_buf(),
        file: None,
        size: 0,
        level,
    });
}

pub fn close_file() {
    STATE.lock().file = None;
}

pub fn set_console_level(level: Level) {
    STATE.lock().console_level = level;
}

/// Every run log file in `dir` (chaoxing*.log).
pub fn log_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("chaoxing") && name.ends_with(".log") {
                out.push(e.path());
            }
        }
    }
    out
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

/// loguru-style retention: newest first, keep LOG_FILES_MAX, drop older than LOG_DAYS.
pub fn expire_logs(dir: &Path) {
    let mut files = log_files(dir);
    files.sort_by_key(|p| std::cmp::Reverse(modified(p)));
    let limit = SystemTime::now() - Duration::from_secs(LOG_DAYS * 86400);
    for (i, p) in files.iter().enumerate() {
        if i >= LOG_FILES_MAX || modified(p) < limit {
            let _ = fs::remove_file(p);
        }
    }
}

impl FileSink {
    fn write(&mut self, line: &str) {
        if self.file.is_none() {
            let path = self.dir.join("chaoxing.log");
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(&path) {
                self.size = f.metadata().map(|m| m.len()).unwrap_or(0);
                self.file = Some(f);
            }
        }
        let bytes = line.len() as u64 + 1;
        if self.size + bytes > ROTATE_BYTES && self.size > 0 {
            self.file = None;
            let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S_%6f");
            let _ = fs::rename(self.dir.join("chaoxing.log"), self.dir.join(format!("chaoxing.{stamp}.log")));
            expire_logs(&self.dir);
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(self.dir.join("chaoxing.log")) {
                self.file = Some(f);
                self.size = 0;
            }
        }
        if let Some(f) = self.file.as_mut() {
            if writeln!(f, "{line}").is_ok() {
                self.size += bytes;
            }
        }
    }
}

/// Markers the window turns into dashboard fields (same list as ui/output_parser.py).
const ACTIVITY_MARKERS: [(&str, &str); 7] = [
    ("开始学习课程:", "course"),
    ("正在读取课程章节:", "course"),
    ("当前章节:", "chapter"),
    ("开始任务:", "task_started"),
    ("任务完成:", "task_finished"),
    ("任务待确认:", "task_pending"),
    ("任务未完成:", "task_failed"),
];

pub fn activity_from_message(message: &str) -> Option<(String, String)> {
    for (marker, kind) in ACTIVITY_MARKERS {
        if let Some(at) = message.find(marker) {
            let mut value = message[at + marker.len()..].trim().to_string();
            if kind == "task_started" {
                if let Some(cut) = value.find(", 总时长:") {
                    value = value[..cut].trim().to_string();
                }
            }
            return Some((kind.to_string(), value));
        }
    }
    None
}

pub fn write(level: Level, source: &str, message: &str) {
    let now = chrono::Local::now();
    let (message, to_console) = {
        let mut state = STATE.lock();
        let message = redact_with(&state.secrets, message);
        if let Some(file) = state.file.as_mut() {
            if level >= file.level {
                let line = format!(
                    "{} | {:<8} | {} - {}",
                    now.format("%Y-%m-%d %H:%M:%S%.3f"),
                    level.name(),
                    source,
                    message
                );
                file.write(&line);
            }
        }
        let console = level >= state.console_level;
        (message, console)
    };
    if !to_console {
        return;
    }
    let clock = now.format("%H:%M:%S").to_string();
    let mut lines = message.lines();
    let first = lines.next().unwrap_or("").to_string();
    event::emit(Event::Log {
        level: level.name().to_string(),
        message: first.clone(),
        time: clock,
    });
    for rest in lines {
        // continuation lines keep the level (tracebacks, multi-line messages), no time
        if !rest.trim().is_empty() {
            event::emit(Event::Log {
                level: level.name().to_string(),
                message: rest.trim().to_string(),
                time: String::new(),
            });
        }
    }
    if let Some((kind, value)) = activity_from_message(&first) {
        event::emit(Event::Activity { kind, value });
    }
}

#[macro_export]
macro_rules! log_at {
    ($lvl:expr, $($arg:tt)*) => {
        $crate::log::write($lvl, concat!(module_path!(), ":", line!()), &format!($($arg)*))
    };
}
#[macro_export]
macro_rules! trace { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Trace, $($arg)*) }; }
#[macro_export]
macro_rules! debug { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Debug, $($arg)*) }; }
#[macro_export]
macro_rules! info { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Info, $($arg)*) }; }
#[macro_export]
macro_rules! success { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Success, $($arg)*) }; }
#[macro_export]
macro_rules! warn { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Warning, $($arg)*) }; }
#[macro_export]
macro_rules! error { ($($arg:tt)*) => { $crate::log_at!($crate::log::Level::Error, $($arg)*) }; }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_longest_first() {
        let mut s = BTreeSet::new();
        s.insert("abcd".to_string());
        s.insert("abcdef".to_string());
        assert_eq!(redact_with(&s, "x abcdef y abcd"), "x *** y ***");
    }

    /// Ported from tests/test_v130_stability.py: kept 30 days, never more than the cap.
    #[test]
    fn logs_are_kept_thirty_days_and_never_more_than_the_cap() {
        let dir = std::env::temp_dir().join(format!("xxtplus-logs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        let make = |name: &str, age_days: u64| {
            let p = dir.join(name);
            let f = fs::File::create(&p).unwrap();
            f.set_modified(now - Duration::from_secs(age_days * 86400)).unwrap();
            p
        };
        let old = make("chaoxing.2026-01-01.log", LOG_DAYS + 1);
        let other = make("gui.log", LOG_DAYS + 5); // not a run log: never touched
        let recent: Vec<PathBuf> = (0..LOG_FILES_MAX as u64 + 5)
            .map(|i| make(&format!("chaoxing.{i:03}.log"), i % 3))
            .collect();
        expire_logs(&dir);
        assert!(!old.exists());
        assert!(other.exists());
        assert_eq!(log_files(&dir).len(), LOG_FILES_MAX);
        // the newest ones stay: every file 0 or 1 day old (24 of them), only 2-day-old ones go
        for (i, p) in recent.iter().enumerate() {
            if i % 3 != 2 {
                assert!(p.exists(), "{p:?}");
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn activity_markers() {
        assert_eq!(
            activity_from_message("开始任务: 视频1, 总时长: 120s, 已进行: 0s"),
            Some(("task_started".into(), "视频1".into()))
        );
        assert_eq!(
            activity_from_message("当前章节: 1.1 绪论"),
            Some(("chapter".into(), "1.1 绪论".into()))
        );
        assert_eq!(activity_from_message("普通日志"), None);
    }
}
