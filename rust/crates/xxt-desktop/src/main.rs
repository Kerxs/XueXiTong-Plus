//! 学习通 PLUS desktop app (Slint). `--uninstall` (or the name 卸载学习通PLUS.exe, as before 1.3.6)
//! is the uninstaller; the 卸载学习通PLUS.exe in the install folder is now xxt-uninstall, which starts
//! this exe with `--uninstall`. `--worker` / `--list-courses` / `--selftest` make it the task
//! process (xxt_worker; before 1.3.6's size work that was a separate chaoxing-worker.exe).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod app;
mod fields;
mod localmodels;
mod prefs;
mod preview;
#[cfg(feature = "promo")]
mod promo;
mod tray;
mod uiscript;
mod uninstall;
mod updater;
mod videoproxy;
mod winsys;
mod worker;

use app::{with_app, App};
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::ComponentHandle;
use std::io::Write;

pub use xxt_winsetup::UNINSTALL_EXE;

/// Installed by the setup program (its marker file is next to the exe)?
pub fn installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(".xxtplus-install").exists()))
        .unwrap_or(false)
}

/// One line in %APPDATA%\ChaoxingDesktop\gui.log (where problems of the installed app are looked up).
pub fn gui_log(line: &str) {
    let path = app::data_dir().join("gui.log");
    let _ = std::fs::create_dir_all(app::data_dir());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let _ = std::fs::write(&path, "");
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), line);
    }
}

fn with_winit<T>(a: &App, f: impl FnOnce(&winit::window::Window) -> T) -> Option<T> {
    a.w.window().with_winit_window(f)
}

pub fn hwnd(a: &App) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    with_winit(a, |w| match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    })
    .unwrap_or(0)
}

fn sync_maximized(a: &App) {
    let max = with_winit(a, |w| w.is_maximized()).unwrap_or(false);
    a.w.global::<Ctl>().set_maximized(max);
    winsys::round_corners(hwnd(a), !max);
}

pub fn show_window(a: &mut App) {
    let _ = a.w.show();
    with_winit(a, |w| {
        w.set_minimized(false);
        w.focus_window();
    });
    a.w.global::<Theme>().set_on_screen(true);
    preview::show(a);
}

pub fn hide_to_tray(a: &mut App) {
    let _ = a.w.hide();
    a.w.global::<Theme>().set_on_screen(false);
    preview::show(a);
    tray::hint_once();
}

pub fn window_minimize(a: &mut App) {
    with_winit(a, |w| w.set_minimized(true));
}

pub fn window_toggle_maximize(a: &mut App) {
    with_winit(a, |w| w.set_maximized(!w.is_maximized()));
    sync_maximized(a);
}

pub fn window_drag(a: &mut App) {
    with_winit(a, |w| {
        let _ = w.drag_window();
    });
    // dragging a maximized window restores it
    slint::Timer::single_shot(std::time::Duration::from_millis(50), || with_app(|a| sync_maximized(a)));
}

pub fn window_resize(a: &mut App, side: &str) {
    use winit::window::ResizeDirection as D;
    let d = match side {
        "n" => D::North,
        "s" => D::South,
        "e" => D::East,
        "w" => D::West,
        "ne" => D::NorthEast,
        "nw" => D::NorthWest,
        "se" => D::SouthEast,
        _ => D::SouthWest,
    };
    with_winit(a, |w| {
        let _ = w.drag_resize_window(d);
    });
}

pub fn flash_window(a: &App) {
    with_winit(a, |w| {
        w.request_user_attention(Some(winit::window::UserAttentionType::Informational))
    });
}

/// The title bar's ×, Alt+F4 or the taskbar: ask / to the tray / quit (ui/closeAction).
pub fn request_close(a: &mut App) {
    match a.w.global::<Ctl>().get_close_action().as_str() {
        "tray" => hide_to_tray(a),
        "quit" => quit(a),
        _ => {
            show_window(a);
            a.w.global::<Ctl>().set_close_open(true);
        }
    }
}

fn save_window_size(a: &App) {
    let max = with_winit(a, |w| w.is_maximized()).unwrap_or(false);
    prefs::set_bool("window/maximized", max);
    if !max {
        let scale = a.w.window().scale_factor();
        let size = a.w.window().size();
        prefs::set("window/width", &((size.width as f32 / scale) as i64).to_string());
        prefs::set("window/height", &((size.height as f32 / scale) as i64).to_string());
    }
}

pub fn quit(a: &mut App) {
    if a.quitting {
        return;
    }
    a.quitting = true;
    if a.w.window().is_visible() {
        save_window_size(a);
    }
    a.shutdown();
    tray::remove();
    let _ = a.w.hide();
    let _ = slint::quit_event_loop();
}

fn tray_icon_rgba() -> (Vec<u8>, i32, i32) {
    let bytes = include_bytes!("../ui/assets/icon32.png");
    let decoder = png::Decoder::new(std::io::Cursor::new(&bytes[..]));
    let Ok(mut reader) = decoder.read_info() else {
        return (vec![0; 32 * 32 * 4], 32, 32);
    };
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(32 * 32 * 4)];
    let Ok(info) = reader.next_frame(&mut buf) else {
        return (vec![0; 32 * 32 * 4], 32, 32);
    };
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => vec![0; (info.width * info.height * 4) as usize],
    };
    (rgba, info.width as i32, info.height as i32)
}

fn main() {
    // the task process: before anything of the window (single instance, logs, DPI)
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = xxt_worker::dispatch(&args) {
        std::process::exit(code);
    }
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    if exe_name.eq_ignore_ascii_case(UNINSTALL_EXE) || args.iter().any(|a| a == "--uninstall") {
        std::process::exit(uninstall::entry(&args));
    }
    if winsys::activate_running_instance() {
        return;
    }
    let started = std::time::Instant::now();
    xxt_core::paths::set_data_dir(app::data_dir());
    xxt_core::telemetry::install_panic_hook("app.crash");
    std::panic::set_hook({
        let prev = std::panic::take_hook();
        Box::new(move |info| {
            gui_log(&format!("panic: {info}"));
            prev(info);
        })
    });
    gui_log(&format!("start 学习通 PLUS {}", app::APP_VERSION));
    // an installed copy that lost its 应用和功能 entry (or it is old / points elsewhere) gets it back
    if installed() {
        std::thread::spawn(|| {
            if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                if xxt_winsetup::ensure_registered(&dir, app::APP_VERSION) {
                    gui_log("registered in Apps & features again");
                }
                // old files the installer could not remove while they were in use
                xxt_winsetup::remove_leftovers(&dir);
            }
        });
    }

    let w = AppWindow::new().expect("window");
    let width = prefs::get_i64("window/width", 1280).clamp(960, 4000) as f32;
    let height = prefs::get_i64("window/height", 820).clamp(640, 3000) as f32;
    w.window().set_size(slint::LogicalSize::new(width, height));
    App::install(w.clone_strong());

    w.window().on_close_requested(|| {
        with_app(request_close);
        slint::CloseRequestResponse::KeepWindowShown
    });
    winsys::serve_instance_pipe(|| app::ui(show_window));
    videoproxy::set_on_problem(|url, status, reason| app::ui(move |a| a.on_preview_problem(&url, status, &reason)));

    let (rgba, iw, ih) = tray_icon_rgba();
    tray::install(&rgba, iw, ih);

    // tests: open the window off-screen (screenshots without covering anything)
    #[cfg(debug_assertions)]
    if let Ok(origin) = std::env::var("XXTPLUS_TEST_ORIGIN") {
        xxt_core::http::test_origin::set(Some(&origin));
    }
    if let Some((x, y)) = std::env::var("XXTPLUS_WINDOW_POS").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
    }) {
        w.window().set_position(slint::PhysicalPosition::new(x, y));
    }
    w.show().expect("show");
    let maximized = prefs::get_bool("window/maximized", false);
    slint::Timer::single_shot(std::time::Duration::from_millis(1), move || {
        with_app(move |a| {
            if maximized {
                with_winit(a, |w| w.set_maximized(true));
            }
            sync_maximized(a);
            updater::check_on_startup(a);
            uiscript::start();
            #[cfg(feature = "promo")]
            promo::start(
                &a.w,
                promo::Hooks {
                    ui: Box::new(|step: &str| {
                        let step = step.to_string();
                        with_app(move |a| uiscript::do_step(a, &step))
                    }),
                    dark: {
                        let w = a.w.as_weak();
                        Box::new(move || w.upgrade().is_some_and(|w| w.global::<Theme>().get_dark()))
                    },
                    quit: Box::new(|| with_app(quit)),
                },
            );
            gui_log(&format!("startup: {:.2}s", started.elapsed().as_secs_f64()));
            xxt_core::telemetry::timing("perf.startup_s", started.elapsed().as_secs_f64());
        })
    });
    // tray tooltip and run state
    let tip = slint::Timer::default();
    tip.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(2), || {
        with_app(|a| {
            let c = a.w.global::<Ctl>();
            tray::set_tip(&format!("学习通 PLUS · {}", c.get_status()), a.has_run());
        })
    });
    slint::run_event_loop_until_quit().expect("event loop");
}
