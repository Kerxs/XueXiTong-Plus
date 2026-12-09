//! The uninstaller (ui/uninstall.py + Uninstall.qml): `卸载学习通PLUS.exe` in the install folder
//! (xxt-uninstall, which starts `学习通PLUS.exe --uninstall` with its arguments), or that command.
//! `--quiet` has no window and clears account data unless `--keep-account`.

use crate::UninstallWindow;
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use xxt_winsetup as ws;

fn install_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Remove shortcuts, the Apps & features entry and (as chosen) the user's data.
fn run(dir: &Path, clear_account: bool, remove_all: bool) -> Result<(), String> {
    if !dir.join(ws::MARKER).exists() {
        return Err("这个目录不是由安装程序创建的，已取消卸载。".into());
    }
    if !ws::running_app_processes(dir).is_empty() {
        return Err("学习通 PLUS 仍在运行（包括正在运行的任务），请先关闭后再卸载。".into());
    }
    for link in [ws::desktop_shortcut(), ws::start_menu_shortcut()] {
        if link.exists() {
            std::fs::remove_file(&link).map_err(|e| format!("{}: {e}", link.display()))?;
        }
    }
    ws::unregister();
    let data = ws::data_dir();
    if remove_all {
        if data.exists() {
            let _ = std::fs::remove_dir_all(&data);
        }
        crate::prefs::clear_all();
    } else if clear_account {
        xxt_core::account::clear_account_data(&data, None);
    }
    Ok(())
}

pub fn entry(args: &[String]) -> i32 {
    let dir = install_dir();
    if args.iter().any(|a| a == "--quiet") {
        return match run(&dir, !args.iter().any(|a| a == "--keep-account"), false) {
            Ok(()) => {
                ws::schedule_folder_removal(&dir);
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
    }
    let w = match UninstallWindow::new() {
        Ok(w) => w,
        Err(_) => return 1,
    };
    w.global::<crate::Theme>().set_dark(crate::prefs::system_dark());
    let version = ws::read_installed()
        .filter(|i| {
            i.location
                .trim_end_matches('\\')
                .eq_ignore_ascii_case(dir.to_string_lossy().trim_end_matches('\\'))
        })
        .map(|i| i.version)
        .or_else(|| std::fs::read_to_string(dir.join(ws::MARKER)).ok().map(|v| v.trim().to_string()))
        .unwrap_or_default();
    w.set_version(version.into());
    w.set_install_dir(dir.display().to_string().into());
    w.set_installed(dir.join(ws::MARKER).exists());

    let ww = w.as_weak();
    w.on_uninstall(move || {
        let w = ww.unwrap();
        w.set_state("working".into());
        w.set_step(2);
        let (clear, all) = (w.get_clear_account(), w.get_remove_all());
        let ww = w.as_weak();
        // let the working page show before the (quick) work
        slint::Timer::single_shot(std::time::Duration::from_millis(400), move || {
            let w = ww.unwrap();
            match run(&install_dir(), clear, all) {
                Ok(()) => w.set_state("done".into()),
                Err(e) => {
                    w.set_error_text(e.into());
                    w.set_state("error".into());
                }
            }
            w.set_step(3);
        });
    });
    let ww = w.as_weak();
    w.on_finish(move || {
        if ww.unwrap().get_state() != "working" {
            let _ = slint::quit_event_loop();
        }
    });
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
    w.window().on_close_requested(move || {
        if ww.unwrap().get_state() == "working" {
            slint::CloseRequestResponse::KeepWindowShown
        } else {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        }
    });
    let _ = w.show();
    {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use slint::winit_030::WinitWindowAccessor;
        let h = w.window().with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        });
        if let Some(h) = h.filter(|h| *h != 0) {
            crate::winsys::round_corners(h, true);
        }
    }
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("XXTPLUS_UNINSTALL_SNAPSHOTS").map(PathBuf::from) {
        snapshots(&w, dir);
    }
    let _ = slint::run_event_loop_until_quit();
    // the running exe lives in the folder: delete it after this process exits
    if w.get_state() == "done" {
        ws::schedule_folder_removal(&dir);
    }
    0
}

/// Debug builds: every page as a screenshot (XXTPLUS_UNINSTALL_SNAPSHOTS=<folder>). Never
/// uninstalls anything: the states are set directly.
#[cfg(debug_assertions)]
fn snapshots(w: &UninstallWindow, dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    type Step = Box<dyn Fn(&UninstallWindow)>;
    let steps: Vec<(&str, Step)> = vec![
        ("0-confirm", Box::new(|w| w.set_installed(true))),
        ("1-options", Box::new(|w| w.set_step(1))),
        ("1-options-all", Box::new(|w| w.set_remove_all(true))),
        (
            "2-working",
            Box::new(|w| {
                w.set_state("working".into());
                w.set_step(2);
            }),
        ),
        (
            "3-done",
            Box::new(|w| {
                w.set_state("done".into());
                w.set_step(3);
            }),
        ),
        (
            "3-error",
            Box::new(|w| {
                w.set_error_text("学习通 PLUS 仍在运行（包括正在运行的任务），请先关闭后再卸载。".into());
                w.set_state("error".into());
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
            if let Ok(buf) = w.window().take_snapshot() {
                let f = std::fs::File::create(dir.join(format!("{}.png", steps[n - 1].0))).unwrap();
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), buf.width(), buf.height());
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let _ = enc.write_header().unwrap().write_image_data(buf.as_bytes());
            }
        }
        if n >= steps.len() {
            // never "done" when quitting: nothing gets deleted
            w.set_state("confirm".into());
            let _ = slint::quit_event_loop();
            return;
        }
        (steps[n].1)(&w);
        i.set(n + 1);
    });
    std::mem::forget(timer);
}
