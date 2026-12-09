//! `XueXiTong-Plus-Setup-<版本>.exe` itself since 1.3.6: a small launcher with the payload appended
//! (xxt_winsetup::payload). The setup program (xxt-setup.exe, Slint) is the payload's first entry:
//! it is unpacked to a new folder in %TEMP%, run with `--payload <this exe>` and the arguments this
//! exe got (`--silent`, `--dir`, `--extract`, …), and its exit code is returned; the folder is
//! removed afterwards. Inno Setup works the same way. Inside the solid stream the setup program
//! costs well under 1 MB, as it shares its code with 学习通PLUS.exe; appended uncompressed it was
//! 12.5 MB of the setup exe.

#![windows_subsystem = "windows"]

use std::path::{Path, PathBuf};
use std::process::Command;
use xxt_winsetup as ws;

fn quiet(args: &[String]) -> bool {
    args.iter().any(|a| a == "--silent" || a == "--extract")
}

fn report(args: &[String], msg: &str) {
    eprintln!("{msg}");
    if quiet(args) {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (text, title) = (wide(msg), wide(&format!("{} 安装程序", ws::DISPLAY_NAME)));
        // SAFETY: both strings are NUL-terminated UTF-16 that live across the call
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }
}

/// A new, empty folder for the setup program.
fn work_dir() -> std::io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for i in 0..100u32 {
        let dir = base.join(format!("xxtplus-setup-{}-{stamp}-{i}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free temporary folder name"))
}

/// The setup program can still be closing when wait() returns; try for a few seconds.
fn remove(dir: &Path) {
    for _ in 0..50 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn run(args: &[String]) -> Result<i32, String> {
    let me = std::env::current_exe().map_err(|e| format!("找不到安装程序自身：{e}"))?;
    let payload = ws::payload::Payload::open(&me);
    if !payload.ok() {
        return Err("安装包内容为空或已损坏，请重新下载。".into());
    }
    let dir = work_dir().map_err(|e| format!("无法创建临时文件夹：{e}"))?;
    let exe = dir.join("xxt-setup.exe");
    let result = payload
        .extract_launcher(&exe)
        .map_err(|e| format!("{e}\n请重新下载安装程序。"))
        .and_then(|()| {
            Command::new(&exe)
                .arg("--payload")
                .arg(&me)
                .args(args)
                .status()
                .map_err(|e| format!("无法启动安装程序：{e}"))
        })
        .map(|status| status.code().unwrap_or(1));
    remove(&dir);
    result
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = run(&args).unwrap_or_else(|msg| {
        report(&args, &msg);
        1
    });
    std::process::exit(code);
}
