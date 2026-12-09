//! 系统托盘 (ui/tray.py): icon with 显示主窗口 / 开始运行·停止运行 / 退出, click to show the
//! window, balloon messages. Shell_NotifyIcon on a message-only window of the UI thread.

#[cfg(windows)]
mod imp {
    use std::cell::Cell;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const WM_TRAY: u32 = WM_APP + 1;
    const ID_SHOW: usize = 1;
    const ID_RUN: usize = 2;
    const ID_QUIT: usize = 3;

    thread_local! {
        static HWND_: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
        static ICON: Cell<HICON> = const { Cell::new(std::ptr::null_mut()) };
        static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
        static RUNNING: Cell<bool> = const { Cell::new(false) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy(dst: &mut [u16], s: &str) {
        let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
        dst[..w.len()].copy_from_slice(&w);
        dst[w.len()] = 0;
    }

    fn data() -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = HWND_.with(Cell::get);
        d.uID = 1;
        d
    }

    fn add() {
        let mut d = data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = ICON.with(Cell::get);
        copy(&mut d.szTip, "学习通 PLUS");
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    /// HICON from RGBA pixels.
    fn icon_from_rgba(rgba: &[u8], w: i32, h: i32) -> HICON {
        let bgra: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        unsafe {
            let color = CreateBitmap(w, h, 1, 32, bgra.as_ptr() as _);
            let mask_bytes = vec![0u8; ((w + 15) / 16 * 2 * h) as usize];
            let mask = CreateBitmap(w, h, 1, 1, mask_bytes.as_ptr() as _);
            let info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            };
            let icon = CreateIconIndirect(&info);
            DeleteObject(color);
            DeleteObject(mask);
            icon
        }
    }

    unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_TRAY {
            match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => crate::app::with_app(crate::show_window),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            return 0;
        }
        if msg != 0 && msg == TASKBAR_CREATED.with(Cell::get) {
            add(); // Explorer restarted
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    fn menu(hwnd: HWND) {
        unsafe {
            let m = CreatePopupMenu();
            AppendMenuW(m, MF_STRING, ID_SHOW, wide("显示主窗口").as_ptr());
            let run = if RUNNING.with(Cell::get) { "停止运行" } else { "开始运行" };
            AppendMenuW(m, MF_STRING, ID_RUN, wide(run).as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(m, MF_STRING, ID_QUIT, wide("退出 学习通 PLUS").as_ptr());
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                m,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            DestroyMenu(m);
            match cmd as usize {
                ID_SHOW => crate::app::with_app(crate::show_window),
                ID_RUN => crate::app::with_app(|a| {
                    if a.has_run() {
                        a.w.global::<crate::Ctl>().invoke_stop();
                    } else {
                        crate::show_window(a);
                        a.w.global::<crate::Ctl>().invoke_start();
                    }
                }),
                ID_QUIT => crate::app::with_app(crate::quit),
                _ => {}
            }
        }
    }

    use slint::ComponentHandle;

    pub fn install(rgba: &[u8], w: i32, h: i32) {
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide("XxtPlusTray");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: inst,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("学习通 PLUS tray").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            HWND_.with(|c| c.set(hwnd));
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));
            ICON.with(|c| c.set(icon_from_rgba(rgba, w, h)));
        }
        add();
    }

    pub fn set_tip(text: &str, running: bool) {
        RUNNING.with(|c| c.set(running));
        if HWND_.with(Cell::get).is_null() {
            return;
        }
        let mut d = data();
        d.uFlags = NIF_TIP;
        copy(&mut d.szTip, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    pub fn notify(title: &str, message: &str) {
        if HWND_.with(Cell::get).is_null() {
            return;
        }
        let mut d = data();
        d.uFlags = NIF_INFO;
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, message);
        d.dwInfoFlags = NIIF_INFO;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    pub fn remove() {
        if HWND_.with(Cell::get).is_null() {
            return;
        }
        let d = data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn install(_: &[u8], _: i32, _: i32) {}
    pub fn set_tip(_: &str, _: bool) {}
    pub fn notify(_: &str, _: &str) {}
    pub fn remove() {}
}

pub use imp::{install, notify, remove, set_tip};

/// The first time the window goes to the tray, say where the app went.
pub fn hint_once() {
    if crate::prefs::get_bool("ui/trayHintShown", false) {
        return;
    }
    crate::prefs::set_bool("ui/trayHintShown", true);
    notify(
        "学习通 PLUS 仍在后台运行",
        "任务会继续进行。点击托盘图标可以重新打开窗口，右键可退出。",
    );
}
