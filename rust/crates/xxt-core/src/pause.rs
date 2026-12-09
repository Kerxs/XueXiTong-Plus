//! 暂停 / 继续: the window creates the flag file named by CHAOXING_PAUSE_FILE; the task waits at
//! safe points while it exists and returns the seconds waited (video time excludes them).

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const ENV: &str = "CHAOXING_PAUSE_FILE";
const POLL: Duration = Duration::from_millis(500);
static ANNOUNCED: Lazy<Mutex<bool>> = Lazy::new(|| Mutex::new(false));
static OVERRIDE: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

/// The phone passes the flag path directly instead of an environment variable.
pub fn set_flag_path(path: Option<PathBuf>) {
    *OVERRIDE.lock() = path;
}

fn flag() -> Option<PathBuf> {
    if let Some(p) = OVERRIDE.lock().clone() {
        return Some(p);
    }
    std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn is_paused() -> bool {
    flag().map(|p| p.exists()).unwrap_or(false)
}

pub fn wait_if_paused() -> f64 {
    if !is_paused() {
        return 0.0;
    }
    let started = Instant::now();
    {
        let mut a = ANNOUNCED.lock();
        if !*a {
            *a = true;
            info!("任务已暂停，点击“继续”后接着运行");
        }
    }
    while is_paused() {
        std::thread::sleep(POLL);
    }
    {
        let mut a = ANNOUNCED.lock();
        if *a {
            *a = false;
            info!("任务已继续");
        }
    }
    started.elapsed().as_secs_f64()
}

/// Sleep that still honours pause (used by cooldowns).
pub fn sleep(secs: f64) {
    let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
    while Instant::now() < end {
        let left = end - Instant::now();
        std::thread::sleep(left.min(POLL));
        if crate::stop::requested() {
            return;
        }
    }
}
