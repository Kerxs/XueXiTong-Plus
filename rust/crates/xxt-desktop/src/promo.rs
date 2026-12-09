//! Remote control for promo/record.py (cargo feature `promo`, never in a release).
//!
//! `XXTPLUS_PROMO_CONTROL=1` makes the window read commands from stdin, one per line, and answer
//! each with one line on stdout (`ok …` or `err …`). Coordinates are physical window pixels.
//!
//!   probe                  every visible label with its rectangle: ok [[label,[x,y,w,h]],…]
//!   find <text>            rectangles of elements whose label or placeholder is <text>: ok [[x,y,w,h],…]
//!   move x y | glide x y ms  pointer to (x, y), at once or eased over ms
//!   down | up | wheel dy   left button, scroll (logical px, + = down)
//!   text <s> | paste <s>   typing character by character / all at once
//!   key <name>             enter, tab, backspace, escape
//!   ui <step>              a uiscript step (theme=dark, page=settings, …)
//!   rec <file.mp4>         start recording at 30 fps (ffmpeg from XXTPLUS_PROMO_FFMPEG)
//!   mark <name> [text]     a named moment in the recording (with the element's rectangle)
//!   stop                   end the recording; writes <file>.json next to the video
//!   snap <file.png>        one picture of the window
//!   size | quit
//!
//! The window's GL surface can't be captured from outside (PrintWindow gives black), so frames are
//! `take_snapshot()` with the WebView2 preview child (PrintWindow works for it) painted on top.
//! The JSON is the one promo/edit.py reads: fps, size, scale, frames [[x, y, pressed]…], events.

use i_slint_backend_testing::ElementQuery;
use serde_json::{json, Value};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalPosition};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FPS: f64 = 30.0;

struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    start: Instant,
    secs: f32,
}

struct Rec {
    path: PathBuf,
    tx: Option<SyncSender<Arc<Vec<u8>>>>,
    writer: Option<std::thread::JoinHandle<()>>,
    child: Child,
    start: Instant,
    size: (u32, u32),
    frames: Vec<Value>,
    events: Vec<Value>,
}

#[derive(Default)]
struct State {
    ptr: (f32, f32),
    pressed: bool,
    glide: Option<Glide>,
    rec: Option<Rec>,
    timer: Option<slint::Timer>,
}

/// What the window itself provides: uiscript steps, its theme, quitting.
pub struct Hooks {
    pub ui: Box<dyn Fn(&str)>,
    pub dark: Box<dyn Fn() -> bool>,
    pub quit: Box<dyn Fn()>,
}

type Handler = Rc<dyn Fn(&str) -> Result<String, String>>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// Starts listening when `XXTPLUS_PROMO_CONTROL=1` (call on the UI thread once the window is shown).
pub fn start<C: ComponentHandle + 'static>(c: &C, hooks: Hooks) {
    if std::env::var("XXTPLUS_PROMO_CONTROL").map_or(true, |v| v != "1") {
        return;
    }
    let weak = c.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(1000 / 60), move || {
        if let Some(c) = weak.upgrade() {
            tick(&c);
        }
    });
    STATE.with(|s| s.borrow_mut().timer = Some(timer));
    c.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    let weak = c.as_weak();
    let handler: Handler = Rc::new(move |line: &str| {
        let c = weak.upgrade().ok_or("window gone")?;
        command(&c, &hooks, line)
    });
    HANDLER.with(|h| *h.borrow_mut() = Some(handler));
    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let line = line.trim().to_string();
            if line.is_empty() {
                continue;
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(h) = HANDLER.with(|h| h.borrow().clone()) {
                    reply(h(&line));
                }
            });
        }
    });
}

fn reply(r: Result<String, String>) {
    let mut out = std::io::stdout().lock();
    let _ = match r {
        Ok(s) if s.is_empty() => writeln!(out, "ok"),
        Ok(s) => writeln!(out, "ok {s}"),
        Err(e) => writeln!(out, "err {e}"),
    };
    let _ = out.flush();
}

fn num(it: &mut std::str::SplitWhitespace, what: &str) -> Result<f32, String> {
    it.next().and_then(|v| v.parse().ok()).ok_or(format!("{what}?"))
}

fn command<C: ComponentHandle>(c: &C, h: &Hooks, line: &str) -> Result<String, String> {
    let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
    let mut it = rest.split_whitespace();
    match cmd {
        "probe" => Ok(Value::Array(probe(c).into_iter().map(|(l, r)| json!([l, r])).collect()).to_string()),
        "find" => Ok(Value::Array(find(c, rest).into_iter().map(|r| json!(r)).collect()).to_string()),
        "move" => {
            let p = (num(&mut it, "x")?, num(&mut it, "y")?);
            STATE.with(|s| s.borrow_mut().glide = None);
            pointer_to(c.window(), p);
            Ok(String::new())
        }
        "glide" => {
            let to = (num(&mut it, "x")?, num(&mut it, "y")?);
            let ms = num(&mut it, "ms")?;
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.glide = Some(Glide {
                    from: s.ptr,
                    to,
                    start: Instant::now(),
                    secs: (ms / 1000.0).max(0.01),
                });
            });
            Ok(String::new())
        }
        "down" | "up" => {
            let down = cmd == "down";
            let (pos, frame) = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.pressed = down;
                (s.ptr, s.rec.as_ref().map(|r| r.frames.len()))
            });
            let position = logical(c.window(), pos);
            let button = PointerEventButton::Left;
            c.window().dispatch_event(if down {
                WindowEvent::PointerPressed { position, button }
            } else {
                WindowEvent::PointerReleased { position, button }
            });
            if down {
                if let Some(f) = frame {
                    event(json!({"f": f, "kind": "click", "x": pos.0, "y": pos.1}));
                }
            }
            Ok(String::new())
        }
        "wheel" => {
            let dy = num(&mut it, "dy")?;
            let position = logical(c.window(), STATE.with(|s| s.borrow().ptr));
            c.window().dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -dy,
            });
            Ok(String::new())
        }
        "text" => {
            for ch in rest.chars() {
                let text: slint::SharedString = ch.to_string().into();
                c.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                c.window().dispatch_event(WindowEvent::KeyReleased { text });
            }
            key_event();
            Ok(String::new())
        }
        "paste" => {
            let text: slint::SharedString = rest.into();
            c.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            c.window().dispatch_event(WindowEvent::KeyReleased { text });
            key_event();
            Ok(String::new())
        }
        "key" => {
            let k = match rest.trim() {
                "enter" => Key::Return,
                "tab" => Key::Tab,
                "backspace" => Key::Backspace,
                "escape" => Key::Escape,
                other => return Err(format!("key {other}?")),
            };
            let text: slint::SharedString = k.into();
            c.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            c.window().dispatch_event(WindowEvent::KeyReleased { text });
            key_event();
            Ok(String::new())
        }
        "ui" => {
            (h.ui)(rest.trim());
            Ok(String::new())
        }
        "rec" => rec_start(c.window(), PathBuf::from(rest.trim())),
        "mark" => {
            let (name, text) = rest.split_once(' ').unwrap_or((rest, ""));
            let rect = if text.is_empty() { None } else { find(c, text).into_iter().next() };
            let f = STATE.with(|s| s.borrow().rec.as_ref().map(|r| r.frames.len()));
            let Some(f) = f else { return Err("not recording".into()) };
            event(json!({"f": f, "kind": "mark", "name": name, "rect": rect}));
            Ok(String::new())
        }
        "stop" => rec_stop(c.window(), h),
        "snap" => {
            let (w, h, px) = grab(c.window()).ok_or("snapshot failed")?;
            save_png(&PathBuf::from(rest.trim()), w, h, &px)?;
            Ok(String::new())
        }
        "size" => {
            let s = c.window().size();
            Ok(format!("{} {} {}", s.width, s.height, c.window().scale_factor()))
        }
        "quit" => {
            reply(Ok(String::new()));
            (h.quit)();
            Ok(String::new())
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

fn logical(w: &slint::Window, p: (f32, f32)) -> LogicalPosition {
    let k = w.scale_factor();
    LogicalPosition::new(p.0 / k, p.1 / k)
}

fn pointer_to(w: &slint::Window, p: (f32, f32)) {
    STATE.with(|s| s.borrow_mut().ptr = p);
    w.dispatch_event(WindowEvent::PointerMoved { position: logical(w, p) });
}

fn event(e: Value) {
    STATE.with(|s| {
        if let Some(r) = s.borrow_mut().rec.as_mut() {
            r.events.push(e);
        }
    });
}

fn key_event() {
    let f = STATE.with(|s| s.borrow().rec.as_ref().map(|r| r.frames.len()));
    if let Some(f) = f {
        event(json!({"f": f, "kind": "key"}));
    }
}

/// Visible elements (inside the window, not fully transparent) labelled `text`, in tree order.
fn find<C: ComponentHandle>(c: &C, text: &str) -> Vec<[f32; 4]> {
    let text = text.trim().to_string();
    let k = c.window().scale_factor();
    let win = c.window().size();
    ElementQuery::from_root(c)
        .match_descendants()
        .match_predicate(move |e| {
            e.accessible_label().is_some_and(|l| l.trim() == text) || e.accessible_placeholder_text().is_some_and(|l| l.trim() == text)
        })
        .find_all()
        .into_iter()
        .filter(|e| e.computed_opacity() > 0.01)
        .map(|e| {
            let p = e.absolute_position();
            let s = e.size();
            [p.x * k, p.y * k, s.width * k, s.height * k]
        })
        .filter(|r| {
            r[2] > 0.0 && r[3] > 0.0 && r[0] < win.width as f32 && r[1] < win.height as f32 && r[0] + r[2] > 0.0 && r[1] + r[3] > 0.0
        })
        .fold(Vec::new(), |mut v: Vec<[f32; 4]>, r| {
            if !v.contains(&r) {
                v.push(r);
            }
            v
        })
}

/// Every visible labelled element: (label or placeholder, rectangle), for writing scripts.
fn probe<C: ComponentHandle>(c: &C) -> Vec<(String, [f32; 4])> {
    let k = c.window().scale_factor();
    let win = c.window().size();
    let mut out: Vec<(String, [f32; 4])> = Vec::new();
    for e in ElementQuery::from_root(c).match_descendants().find_all() {
        let Some(label) = e.accessible_label().or_else(|| e.accessible_placeholder_text()) else {
            continue;
        };
        let label = label.trim().to_string();
        if label.is_empty() || e.computed_opacity() <= 0.01 {
            continue;
        }
        let (p, s) = (e.absolute_position(), e.size());
        let r = [p.x * k, p.y * k, s.width * k, s.height * k];
        let inside =
            r[2] > 0.0 && r[3] > 0.0 && r[0] < win.width as f32 && r[1] < win.height as f32 && r[0] + r[2] > 0.0 && r[1] + r[3] > 0.0;
        if inside && !out.iter().any(|(l, q)| *l == label && *q == r) {
            out.push((label, r));
        }
    }
    out
}

fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Every 1/60 s: the pointer glide, then the frames the recording owes.
fn tick<C: ComponentHandle>(c: &C) {
    let step = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let g = s.glide.as_ref()?;
        let t = (g.start.elapsed().as_secs_f32() / g.secs).min(1.0);
        let e = ease(t);
        let p = (g.from.0 + (g.to.0 - g.from.0) * e, g.from.1 + (g.to.1 - g.from.1) * e);
        if t >= 1.0 {
            s.glide = None;
        }
        Some(p)
    });
    if let Some(p) = step {
        pointer_to(c.window(), p);
    }
    let owed = STATE.with(|s| {
        let s = s.borrow();
        let r = s.rec.as_ref()?;
        let due = (r.start.elapsed().as_secs_f64() * FPS).floor() as usize + 1;
        (due > r.frames.len()).then_some(due - r.frames.len())
    });
    let Some(owed) = owed else { return };
    let Some((w, h, px)) = grab(c.window()) else { return };
    let px = Arc::new(px);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let (ptr, pressed) = (s.ptr, s.pressed);
        let Some(r) = s.rec.as_mut() else { return };
        if (w, h) != r.size {
            return; // the window changed size mid-recording: skip rather than corrupt the stream
        }
        for _ in 0..owed {
            r.frames.push(json!([ptr.0.round(), ptr.1.round(), pressed]));
            if let Some(tx) = &r.tx {
                let _ = tx.send(px.clone());
            }
        }
    });
}

fn rec_start(w: &slint::Window, path: PathBuf) -> Result<String, String> {
    if STATE.with(|s| s.borrow().rec.is_some()) {
        return Err("already recording".into());
    }
    let ffmpeg = std::env::var("XXTPLUS_PROMO_FFMPEG").map_err(|_| "XXTPLUS_PROMO_FFMPEG not set")?;
    let (w, h, _) = grab(w).ok_or("snapshot failed")?;
    let mut child = Command::new(ffmpeg)
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
        .arg(format!("{w}x{h}"))
        .args([
            "-r", "30", "-i", "-", "-c:v", "libx264", "-preset", "veryfast", "-crf", "10", "-pix_fmt", "yuv420p",
        ])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let mut stdin: ChildStdin = child.stdin.take().ok_or("ffmpeg stdin")?;
    let (tx, rx) = sync_channel::<Arc<Vec<u8>>>(24);
    let writer = std::thread::spawn(move || {
        for f in rx {
            if stdin.write_all(&f).is_err() {
                break;
            }
        }
    });
    let rec = Rec {
        path,
        tx: Some(tx),
        writer: Some(writer),
        child,
        start: Instant::now(),
        size: (w, h),
        frames: Vec::new(),
        events: Vec::new(),
    };
    STATE.with(|s| s.borrow_mut().rec = Some(rec));
    Ok(format!("{w} {h}"))
}

fn rec_stop(w: &slint::Window, h: &Hooks) -> Result<String, String> {
    let mut r = STATE.with(|s| s.borrow_mut().rec.take()).ok_or("not recording")?;
    drop(r.tx.take());
    if let Some(w) = r.writer.take() {
        let _ = w.join();
    }
    let status = r.child.wait().map_err(|e| e.to_string())?;
    let meta = json!({
        "fps": FPS as u32,
        "size": [r.size.0, r.size.1],
        "scale": w.scale_factor(),
        "theme": (h.dark)(),
        "frames": r.frames,
        "events": r.events,
    });
    let json_path = r.path.with_extension("json");
    std::fs::write(&json_path, meta.to_string()).map_err(|e| format!("{e}: {json_path:?}"))?;
    if !status.success() {
        return Err(format!("ffmpeg exited with {status}"));
    }
    Ok(format!("{} frames", meta["frames"].as_array().map_or(0, Vec::len)))
}

/// The window as RGBA: Slint's own rendering with the WebView2 children painted on top.
fn grab(win: &slint::Window) -> Option<(u32, u32, Vec<u8>)> {
    let buf = win.take_snapshot().ok()?;
    let (w, h) = (buf.width(), buf.height());
    let mut px = buf.as_bytes().to_vec();
    paint_children(hwnd_of(win), w, h, &mut px);
    Some((w, h, px))
}

fn paint_children(parent: isize, w: u32, h: u32, px: &mut [u8]) {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, GetWindowRect, IsWindowVisible, GW_CHILD, GW_HWNDNEXT};
    const PW_RENDERFULLCONTENT: u32 = 2;
    if parent == 0 {
        return;
    }
    unsafe {
        let parent = parent as HWND;
        let mut child = GetWindow(parent, GW_CHILD);
        while !child.is_null() {
            if IsWindowVisible(child) != 0 {
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(child, &mut r);
                let mut tl = POINT { x: r.left, y: r.top };
                ScreenToClient(parent, &mut tl);
                let (cw, ch) = (r.right - r.left, r.bottom - r.top);
                if cw > 0 && ch > 0 {
                    let wdc = GetDC(child);
                    let dc = CreateCompatibleDC(wdc);
                    let bmp = CreateCompatibleBitmap(wdc, cw, ch);
                    let old = SelectObject(dc, bmp as _);
                    let ok = PrintWindow(child, dc, PW_RENDERFULLCONTENT) != 0;
                    let mut info: BITMAPINFO = std::mem::zeroed();
                    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                    info.bmiHeader.biWidth = cw;
                    info.bmiHeader.biHeight = -ch;
                    info.bmiHeader.biPlanes = 1;
                    info.bmiHeader.biBitCount = 32;
                    let mut cpx = vec![0u8; (cw * ch * 4) as usize];
                    GetDIBits(dc, bmp, 0, ch as u32, cpx.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);
                    SelectObject(dc, old);
                    DeleteObject(bmp as _);
                    DeleteDC(dc);
                    ReleaseDC(child, wdc);
                    if ok {
                        for y in 0..ch {
                            let ty = tl.y + y;
                            if ty < 0 || ty >= h as i32 {
                                continue;
                            }
                            for x in 0..cw {
                                let tx = tl.x + x;
                                if tx < 0 || tx >= w as i32 {
                                    continue;
                                }
                                let s = ((y * cw + x) * 4) as usize;
                                let d = ((ty as u32 * w + tx as u32) * 4) as usize;
                                px[d] = cpx[s + 2];
                                px[d + 1] = cpx[s + 1];
                                px[d + 2] = cpx[s];
                                px[d + 3] = 255;
                            }
                        }
                    }
                }
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
    }
}

fn save_png(path: &PathBuf, w: u32, h: u32, px: &[u8]) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("{e}: {path:?}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(px).map_err(|e| e.to_string())
}

fn hwnd_of(w: &slint::Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    w.with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    })
    .unwrap_or(0)
}
