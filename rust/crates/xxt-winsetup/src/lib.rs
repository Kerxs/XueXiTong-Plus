//! Windows install bookkeeping shared by the setup program and the uninstaller (ui/winsetup.py).
//!
//! Per-user install: files under %LOCALAPPDATA%\Programs\学习通PLUS, an entry in
//! HKCU\...\Uninstall, and .lnk shortcuts on the desktop / Start menu. Names and places are the
//! same as 1.3.5, so a new setup program upgrades an old install in place and the old uninstall
//! entry is simply rewritten.

pub mod payload;
pub mod reg;
pub mod webview2;

use std::path::{Path, PathBuf};
use std::process::Command;

/// Identity: install folder, shortcut files, exe — do not change.
pub const APP_NAME: &str = "学习通PLUS";
/// What users see (window titles, Apps & features, …).
pub const DISPLAY_NAME: &str = "学习通 PLUS";
pub const APP_EXE: &str = "学习通PLUS.exe";
/// The task process of older versions (1.3.6 runs it as APP_EXE `--worker`): still looked for
/// as a running copy, and removed when upgrading in place.
pub const WORKER_EXE: &str = "chaoxing-worker.exe";
/// The uninstaller in the install folder: the small xxt-uninstall launcher (a copy of APP_EXE
/// before 1.3.6), which runs `学习通PLUS.exe --uninstall`.
pub const UNINSTALL_EXE: &str = "卸载学习通PLUS.exe";
pub const PUBLISHER: &str = "学习通PLUS";
const UNINSTALL_KEY_NAME: &str = "XueXiTongPlus";
/// Written into every install folder; the uninstaller refuses to delete a folder without it.
pub const MARKER: &str = ".xxtplus-install";
/// 1.3.5 and older (PyInstaller): removed when upgrading in place.
pub const OLD_INTERNAL: &str = "_internal";

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const DETACHED_PROCESS: u32 = 0x0000_0008;

/// `Software\...\Uninstall\XueXiTongPlus`; tests point it elsewhere with XXTPLUS_UNINSTALL_KEY
/// (a plain name, never a path) so they do not touch a real install.
pub fn uninstall_key() -> String {
    let name = std::env::var("XXTPLUS_UNINSTALL_KEY")
        .ok()
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or_else(|| UNINSTALL_KEY_NAME.into());
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}")
}

fn env_dir(name: &str, fallback: &[&str]) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_else(|| {
        let mut p = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        for part in fallback {
            p.push(part);
        }
        p
    })
}

pub fn default_install_dir() -> PathBuf {
    env_dir("LOCALAPPDATA", &["AppData", "Local"]).join("Programs").join(APP_NAME)
}

pub fn data_dir() -> PathBuf {
    env_dir("APPDATA", &["AppData", "Roaming"]).join("ChaoxingDesktop")
}

pub fn desktop_shortcut() -> PathBuf {
    env_dir("USERPROFILE", &[]).join("Desktop").join(format!("{APP_NAME}.lnk"))
}

pub fn start_menu_shortcut() -> PathBuf {
    env_dir("APPDATA", &["AppData", "Roaming"])
        .join(r"Microsoft\Windows\Start Menu\Programs")
        .join(format!("{APP_NAME}.lnk"))
}

/// Full path of one of Windows' own programs. Started by bare name, Windows looks in the folder of
/// the running exe first — for the setup program that is the Downloads folder.
pub fn system_exe(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let sys = root.join("System32");
    match name {
        "powershell" => sys.join(r"WindowsPowerShell\v1.0\powershell.exe"),
        "cmd" => sys.join("cmd.exe"),
        "tasklist" => sys.join("tasklist.exe"),
        "netstat" => sys.join("NETSTAT.EXE"),
        "ping" => sys.join("PING.EXE"),
        other => sys.join(other),
    }
}

fn hide(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Run a PowerShell snippet without a console window (UTF-16 encoded: no quoting issues).
pub fn powershell(script: &str) -> std::io::Result<String> {
    use base64::Engine;
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let out = hide(Command::new(system_exe("powershell")).args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encoded,
    ]))
    .output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn ps_quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "''"))
}

pub fn create_shortcut(link: &Path, target: &Path) -> std::io::Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let dir = target.parent().unwrap_or(target);
    powershell(&format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut({});$s.TargetPath = {};$s.WorkingDirectory = {};$s.IconLocation = {};$s.Description = {};$s.Save()",
        ps_quote(&link.to_string_lossy()),
        ps_quote(&target.to_string_lossy()),
        ps_quote(&dir.to_string_lossy()),
        ps_quote(&format!("{},0", target.display())),
        ps_quote(DISPLAY_NAME),
    ))
    .map(|_| ())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub version: String,
    pub location: String,
}

/// The existing install (from its Apps & features entry), if any.
pub fn read_installed() -> Option<Installed> {
    let key = uninstall_key();
    Some(Installed {
        version: reg::get_str(reg::Root::User, &key, "DisplayVersion")?,
        location: reg::get_str(reg::Root::User, &key, "InstallLocation")?,
    })
}

/// True when this process is the uninstaller copy (卸载学习通PLUS.exe).
pub fn launched_as_uninstaller(exe: &Path) -> bool {
    exe.file_name()
        .is_some_and(|n| n.to_string_lossy().to_lowercase() == UNINSTALL_EXE.to_lowercase())
}

/// (UninstallString, QuietUninstallString): the uninstaller in the folder, else the app exe.
pub fn uninstall_commands(dir: &Path) -> (String, String) {
    let u = dir.join(UNINSTALL_EXE);
    if u.exists() {
        return (format!("\"{}\"", u.display()), format!("\"{}\" --quiet", u.display()));
    }
    let exe = dir.join(APP_EXE);
    (
        format!("\"{}\" --uninstall", exe.display()),
        format!("\"{}\" --uninstall --quiet", exe.display()),
    )
}

pub fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(_) => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                Err(_) => {}
            }
        }
    }
    total
}

pub fn register(dir: &Path, version: &str, size: u64) -> std::io::Result<()> {
    let key = uninstall_key();
    let exe = dir.join(APP_EXE);
    let (uninstall, quiet) = uninstall_commands(dir);
    let values = [
        ("DisplayName", DISPLAY_NAME.to_string()),
        ("DisplayVersion", version.to_string()),
        ("Publisher", PUBLISHER.to_string()),
        ("DisplayIcon", format!("\"{}\",0", exe.display())),
        ("InstallLocation", dir.display().to_string()),
        ("UninstallString", uninstall),
        ("QuietUninstallString", quiet),
        ("Comments", "基于开源项目 Samueli924/chaoxing，遵循 GPL-3.0 协议".to_string()),
    ];
    for (name, value) in values {
        reg::set_str(&key, name, &value)?;
    }
    reg::set_dword(&key, "EstimatedSize", (size / 1024).max(1) as u32)?;
    reg::set_dword(&key, "NoModify", 1)?;
    reg::set_dword(&key, "NoRepair", 1)?;
    Ok(())
}

pub fn unregister() {
    reg::delete_tree(&uninstall_key());
}

fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(&b.to_string_lossy())
}

/// Write the 应用和功能 entry again if an installed copy lost it, or it points elsewhere / is old.
/// Only for folders the installer created (MARKER). Returns true when it was written.
pub fn ensure_registered(dir: &Path, version: &str) -> bool {
    if !dir.join(MARKER).exists() {
        return false;
    }
    let current = uninstall_commands(dir).0;
    let up_to_date = read_installed().is_some_and(|i| same_path(&i.location, dir) && i.version == version)
        && reg::get_str(reg::Root::User, &uninstall_key(), "UninstallString").as_deref() == Some(current.as_str());
    if up_to_date {
        return false;
    }
    register(dir, version, folder_size(dir)).is_ok()
}

/// Names of 学习通PLUS processes started from `dir` that are running (other than this one).
///
/// Only processes from the install folder hold its files: another copy elsewhere (a second
/// install, a portable zip) must not block installing or uninstalling this one. A process whose
/// path cannot be read (another user's, elevated) is counted, to stay on the safe side.
pub fn running_app_processes(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let me = std::process::id();
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            if e.th32ProcessID != me
                && [APP_EXE, WORKER_EXE].iter().any(|n| n.to_lowercase() == name.to_lowercase())
                && process_path(e.th32ProcessID).is_none_or(|p| p.parent().is_some_and(|d| same_path(&d.to_string_lossy(), dir)))
            {
                found.push(name);
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    #[cfg(not(windows))]
    let _ = dir;
    found
}

#[cfg(windows)]
fn process_path(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
    }
}

/// Delete `dir` a moment after this process exits (it holds the running exe).
pub fn schedule_folder_removal(dir: &Path) {
    let s = dir.display().to_string();
    // cmd would expand %, and a folder name cannot contain a quote: leave such folders behind
    if s.contains('%') || s.contains('"') {
        return;
    }
    let line = format!(
        "/d /c \"\"{}\" 127.0.0.1 -n 3 >nul & rmdir /s /q \"{}\"\"",
        system_exe("ping").display(),
        s
    );
    let mut cmd = Command::new(system_exe("cmd"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.raw_arg(&line).creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    if let Some(parent) = dir.parent() {
        cmd.current_dir(parent);
    }
    let _ = cmd.spawn();
}

/// Remove what an older version left that the new one does not have (1.3.5: the PyInstaller
/// `_internal` folder with Qt and Python; up to 1.3.6's size work: chaoxing-worker.exe, now
/// 学习通PLUS.exe itself).
///
/// An old version that started the installer from its in-app update may still be exiting, and
/// antivirus or the search indexer may hold a file for a moment: Windows then refuses the delete
/// ("拒绝访问。(os error 5)", seen updating 1.3.2). So each file is retried for up to `patience`, a
/// read-only file loses its attribute first, and whatever still cannot be removed is moved aside
/// (`_internal.old-<n>`) or, failing that, left for the new app to remove on its next start
/// ([`remove_leftovers`]). The new version does not use these files, so they never fail the install.
/// Returns false when something was left behind.
pub fn remove_old_files(dir: &Path, patience: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + patience;
    let mut clean = true;
    let internal = dir.join(OLD_INTERNAL);
    if internal.exists() && remove_tree(&internal, deadline).is_err() {
        // a folder whose files are only held open (not loaded) can still be renamed
        let aside = (1..100).map(|n| dir.join(format!("{OLD_INTERNAL}.old-{n}"))).find(|p| !p.exists());
        if !aside.is_some_and(|a| std::fs::rename(&internal, a).is_ok()) {
            clean = false;
        }
    }
    let worker = dir.join(WORKER_EXE);
    if worker.is_file() && remove_with_retry(&worker, deadline).is_err() {
        clean = false;
    }
    clean
}

/// What [`remove_old_files`] could not remove at install time (`_internal`, `_internal.old-<n>`,
/// chaoxing-worker.exe), removed by the new app in the background; errors are ignored (next start).
pub fn remove_leftovers(dir: &Path) {
    if !dir.join(MARKER).exists() {
        return;
    }
    let deadline = std::time::Instant::now();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == OLD_INTERNAL || name.starts_with(&format!("{OLD_INTERNAL}.old-")) {
                let _ = remove_tree(&e.path(), deadline);
            }
        }
    }
    let worker = dir.join(WORKER_EXE);
    if worker.is_file() {
        let _ = remove_with_retry(&worker, deadline);
    }
}

fn remove_tree(path: &Path, deadline: std::time::Instant) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        let mut first_err = None;
        for e in std::fs::read_dir(path)? {
            if let Err(err) = e.and_then(|e| remove_tree(&e.path(), deadline)) {
                first_err.get_or_insert(err);
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }
    remove_with_retry(path, deadline)
}

fn remove_with_retry(path: &Path, deadline: std::time::Instant) -> std::io::Result<()> {
    loop {
        let r = match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => std::fs::remove_dir(path),
            Ok(m) => {
                if m.permissions().readonly() {
                    let mut p = m.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    p.set_readonly(false);
                    let _ = std::fs::set_permissions(path, p);
                }
                std::fs::remove_file(path)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => Err(e),
        };
        match r {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if std::time::Instant::now() >= deadline => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(250)),
        }
    }
}

/// Wait up to `patience` for the app's processes to end (an old version that started the installer
/// from its in-app update is still closing). Returns the names still running.
pub fn wait_for_app_exit(dir: &Path, patience: std::time::Duration) -> Vec<String> {
    let deadline = std::time::Instant::now() + patience;
    loop {
        let running = running_app_processes(dir);
        if running.is_empty() || std::time::Instant::now() >= deadline {
            return running;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// Free space on the drive that would hold `dir`, as "12.3 GB 可用".
pub fn free_space_text(dir: &Path) -> String {
    let mut probe = dir.to_path_buf();
    while !probe.exists() {
        match probe.parent() {
            Some(p) => probe = p.to_path_buf(),
            None => return String::new(),
        }
    }
    #[cfg(windows)]
    unsafe {
        let w: Vec<u16> = probe.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        let mut free = 0u64;
        if windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
            != 0
        {
            return format!("{:.1} GB 可用", free as f64 / 1024f64.powi(3));
        }
    }
    String::new()
}

/// A picked folder: append the app folder name if it is missing.
pub fn normalize_dir(value: &str) -> String {
    let v = value.trim().trim_matches('"');
    if v.is_empty() {
        return String::new();
    }
    let p = PathBuf::from(v);
    if p.file_name().is_some_and(|n| n == APP_NAME) {
        return p.display().to_string();
    }
    p.join(APP_NAME).display().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn upgrade_removes_old_task_process_and_internal() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(super::OLD_INTERNAL).join("x")).unwrap();
        std::fs::write(d.path().join(super::WORKER_EXE), b"old").unwrap();
        std::fs::write(d.path().join(super::APP_EXE), b"new").unwrap();
        assert!(super::remove_old_files(d.path(), std::time::Duration::ZERO));
        assert!(!d.path().join(super::OLD_INTERNAL).exists());
        assert!(!d.path().join(super::WORKER_EXE).exists());
        assert!(d.path().join(super::APP_EXE).exists());
        // nothing to remove is fine
        assert!(super::remove_old_files(d.path(), std::time::Duration::ZERO));
    }

    /// Updating 1.3.2 failed with "无法移除旧版本文件：拒绝访问。(os error 5)": read-only files are
    /// removed, a file held open only for a moment is retried, and one that stays locked is moved
    /// aside or left behind without failing the install; the new app removes it later.
    #[test]
    fn locked_or_read_only_old_files_do_not_fail_the_upgrade() {
        use std::time::Duration;
        let d = tempfile::tempdir().unwrap();
        let internal = d.path().join(super::OLD_INTERNAL);
        std::fs::create_dir_all(internal.join("PySide6")).unwrap();
        let ro = internal.join("PySide6").join("Qt6Core.dll");
        std::fs::write(&ro, b"old").unwrap();
        let mut p = std::fs::metadata(&ro).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&ro, p).unwrap();
        assert!(super::remove_old_files(d.path(), Duration::ZERO));
        assert!(!internal.exists(), "read-only files are removed too");

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // held without FILE_SHARE_DELETE for 600 ms (antivirus, an exiting process)
            std::fs::create_dir_all(&internal).unwrap();
            let f = internal.join("python313.dll");
            std::fs::write(&f, b"old").unwrap();
            let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&f).unwrap();
            let release = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                drop(held);
            });
            assert!(super::remove_old_files(d.path(), Duration::from_secs(5)));
            release.join().unwrap();
            assert!(!internal.exists(), "retried until the file was free");

            // held for good: the install goes on, the folder is left (or moved aside) for later
            std::fs::create_dir_all(&internal).unwrap();
            std::fs::write(&f, b"old").unwrap();
            std::fs::write(d.path().join(super::MARKER), b"1.3.6").unwrap();
            let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&f).unwrap();
            let _ = super::remove_old_files(d.path(), Duration::from_millis(300));
            assert!(d.path().join(super::MARKER).exists());
            drop(held);
            super::remove_leftovers(d.path());
            let left: Vec<_> = std::fs::read_dir(d.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(super::OLD_INTERNAL))
                .collect();
            assert!(left.is_empty(), "the new app removes what was left: {left:?}");
        }
    }

    use super::*;

    #[test]
    fn names_and_commands() {
        assert!(launched_as_uninstaller(Path::new(r"C:\x\卸载学习通PLUS.exe")));
        assert!(!launched_as_uninstaller(Path::new(r"C:\x\学习通PLUS.exe")));
        let d = tempfile::tempdir().unwrap();
        let (u, q) = uninstall_commands(d.path());
        assert!(u.ends_with("学习通PLUS.exe\" --uninstall") && q.ends_with("--uninstall --quiet"));
        std::fs::write(d.path().join(UNINSTALL_EXE), b"").unwrap();
        let (u, q) = uninstall_commands(d.path());
        assert!(u.ends_with("卸载学习通PLUS.exe\"") && q.ends_with("\" --quiet"));
        assert_eq!(normalize_dir(r"D:\Apps"), format!(r"D:\Apps\{APP_NAME}"));
        assert_eq!(normalize_dir(r"D:\Apps\学习通PLUS"), r"D:\Apps\学习通PLUS");
        assert!(same_path(r"C:\A\b\", Path::new(r"c:\a\B")));
    }

    /// A copy running from another folder (the user's own install, a portable zip) does not
    /// block installing into this one; one running from this folder does.
    #[cfg(windows)]
    #[test]
    fn only_processes_from_the_install_folder_count() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        // any small console program, copied under the app's name
        let src = system_exe("ping");
        std::fs::copy(&src, d.path().join(APP_EXE)).unwrap();
        std::fs::copy(&src, other.path().join(APP_EXE)).unwrap();
        let run = |dir: &Path| {
            Command::new(dir.join(APP_EXE))
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut elsewhere = run(other.path());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            running_app_processes(d.path()).is_empty(),
            "a copy in another folder does not count"
        );
        assert!(!running_app_processes(other.path()).is_empty());
        let mut here = run(d.path());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(running_app_processes(d.path()).len(), 1);
        let _ = here.kill();
        let _ = here.wait();
        assert!(wait_for_app_exit(d.path(), std::time::Duration::from_secs(5)).is_empty());
        let _ = elsewhere.kill();
        let _ = elsewhere.wait();
    }

    #[test]
    fn test_key_is_a_plain_name() {
        // can't run in parallel with anything reading the key: only checks the filter
        let key = |v: &str| {
            let name =
                Some(v.to_string()).filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
            name.is_some()
        };
        assert!(key("XxtPlusTest136"));
        assert!(!key(r"..\Run"));
    }
}
