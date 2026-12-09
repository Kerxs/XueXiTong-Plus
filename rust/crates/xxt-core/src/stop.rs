//! Cooperative stop for in-process runs (the phone runs the task inside the app process and
//! cannot kill a thread; the desktop worker is a process and just exits).

use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

pub fn request() {
    STOP.store(true, Ordering::SeqCst);
}

pub fn reset() {
    STOP.store(false, Ordering::SeqCst);
}

pub fn requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Sleep in small steps; returns false if a stop was requested meanwhile.
pub fn sleep(secs: f64) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs_f64(secs.max(0.0));
    loop {
        if requested() {
            return false;
        }
        let now = std::time::Instant::now();
        if now >= end {
            return true;
        }
        std::thread::sleep((end - now).min(std::time::Duration::from_millis(200)));
    }
}
