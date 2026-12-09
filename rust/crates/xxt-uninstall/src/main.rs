//! `卸载学习通PLUS.exe` in the install folder (the Apps & features UninstallString since 1.3.0).
//! Until 1.3.6 it was a full copy of 学习通PLUS.exe that went into uninstall mode because of its
//! name; that copy doubled the size of the portable zip. Now it only starts
//! `学习通PLUS.exe --uninstall <its own arguments>` next to it (the same mode, the same window,
//! `--quiet` / `--keep-account` passed on), waits, and exits with the same code, so callers that wait
//! for the uninstaller (Apps & features, `--quiet` scripts) see no difference. The app schedules the
//! folder removal a few seconds after it exits; this process ends right after it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::Command;

/// xxt_winsetup::APP_EXE (not a dependency: it would pull the installer code into this small exe;
/// a test checks they match).
const APP_EXE: &str = "学习通PLUS.exe";

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else {
        return 1;
    };
    let app = dir.join(APP_EXE);
    let mut cmd = Command::new(&app);
    cmd.arg("--uninstall").args(std::env::args_os().skip(1));
    // not inside the folder that is about to be removed
    if let Some(parent) = dir.parent() {
        cmd.current_dir(parent);
    }
    match cmd.status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            if !std::env::args().any(|a| a == "--quiet") {
                message(&format!("找不到 {APP_EXE}，无法卸载：{e}\n\n安装目录：{}", dir.display()));
            }
            1
        }
    }
}

#[cfg(windows)]
fn message(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (w(text), w("卸载学习通 PLUS"));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
fn message(text: &str) {
    eprintln!("{text}");
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_name_matches_winsetup() {
        assert_eq!(super::APP_EXE, xxt_winsetup::APP_EXE);
    }
}
