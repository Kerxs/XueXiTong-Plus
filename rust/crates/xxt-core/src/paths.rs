//! Where the task keeps its files. The Python worker chdir'ed into the data directory and used
//! relative names (config.ini, cookies.txt, cache.json, chaoxing.log …); the Rust core keeps an
//! explicit data directory instead (set by the worker / the phone bridge, default: current dir).

use once_cell::sync::Lazy;
use parking_lot::RwLock;
use std::path::PathBuf;

static DATA_DIR: Lazy<RwLock<PathBuf>> = Lazy::new(|| RwLock::new(PathBuf::from(".")));

pub fn set_data_dir(dir: impl Into<PathBuf>) {
    *DATA_DIR.write() = dir.into();
}

pub fn data_dir() -> PathBuf {
    DATA_DIR.read().clone()
}

pub fn file(name: &str) -> PathBuf {
    data_dir().join(name)
}

pub fn config_path() -> PathBuf {
    file("config.ini")
}

pub fn cookies_path() -> PathBuf {
    file("cookies.txt")
}

/// %APPDATA%\ChaoxingDesktop on Windows (what the desktop app and worker use).
pub fn default_windows_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("ChaoxingDesktop")
}
