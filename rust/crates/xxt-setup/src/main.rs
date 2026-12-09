//! 学习通PLUS setup program (installer/setup.py). The files to install are appended to the end of
//! this exe (xxt_winsetup::payload); for development pass `--payload <release folder>`.
//!
//! `--silent [--dir PATH] [--no-shortcuts] [--no-deps]` installs without UI (exit code 0 on
//! success); `--extract PATH` only unpacks the program's files (no registry entry, no shortcuts,
//! no check for a running copy) — for a portable copy and to verify a built setup program.
//! Log: %TEMP%\xxtplus-setup.log.

#![windows_subsystem = "windows"]

use slint::{ComponentHandle, SharedString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use xxt_winsetup as ws;

slint::include_modules!();

const VERSION: &str = env!("CARGO_PKG_VERSION");

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn log(line: &str) {
    if let Some(f) = LOG.lock().unwrap().as_mut() {
        let _ = writeln!(f, "{line}");
    }
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn payload_path(args: &[String]) -> PathBuf {
    arg_value(args, "--payload")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_exe().unwrap_or_default())
}

struct Options {
    target: PathBuf,
    desktop: bool,
    start_menu: bool,
    deps: bool,
}

/// The install itself (InstallWorker._install). `progress(fraction, text)`; Ok(warning) or Err.
fn install(payload: &Path, o: &Options, progress: &mut dyn FnMut(f32, &str)) -> Result<String, String> {
    progress(0.0, "检查运行中的程序");
    let target = &o.target;
    // started by an old version's in-app update: give it time to close
    if !ws::wait_for_app_exit(target, std::time::Duration::from_secs(20)).is_empty() {
        return Err("学习通 PLUS 正在运行，请先关闭程序（包括正在运行的任务）后重试。".into());
    }
    std::fs::create_dir_all(target).map_err(|e| format!("无法创建安装目录：{e}"))?;
    // the previous version's files go first so nothing stale is left behind
    if target.join(ws::MARKER).exists() || target.join(ws::APP_EXE).exists() {
        progress(0.02, "移除旧版本文件");
        if !ws::remove_old_files(target, std::time::Duration::from_secs(15)) {
            // not needed by the new version; the app removes it on its next start
            log("some old files are still in use: left for the app to remove");
        }
    }
    let p = ws::payload::Payload::open(payload);
    let total = p.size;
    p.extract(target, &mut |f, rel| progress(0.05 + 0.75 * f, rel))?;

    // A missing runtime does not fail the install: the app runs, only the video preview needs it.
    let mut warning = String::new();
    if o.deps && ws::webview2::version().is_empty() {
        let work = std::env::temp_dir().join("xxtplus-setup");
        if let Err(e) = ws::webview2::install(&work, &mut |text, v| progress(0.80 + 0.12 * v, text)) {
            warning = e;
        }
    }
    progress(0.93, "创建快捷方式");
    let exe = target.join(ws::APP_EXE);
    if o.start_menu {
        if let Err(e) = ws::create_shortcut(&ws::start_menu_shortcut(), &exe) {
            log(&format!("start menu shortcut: {e}"));
        }
    }
    if o.desktop {
        if let Err(e) = ws::create_shortcut(&ws::desktop_shortcut(), &exe) {
            log(&format!("desktop shortcut: {e}"));
        }
    }
    progress(0.97, "写入卸载信息");
    std::fs::write(target.join(ws::MARKER), VERSION).map_err(|e| e.to_string())?;
    ws::register(target, VERSION, total).map_err(|e| format!("写入卸载信息失败：{e}"))?;
    progress(1.0, "安装完成");
    Ok(warning)
}

fn silent(args: &[String]) -> i32 {
    let target = arg_value(args, "--dir").map(PathBuf::from).unwrap_or_else(ws::default_install_dir);
    let shortcuts = !args.iter().any(|a| a == "--no-shortcuts");
    let o = Options {
        target,
        desktop: shortcuts,
        start_menu: shortcuts,
        deps: !args.iter().any(|a| a == "--no-deps"),
    };
    match install(&payload_path(args), &o, &mut |_, _| {}) {
        Ok(w) => {
            if !w.is_empty() {
                log(&w);
            }
            0
        }
        Err(e) => {
            log(&format!("install failed: {e}"));
            1
        }
    }
}

/// The folder after `--extract`. None when it is missing or is the next option: an empty path
/// would unpack into the current folder (wherever the command was run from).
fn extract_target(args: &[String]) -> Option<PathBuf> {
    arg_value(args, "--extract")
        .filter(|v| !v.trim().is_empty() && !v.starts_with("--"))
        .map(PathBuf::from)
}

fn extract_only(args: &[String]) -> i32 {
    let Some(target) = extract_target(args) else {
        eprintln!("用法：--extract <目标文件夹>");
        return 2;
    };
    let p = ws::payload::Payload::open(&payload_path(args));
    match p.extract(&target, &mut |_, _| {}) {
        Ok(()) => 0,
        Err(e) => {
            log(&e);
            eprintln!("{e}");
            1
        }
    }
}

fn system_dark() -> bool {
    ws::reg::get_str(
        ws::reg::Root::User,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .is_some_and(|v| v.trim() == "0")
}

#[cfg(windows)]
fn hwnd_of(w: &SetupWindow) -> isize {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;
    w.window()
        .with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        })
        .unwrap_or(0)
}

#[cfg(windows)]
fn round_corners(hwnd: isize) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let pref: u32 = 2; // DWMWCP_ROUND
    unsafe {
        DwmSetWindowAttribute(hwnd as _, 33, &pref as *const u32 as _, 4);
    }
}

/// The folder picker (SHBrowseForFolder, new style).
#[cfg(windows)]
fn pick_folder(owner: isize) -> Option<String> {
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::UI::Shell::*;
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as _);
        let title: Vec<u16> = "选择安装位置".encode_utf16().chain([0]).collect();
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = owner as _;
        bi.lpszTitle = title.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0;
        CoTaskMemFree(pidl as _);
        ok.then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]))
    }
}

/// Open a web page in the default browser.
fn open(target: &str) {
    #[cfg(windows)]
    unsafe {
        let w: Vec<u16> = target.encode_utf16().chain([0]).collect();
        let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}

#[cfg(feature = "promo")]
#[path = "../../xxt-desktop/src/promo.rs"]
mod promo;

fn main() {
    let log_path = std::env::temp_dir().join("xxtplus-setup.log");
    *LOG.lock().unwrap() = std::fs::File::create(&log_path).ok();
    log(&format!("学习通 PLUS 安装程序 {VERSION}"));
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--extract") {
        std::process::exit(extract_only(&args));
    }
    if args.iter().any(|a| a == "--silent") {
        std::process::exit(silent(&args));
    }
    std::process::exit(gui(&args));
}

fn gui(args: &[String]) -> i32 {
    let payload = payload_path(args);
    let info = ws::payload::Payload::open(&payload);
    let installed = ws::read_installed();
    let w = match SetupWindow::new() {
        Ok(w) => w,
        Err(e) => {
            log(&format!("window: {e}"));
            return 1;
        }
    };
    w.global::<Theme>().set_dark(system_dark());
    let dir = installed
        .as_ref()
        .map(|i| i.location.clone())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| ws::default_install_dir().display().to_string());
    w.set_version(VERSION.into());
    w.set_installed_version(installed.map(|i| i.version).unwrap_or_default().into());
    w.set_required_mb(((info.size as f64) / 1024.0 / 1024.0).round() as i32);
    w.set_payload_ok(info.ok());
    w.set_webview2_version(ws::webview2::version().into());
    w.set_free_text(ws::free_space_text(Path::new(&dir)).into());
    w.set_target_dir(dir.into());

    let ww = w.as_weak();
    w.on_dir_edited(move |t| {
        let w = ww.unwrap();
        w.set_target_dir(t.clone());
        w.set_free_text(ws::free_space_text(Path::new(t.as_str())).into());
    });
    #[cfg(windows)]
    {
        let ww = w.as_weak();
        w.on_browse(move || {
            let w = ww.unwrap();
            if let Some(p) = pick_folder(hwnd_of(&w)) {
                let d = ws::normalize_dir(&p);
                w.set_free_text(ws::free_space_text(Path::new(&d)).into());
                w.set_target_dir(d.into());
            }
        });
    }
    let ww = w.as_weak();
    w.on_minimize(move || {
        use slint::winit_030::WinitWindowAccessor;
        ww.unwrap().window().with_winit_window(|w| w.set_minimized(true));
    });
    let ww = w.as_weak();
    w.on_drag(move || {
        use slint::winit_030::WinitWindowAccessor;
        ww.unwrap().window().with_winit_window(|w| {
            let _ = w.drag_window();
        });
    });
    let ww = w.as_weak();
    w.on_cancel(move || {
        if ww.unwrap().get_state() != "installing" {
            let _ = slint::quit_event_loop();
        }
    });
    w.on_open_webview2_page(|| open(ws::webview2::PAGE));
    let ww = w.as_weak();
    w.on_finish(move || {
        let w = ww.unwrap();
        if w.get_state() == "done" && w.get_launch() {
            let dir = PathBuf::from(w.get_target_dir().as_str());
            let exe = dir.join(ws::APP_EXE);
            if exe.exists() {
                let _ = std::process::Command::new(&exe).current_dir(&dir).spawn();
            }
        }
        let _ = slint::quit_event_loop();
    });
    let ww = w.as_weak();
    let payload2 = payload.clone();
    w.on_install(move || {
        let w = ww.unwrap();
        if w.get_state() == "installing" {
            return;
        }
        let o = Options {
            target: PathBuf::from(w.get_target_dir().trim()),
            desktop: w.get_desktop(),
            start_menu: w.get_start_menu(),
            deps: w.get_webview2_version().is_empty() && w.get_deps(),
        };
        w.set_state("installing".into());
        w.set_error_text("".into());
        w.set_warning_text("".into());
        w.set_progress(0.0);
        w.set_step(3);
        let weak = w.as_weak();
        let payload = payload2.clone();
        std::thread::spawn(move || {
            let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
            let result = install(&payload, &o, &mut |f, text| {
                // the UI does not need every file: ~30 updates a second
                if f >= 1.0 || last.elapsed().as_millis() >= 33 {
                    last = std::time::Instant::now();
                    let text = SharedString::from(text);
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = weak.upgrade() {
                            w.set_progress(f);
                            w.set_current_file(text);
                        }
                    });
                }
            });
            if let Err(e) = &result {
                log(&format!("install failed: {e}"));
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade() {
                    match result {
                        Ok(warning) => {
                            w.set_warning_text(warning.into());
                            w.set_state("done".into());
                        }
                        Err(e) => {
                            w.set_error_text(e.into());
                            w.set_state("error".into());
                        }
                    }
                    w.set_step(4);
                }
            });
        });
    });
    let ww = w.as_weak();
    w.window().on_close_requested(move || {
        if ww.unwrap().get_state() == "installing" {
            slint::CloseRequestResponse::KeepWindowShown
        } else {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });
    #[cfg(feature = "promo")]
    if let Some((x, y)) = std::env::var("XXTPLUS_WINDOW_POS").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
    }) {
        w.window().set_position(slint::PhysicalPosition::new(x, y));
    }
    let _ = w.show();
    #[cfg(windows)]
    round_corners(hwnd_of(&w));
    #[cfg(feature = "promo")]
    {
        let (a, b) = (w.as_weak(), w.as_weak());
        promo::start(
            &w,
            promo::Hooks {
                ui: Box::new(move |step: &str| {
                    if let (Some(w), Some(v)) = (a.upgrade(), step.strip_prefix("theme=")) {
                        w.global::<Theme>().set_dark(v == "dark");
                    }
                }),
                dark: Box::new(move || b.upgrade().is_some_and(|w| w.global::<Theme>().get_dark())),
                quit: Box::new(|| {
                    let _ = slint::quit_event_loop();
                }),
            },
        );
    }
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("XXTPLUS_SETUP_SNAPSHOTS").map(PathBuf::from) {
        snapshots(&w, dir);
    }
    let _ = slint::run_event_loop_until_quit();
    0
}

/// Debug builds: walk through every page, save a screenshot of each, quit
/// (XXTPLUS_SETUP_SNAPSHOTS=<folder>, XXTPLUS_SETUP_DARK=1 for the dark theme).
#[cfg(debug_assertions)]
fn snapshots(w: &SetupWindow, dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    if std::env::var("XXTPLUS_SETUP_DARK").is_ok_and(|v| v == "1") {
        w.global::<Theme>().set_dark(true);
    }
    type Step = Box<dyn Fn(&SetupWindow)>;
    let steps: Vec<(&str, Step)> = vec![
        ("0-welcome", Box::new(|_| {})),
        ("1-license", Box::new(|w| w.set_step(1))),
        (
            "2-options",
            Box::new(|w| {
                w.set_accepted(true);
                w.set_webview2_version("".into());
                w.set_step(2);
            }),
        ),
        (
            "3-installing",
            Box::new(|w| {
                w.set_state("installing".into());
                w.set_progress(0.42);
                w.set_current_file("学习通PLUS.exe".into());
                w.set_step(3);
            }),
        ),
        (
            "4-done",
            Box::new(|w| {
                w.set_state("done".into());
                w.set_warning_text("下载 Microsoft Edge WebView2 运行时 失败（连接超时）。可以稍后从微软官网手动安装。".into());
                w.set_step(4);
            }),
        ),
        (
            "4-error",
            Box::new(|w| {
                w.set_state("error".into());
                w.set_error_text("学习通 PLUS 正在运行，请先关闭程序（包括正在运行的任务）后重试。".into());
            }),
        ),
    ];
    let weak = w.as_weak();
    let i = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(700), move || {
        let w = weak.unwrap();
        let n = i.get();
        if n > 0 {
            let (name, _) = &steps[n - 1];
            if let Ok(buf) = w.window().take_snapshot() {
                let f = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), buf.width(), buf.height());
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let _ = enc.write_header().unwrap().write_image_data(buf.as_bytes());
            }
        }
        if n >= steps.len() {
            let _ = slint::quit_event_loop();
            return;
        }
        (steps[n].1)(&w);
        i.set(n + 1);
    });
    std::mem::forget(timer);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn extract_needs_a_folder() {
        // the stub passes `--payload <itself>` before the user's arguments
        assert_eq!(
            extract_target(&args(&["--payload", "s.exe", "--extract", r"C:\x"])),
            Some(PathBuf::from(r"C:\x"))
        );
        assert_eq!(extract_target(&args(&["--payload", "s.exe", "--extract"])), None);
        assert_eq!(extract_target(&args(&["--extract", ""])), None);
        assert_eq!(extract_target(&args(&["--extract", "--silent"])), None);
    }
}
