//! Network loss handling: instead of spending a chapter's retries on a dropped connection, wait
//! until the 学习通 server is reachable again, then carry on.

use crate::error::{Result, TaskError};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const PROBE_HOSTS: [(&str, u16); 2] = [("mooc1.chaoxing.com", 443), ("passport2.chaoxing.com", 443)];
static LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

type Check = Box<dyn Fn() -> bool + Send + Sync>;
static CHECK_OVERRIDE: Lazy<Mutex<Option<std::sync::Arc<Check>>>> = Lazy::new(|| Mutex::new(None));

/// Tests replace the reachability probe.
pub fn set_check(check: Option<Check>) {
    *CHECK_OVERRIDE.lock() = check.map(std::sync::Arc::new);
}

pub fn online(timeout: Duration) -> bool {
    if let Some(c) = CHECK_OVERRIDE.lock().clone() {
        return c();
    }
    for (host, port) in PROBE_HOSTS {
        let Ok(addrs) = (host, port).to_socket_addrs() else { continue };
        for addr in addrs {
            if TcpStream::connect_timeout(&addr, timeout).is_ok() {
                return true;
            }
        }
    }
    false
}

pub fn reset_connections() {
    crate::http::reset_connections();
}

/// Block until the server is reachable; returns the seconds waited (0 if it already is).
pub fn wait_for_network() -> f64 {
    wait_for_network_with(30.0)
}

pub fn wait_for_network_with(max_interval: f64) -> f64 {
    let _g = LOCK.lock();
    if online(Duration::from_secs(5)) {
        return 0.0;
    }
    warn!("网络连接中断，等待网络恢复后继续…");
    crate::telemetry::count("network.wait");
    let started = Instant::now();
    let mut last_note = started;
    let mut interval = 3.0f64;
    loop {
        crate::pause::wait_if_paused();
        if !crate::stop::sleep(interval) {
            return started.elapsed().as_secs_f64();
        }
        if online(Duration::from_secs(5)) {
            let waited = started.elapsed().as_secs_f64();
            info!("网络已恢复（中断约 {:.0} 秒），继续任务", waited);
            reset_connections();
            return waited;
        }
        if last_note.elapsed().as_secs_f64() >= 300.0 {
            last_note = Instant::now();
            warn!(
                "仍在等待网络恢复（已等待约 {:.0} 分钟）",
                (last_note - started).as_secs_f64() / 60.0
            );
        }
        interval = (interval * 1.6).min(max_interval);
    }
}

/// Call f(); on a network error wait for the network and try again (`attempts` in all).
pub fn retry<T>(what: &str, attempts: u32, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    let mut attempt = 1;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if attempt < attempts && e.is_network() => {
                warn!("{}时网络出错（{}），等网络恢复后重试（第 {} 次）", what, e.kind(), attempt);
                wait_for_network();
                if !crate::stop::sleep((2 * attempt).min(10) as f64) {
                    return Err(TaskError::RunStopped("已停止".into()));
                }
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}
