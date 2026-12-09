//! Small Windows helpers: single instance (the named pipe the Qt app used), keep-awake, rounded
//! corners, opening folders / links, full paths of system programs.

use std::path::{Path, PathBuf};

pub fn pipe_name() -> String {
    let user = std::env::var("USERNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "user".into());
    // a test copy (own settings organisation) never reaches the user's running app
    match std::env::var("CHAOXING_DESKTOP_SETTINGS_ORG").ok().filter(|s| !s.trim().is_empty()) {
        Some(org) => format!(r"\\.\pipe\xxtplus-gui-{user}-{}", org.trim()),
        None => format!(r"\\.\pipe\xxtplus-gui-{user}"),
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Another copy is running (1.3.6 or an older Qt version): ask it to show its window.
#[cfg(windows)]
pub fn activate_running_instance() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, WriteFile, OPEN_EXISTING};
    unsafe {
        let h = CreateFileW(
            wide(&pipe_name()).as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut written = 0u32;
        WriteFile(h, b"show".as_ptr(), 4, &mut written, std::ptr::null_mut());
        CloseHandle(h);
        true
    }
}

/// Serve the pipe: every connection is a "show yourself" request.
#[cfg(windows)]
pub fn serve_instance_pipe(on_show: impl Fn() + Send + 'static) {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
    use windows_sys::Win32::System::Pipes::*;
    std::thread::spawn(move || {
        let name = wide(&pipe_name());
        loop {
            let h = unsafe {
                CreateNamedPipeW(
                    name.as_ptr(),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    PIPE_UNLIMITED_INSTANCES,
                    512,
                    512,
                    0,
                    std::ptr::null(),
                )
            };
            if h == INVALID_HANDLE_VALUE {
                return;
            }
            unsafe {
                ConnectNamedPipe(h, std::ptr::null_mut());
            }
            on_show();
            unsafe {
                DisconnectNamedPipe(h);
                CloseHandle(h);
            }
        }
    });
}

#[cfg(not(windows))]
pub fn activate_running_instance() -> bool {
    false
}
#[cfg(not(windows))]
pub fn serve_instance_pipe(_on_show: impl Fn() + Send + 'static) {}

/// Keep the system awake while a run is active (the screen may still turn off). Applies to the
/// calling thread: call from the UI thread.
pub fn keep_awake(on: bool) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Power::*;
        let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        return SetThreadExecutionState(flags) != 0;
    }
    #[allow(unreachable_code)]
    false
}

/// Windows 11: round (or square while maximized) a frameless window's corners. Returns the radius
/// (0 on Windows 10, which has no rounded corners).
pub fn round_corners(hwnd: isize, rounded: bool) -> f32 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        let value: u32 = if rounded { 2 } else { 1 };
        let ok = DwmSetWindowAttribute(hwnd as _, DWMWA_WINDOW_CORNER_PREFERENCE, &value as *const u32 as _, 4) == 0;
        return if ok && rounded { 8.0 } else { 0.0 };
    }
    #[allow(unreachable_code)]
    0.0
}

/// Open a folder, a file or an https link with its default program.
pub fn open(target: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn open_url(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://127.0.0.1") {
        open(url);
    }
}

pub fn open_path(p: &Path) {
    open(&p.to_string_lossy());
}

/// C:\Windows\System32\<name>: never just the name (Windows would look next to the exe first).
pub fn system_exe(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}

/// Shown in logs and settings instead of the real path (screenshots would show the user name).
pub const DATA_DIR_TEXT: &str = r"%APPDATA%\ChaoxingDesktop";
