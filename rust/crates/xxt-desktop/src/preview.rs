//! Video preview (VideoView.qml): a WebView2 child window (wry) laid over the video area of the
//! run panel. Pages and videos come from the local proxy (videoproxy.rs), which adds the Referer
//! the CDN wants.
//!
//! WebView2 fixes its visibility when it is created: a view made while hidden keeps
//! `document.visibilityState == "hidden"` and Chromium does not load `<video>`. So the view only
//! exists while it is on screen and every show creates a fresh one (opened at the task's
//! position) — never keep a hidden view around.

use crate::app::App;
use crate::Ctl;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;

/// The proxy address for these upstream addresses (None: not a 学习通 address).
pub fn register(sources: &[String]) -> Option<String> {
    crate::videoproxy::register(sources)
}

#[derive(Default)]
struct Preview {
    view: Option<wry::WebView>,
    context: Option<wry::WebContext>,
    /// page address the view shows, without the #position part
    url: String,
    /// titles in the page: one (single) or every tile (grid)
    titles: Vec<String>,
    rect: (f32, f32, f32, f32),
    area_visible: bool,
    /// local video address -> its page on the proxy
    pages: HashMap<String, String>,
    /// grid page for this list of local addresses
    grid: Option<(Vec<String>, String)>,
    poll: Option<slint::Timer>,
    iconic: bool,
    broken: bool,
}

thread_local! {
    static P: RefCell<Preview> = RefCell::new(Preview::default());
}

/// Called by the run panel with the video rectangle (logical pixels) and whether it is showing.
pub fn place(a: &mut App, x: f32, y: f32, w: f32, h: f32, visible: bool) {
    P.with(|p| {
        let mut p = p.borrow_mut();
        p.rect = (x, y, w, h);
        p.area_visible = visible;
    });
    show(a);
}

/// Bring the view in line with the app: create, navigate, move or drop it.
pub fn show(a: &mut App) {
    start_poll();
    let hwnd = crate::hwnd(a);
    let ctl = a.w.global::<Ctl>();
    let mode = ctl.get_preview_mode().to_string();
    let paused = ctl.get_paused();
    let minimized = hwnd != 0 && iconic(hwnd);
    let on_screen = hwnd != 0 && a.w.window().is_visible() && !minimized;
    let mut failed = None;
    P.with(|cell| {
        let mut p = cell.borrow_mut();
        p.iconic = minimized;
        let wanted = if mode == "off" || a.videos.is_empty() {
            None
        } else {
            Some(page_for(&mut p, a, &mode))
        };
        let Some((url, at, titles)) = wanted.filter(|_| p.area_visible && on_screen && !p.broken) else {
            p.view = None;
            p.url.clear();
            p.titles.clear();
            return;
        };
        let (x, y, w, h) = p.rect;
        let bounds = wry::Rect {
            position: wry::dpi::LogicalPosition::new(x as f64 + 1.0, y as f64 + 1.0).into(),
            size: wry::dpi::LogicalSize::new((w as f64 - 2.0).max(1.0), (h as f64 - 2.0).max(1.0)).into(),
        };
        let full = format!("{url}#{at}{}", if paused { "&p=1" } else { "" });
        match &p.view {
            None => match create(&mut p, hwnd, &full, bounds) {
                Ok(v) => p.view = Some(v),
                Err(e) => {
                    // no WebView2 runtime (or it failed): keep the placeholder, say it once
                    p.broken = true;
                    failed = Some(e.to_string());
                    return;
                }
            },
            Some(v) => {
                if p.url != url {
                    let _ = v.load_url(&full);
                }
                let _ = v.set_bounds(bounds);
            }
        }
        p.url = url;
        p.titles = titles;
    });
    if let Some(e) = failed {
        crate::gui_log(&format!("preview: WebView2 unavailable: {e}"));
        a.toast("视频预览需要 Microsoft Edge WebView2 运行时，安装后重新打开应用即可");
    }
}

/// The page to show and its `#t=…` part: the selected video, or a grid of every video.
fn page_for(p: &mut Preview, a: &App, mode: &str) -> (String, String, Vec<String>) {
    let mut page = |local: &str| -> String {
        p.pages
            .entry(local.to_string())
            .or_insert_with(|| crate::videoproxy::register_page(&video_source_html(local)))
            .clone()
    };
    if mode == "grid" && a.videos.len() > 1 {
        let tiles: Vec<(String, String)> = a.videos.iter().map(|v| (page(&v.local), v.title.clone())).collect();
        let locals: Vec<String> = a.videos.iter().map(|v| v.local.clone()).collect();
        let url = match &p.grid {
            Some((l, u)) if *l == locals => u.clone(),
            _ => {
                let positions: Vec<f64> = a.videos.iter().map(|v| v.pos).collect();
                let u = crate::videoproxy::register_page(&grid_html(&tiles, &positions));
                p.grid = Some((locals, u.clone()));
                u
            }
        };
        return (url, "g=1".into(), a.videos.iter().map(|v| v.title.clone()).collect());
    }
    let v = &a.videos[a.video_sel.min(a.videos.len() - 1)];
    let at = if v.pos >= 0.0 {
        format!("t={:.1}&r=1", v.pos)
    } else {
        "r=1".into()
    };
    (page(&v.local), at, vec![v.title.clone()])
}

fn create(p: &mut Preview, hwnd: isize, url: &str, bounds: wry::Rect) -> wry::Result<wry::WebView> {
    use wry::WebViewBuilderExtWindows;
    let ctx = p
        .context
        .get_or_insert_with(|| wry::WebContext::new(Some(crate::app::data_dir().join("webview2"))));
    let parent = Parent(hwnd);
    wry::WebViewBuilder::new_with_web_context(ctx)
        .with_url(url)
        .with_bounds(bounds)
        .with_focused(false)
        .with_autoplay(true)
        .with_devtools(false)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false)
        .with_background_color((5, 8, 15, 255))
        // only our own proxy pages; nothing opens new windows
        .with_navigation_handler(|u| u.starts_with("http://127.0.0.1:"))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .build_as_child(&parent)
}

/// Keep the picture in step with the task.
pub fn sync(title: &str, seconds: f64) {
    P.with(|p| {
        let p = p.borrow();
        let Some(v) = &p.view else { return };
        if let Some(i) = p.titles.iter().position(|t| t == title) {
            let js = if p.titles.len() > 1 {
                format!("window.cxSyncTile && cxSyncTile({i},{seconds:.1})")
            } else {
                format!("window.cxSync && cxSync({seconds:.1})")
            };
            let _ = v.evaluate_script(&js);
        }
    });
}

/// Pause or resume the picture with the run.
pub fn pause(paused: bool) {
    P.with(|p| {
        if let Some(v) = &p.borrow().view {
            let _ = v.evaluate_script(&format!("window.cxPause && cxPause({paused})"));
        }
    });
}

pub fn shutdown() {
    P.with(|p| {
        let mut p = p.borrow_mut();
        p.poll = None;
        p.view = None;
    });
}

/// Restoring from the taskbar does not go through our code: watch for the minimized state
/// changing (no video decoding while minimized, a fresh view when back).
fn start_poll() {
    P.with(|p| {
        let mut p = p.borrow_mut();
        if p.poll.is_some() {
            return;
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(400), || {
            crate::app::with_app(|a| {
                let h = crate::hwnd(a);
                let now = h != 0 && iconic(h);
                if P.with(|p| p.borrow().iconic) != now {
                    show(a);
                }
            });
        });
        p.poll = Some(t);
    });
}

fn iconic(hwnd: isize) -> bool {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(hwnd as _) != 0 }
}

struct Parent(isize);

impl wry::raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError> {
        use wry::raw_window_handle::{HandleError, RawWindowHandle, Win32WindowHandle, WindowHandle};
        let h = std::num::NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        // SAFETY: the main window outlives the preview (dropped in shutdown / when hidden)
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(h))) })
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// Muted, read-only preview page (controller.video_source_html). It does not give up on an
/// error: retries with growing waits (2, 4, 8, 16, 30 s), reopens at the task's position, reloads
/// after a long stall, and after 3 failures in a row tells the proxy (/f/…) so the app fetches a
/// fresh video address.
pub fn video_source_html(source: &str) -> String {
    let src = esc(source);
    format!(
        r##"<!doctype html><html><head><meta charset="utf-8"><meta name="referrer" content="unsafe-url">
<style>html,body{{width:100%;height:100%;margin:0;background:#05080f;overflow:hidden}}
body{{pointer-events:none;user-select:none}}
video{{position:fixed;inset:0;width:100%;height:100%;object-fit:contain;background:#05080f;pointer-events:none}}
#note{{position:fixed;inset:0;display:none;align-items:center;justify-content:center;color:#8e9bb3;font:14px "Segoe UI","Microsoft YaHei UI",sans-serif}}
</style></head><body><video id="preview" autoplay muted playsinline disablepictureinpicture
disableremoteplayback controlslist="nodownload noplaybackrate nofullscreen">
<source id="src" src="{src}"></video><div id="note"></div><script>
const player=document.getElementById('preview'); player.muted=true;
const source=document.getElementById('src'); const base=source.getAttribute('src');
const note=document.getElementById('note');
const hash=new URLSearchParams(location.hash.slice(1));
const rate=Math.min(4,Math.max(0.5,parseFloat(hash.get('r'))||1));
let wanted=parseFloat(hash.get('t')); let paused=hash.get('p')==='1'; let tries=0; let timer=null; let lastMove=Date.now();
const show=t=>{{note.textContent=t||'';note.style.display=t?'flex':'none';}};
const seekTo=t=>{{if(!(t>=0)||!isFinite(player.duration))return;player.currentTime=Math.min(t,Math.max(0,player.duration-0.5));}};
const play=()=>{{if(!paused)player.play().catch(()=>{{}});}};
player.addEventListener('loadedmetadata',()=>{{player.playbackRate=rate;seekTo(wanted);}});
player.addEventListener('canplay',play); player.addEventListener('loadeddata',play);
player.addEventListener('play',()=>{{if(paused)player.pause();}});
player.addEventListener('playing',()=>{{tries=0;show('');lastMove=Date.now();}});
player.addEventListener('timeupdate',()=>{{lastMove=Date.now();}});
window.cxSync=t=>{{wanted=t;if(player.readyState>=1&&Math.abs(player.currentTime-t)>4)seekTo(t);}};
window.cxPause=p=>{{paused=!!p;if(p)player.pause();else play();}};
function retry(){{
  if(timer)return;
  tries++;
  const wait=Math.min(30,2*Math.pow(2,Math.min(tries-1,4)));
  show(tries>=3?'视频暂时无法加载，正在重试…':'视频加载失败，正在重试…');
  if(tries===3)fetch(base.replace('/v/','/f/')).catch(()=>{{}});
  timer=setTimeout(()=>{{timer=null;source.src=base+'?n='+tries+'-'+Date.now();player.load();}},wait*1000);
}}
player.addEventListener('error',retry,true);
setInterval(()=>{{if(!paused&&!timer&&Date.now()-lastMove>25000&&player.readyState<3)retry();}},5000);
document.addEventListener('contextmenu',e=>e.preventDefault());
document.addEventListener('keydown',e=>{{e.preventDefault();e.stopPropagation();}},true);
</script></body></html>"##
    )
}

/// Grid mode: every video in its own tile, each an iframe of its own page (same origin), with
/// the title under it.
pub fn grid_html(tiles: &[(String, String)], positions: &[f64]) -> String {
    let cols = (tiles.len() as f64).sqrt().ceil().max(1.0) as usize;
    let mut cells = String::new();
    for (i, (url, title)) in tiles.iter().enumerate() {
        let path = url.split_once("/p/").map(|(_, t)| format!("/p/{t}")).unwrap_or_default();
        let pos = positions.get(i).copied().unwrap_or(-1.0);
        let at = if pos >= 0.0 { format!("t={pos:.1}&r=1") } else { "r=1".into() };
        cells.push_str(&format!(
            r#"<div class="tile"><iframe id="f{i}" src="{}#{at}"></iframe><div class="name">{}</div></div>"#,
            esc(&path),
            esc(title)
        ));
    }
    format!(
        r##"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{width:100%;height:100%;margin:0;background:#05080f;overflow:hidden;user-select:none}}
#g{{position:fixed;inset:0;display:grid;grid-template-columns:repeat({cols},1fr);gap:6px;padding:6px;box-sizing:border-box}}
.tile{{position:relative;display:flex;flex-direction:column;min-height:0;min-width:0}}
iframe{{flex:1;border:0;width:100%;min-height:0;pointer-events:none;border-radius:6px;background:#05080f}}
.name{{color:#d7e0ee;font:12px "Segoe UI","Microsoft YaHei UI",sans-serif;padding:4px 2px 0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}
</style></head><body><div id="g">{cells}</div><script>
const paused=new URLSearchParams(location.hash.slice(1)).get('p')==='1';
const frames=[...document.querySelectorAll('iframe')];
const call=(f,fn,arg)=>{{try{{const w=f.contentWindow;if(w&&w[fn])w[fn](arg);}}catch(e){{}}}};
if(paused)frames.forEach(f=>f.addEventListener('load',()=>call(f,'cxPause',true)));
window.cxSyncTile=(i,t)=>{{if(frames[i])call(frames[i],'cxSync',t);}};
window.cxPause=p=>frames.forEach(f=>call(f,'cxPause',p));
document.addEventListener('contextmenu',e=>e.preventDefault());
document.addEventListener('keydown',e=>{{e.preventDefault();e.stopPropagation();}},true);
</script></body></html>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_escape_addresses_and_titles() {
        let h = video_source_html("http://127.0.0.1:1/v/a\"b");
        assert!(h.contains("/v/a&quot;b") && !h.contains("a\"b"));
        let g = grid_html(
            &[
                ("http://127.0.0.1:1/p/x".into(), "<b>课</b>".into()),
                ("http://127.0.0.1:1/p/y".into(), "二".into()),
            ],
            &[12.0],
        );
        assert!(g.contains("src=\"/p/x#t=12.0&r=1\"") && g.contains("src=\"/p/y#r=1\""));
        assert!(g.contains("&lt;b&gt;课") && g.contains("repeat(2,1fr)"));
    }
}
