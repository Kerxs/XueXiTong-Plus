//! Account data and run logs in the user data folder (数据与隐私, core/account.py).

use crate::config::Ini;
use std::path::{Path, PathBuf};

pub const ACCOUNT_FILES: [&str; 2] = ["cookies.txt", ".cookies.txt"];

/// Blank the account, password and cookies login in config.ini and delete cookies files.
pub fn clear_account_data(folder: &Path, config: Option<&Path>) {
    let path = config.map(Path::to_path_buf).unwrap_or_else(|| folder.join("config.ini"));
    if path.exists() {
        let mut ini = Ini::load_or_default(&path);
        if ini.has_section("common") {
            ini.set("common", "username", "");
            ini.set("common", "password", "");
            ini.set("common", "use_cookies", "false");
            let _ = ini.save(&path);
        }
    }
    for name in ACCOUNT_FILES {
        let _ = std::fs::remove_file(folder.join(name));
    }
}

pub fn log_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = crate::log::log_files(folder);
    let gui = folder.join("gui.log");
    if gui.is_file() && !found.contains(&gui) {
        found.push(gui);
    }
    found
}

pub fn log_size_text(folder: &Path) -> String {
    let total: u64 = log_files(folder).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum();
    if total < 1024 * 1024 {
        format!("{:.0} KB", total as f64 / 1024.0)
    } else {
        format!("{:.1} MB", total as f64 / 1024.0 / 1024.0)
    }
}

pub fn has_cookies(folder: &Path) -> bool {
    folder.join("cookies.txt").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clears_account() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("config.ini"),
            "[common]\nusername = a\npassword = b\nuse_cookies = true\njobs = 4\n",
        )
        .unwrap();
        std::fs::write(d.path().join("cookies.txt"), "x").unwrap();
        clear_account_data(d.path(), None);
        let ini = Ini::load_or_default(&d.path().join("config.ini"));
        assert_eq!(ini.get("common", "username"), Some(""));
        assert_eq!(ini.get("common", "use_cookies"), Some("false"));
        assert_eq!(ini.get("common", "jobs"), Some("4"));
        assert!(!has_cookies(d.path()));
        assert_eq!(log_size_text(d.path()), "0 KB");
    }
}
