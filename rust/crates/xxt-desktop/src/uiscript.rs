//! Test driver for screenshots (never used by people): `XXTPLUS_UI_SCRIPT` holds steps separated
//! by `;`, run one every 700 ms. Steps: `page=run|settings`, `section=<id>`, `theme=light|dark`,
//! `guide`, `guide-next`, `guide-close`, `dialog=courses|prompt|manual|close|update|picker`,
//! `close-dialogs`, `fake-run` (sample tasks, logs and a quiz), `snap=<file.png>`, `quit`.
//! Snapshots go to `XXTPLUS_SNAPSHOT_DIR`.

use crate::app::{with_app, App};
use crate::*;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::time::Duration;

pub fn start() {
    let Ok(script) = std::env::var("XXTPLUS_UI_SCRIPT") else { return };
    let steps: Vec<String> = script.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    run(steps, 0);
}

fn run(steps: Vec<String>, i: usize) {
    if i >= steps.len() {
        return;
    }
    let step = steps[i].clone();
    // wait=<ms>: a longer pause before this step's successor
    let delay = steps
        .get(i.wrapping_sub(1))
        .and_then(|p| p.strip_prefix("wait="))
        .and_then(|v| v.parse().ok())
        .unwrap_or(700);
    slint::Timer::single_shot(Duration::from_millis(delay), move || {
        with_app(move |a| do_step(a, &step));
        run(steps, i + 1);
    });
}

fn ss(s: &str) -> SharedString {
    SharedString::from(s)
}

pub(crate) fn do_step(a: &mut App, step: &str) {
    let c = a.w.global::<Ctl>();
    let (k, v) = step.split_once('=').unwrap_or((step, ""));
    match k {
        "page" => c.set_page(ss(v)),
        "section" => c.invoke_pick_section(ss(v)),
        "theme" => c.invoke_set_pref(ss("ui/theme"), ss(v)),
        "guide" => c.invoke_restart_guide(),
        "guide-next" => c.invoke_guide_next(),
        "guide-close" => c.set_guide_open(false),
        "more" => c.invoke_toggle_more(),
        "dialog" => match v {
            "courses" => {
                let items = vec![
                    CourseItem {
                        id: ss("228000001"),
                        clazz: ss("9001"),
                        title: ss("大学英语（二）"),
                        teacher: ss("王老师"),
                        picked: true,
                    },
                    CourseItem {
                        id: ss("228000002"),
                        clazz: ss("9002"),
                        title: ss("高等数学 A"),
                        teacher: ss("李老师"),
                        picked: false,
                    },
                    CourseItem {
                        id: ss("228000003"),
                        clazz: ss("9003"),
                        title: ss("中国近现代史纲要"),
                        teacher: ss(""),
                        picked: false,
                    },
                ];
                c.set_courses(ModelRc::new(VecModel::from(items)));
                c.set_courses_select(true);
                c.set_courses_picked(1);
                c.set_courses_open(true);
            }
            "prompt" => {
                c.set_prompt_text(ss("大模型连接检查失败：401 API Key 无效。是否继续运行？(Y/n)"));
                c.set_prompt_countdown(57);
                c.set_prompt_open(true);
            }
            "manual" => {
                let items = vec![
                    ManualItem {
                        course: ss("大学英语（二）"),
                        chapter: ss("1.2 Reading"),
                        kind: ss("讨论"),
                        name: ss("Unit 1 讨论"),
                    },
                    ManualItem {
                        course: ss("高等数学 A"),
                        chapter: ss("2.1 导数"),
                        kind: ss("问卷"),
                        name: ss("课前调查"),
                    },
                ];
                c.set_manual_items(ModelRc::new(VecModel::from(items)));
                c.set_manual_countdown(48);
                c.set_manual_open(true);
            }
            "close" => c.set_close_open(true),
            "update" => {
                c.set_update_version(ss("1.3.7"));
                c.set_update_notes(ss("解决了一些已知问题。"));
                c.set_update_open(true);
            }
            "picker" => c.invoke_open_picker(false),
            _ => {}
        },
        "close-dialogs" => {
            c.set_courses_open(false);
            c.set_prompt_open(false);
            c.set_manual_open(false);
            c.set_close_open(false);
            c.set_update_open(false);
            c.set_picker_open(false);
        }
        "fake-run" => fake_run(a),
        "start" => c.invoke_start(),
        "panel" => c.invoke_show_panel(v == "work"),
        "snap" => snap(a, v),
        "winsnap" => winsnap(a, v),
        "quit" => crate::quit(a),
        _ => {}
    }
}

fn fake_run(a: &mut App) {
    let c = a.w.global::<Ctl>();
    c.set_running(true);
    c.set_status(ss("正在运行"));
    c.set_status_kind(ss("running"));
    c.set_current_course(ss("大学英语（二）"));
    c.set_current_chapter(ss("1.2 Reading and Writing"));
    c.set_completed_count(7);
    c.set_elapsed(ss("12:34"));
    let tasks = vec![
        TaskItem {
            name: ss("Unit 1 Video.mp4"),
            status: ss("running"),
            percent: 42,
            done: ss("05:02"),
            total: ss("12:00"),
        },
        TaskItem {
            name: ss("课件 PPT"),
            status: ss("done"),
            percent: 100,
            done: ss(""),
            total: ss(""),
        },
        TaskItem {
            name: ss("章节检测"),
            status: ss("pending"),
            percent: 100,
            done: ss(""),
            total: ss(""),
        },
    ];
    c.set_tasks(ModelRc::new(VecModel::from(tasks)));
    let logs = vec![
        LogLine {
            level: ss("INFO"),
            time: ss("10:01:02"),
            message: ss("任务进程已启动。"),
        },
        LogLine {
            level: ss("SUCCESS"),
            time: ss("10:01:05"),
            message: ss("登录成功"),
        },
        LogLine {
            level: ss("INFO"),
            time: ss("10:01:07"),
            message: ss("开始任务: Unit 1 Video.mp4"),
        },
        LogLine {
            level: ss("WARNING"),
            time: ss("10:02:11"),
            message: ss("章节未开放，稍后重试"),
        },
    ];
    c.set_logs(ModelRc::new(VecModel::from(logs)));
    let qs = vec![
        QuestionItem {
            index: 1,
            qtype: ss("单选题"),
            title: ss("Which word means \"happy\"?"),
            options: ss("A. sad\nB. glad\nC. angry"),
            answer: ss("B"),
            source: ss("cover"),
            origin: ss("tiku"),
        },
        QuestionItem {
            index: 2,
            qtype: ss("判断题"),
            title: ss("The passage is about travel."),
            options: ss(""),
            answer: ss("错误"),
            source: ss("cover"),
            origin: ss("ai"),
        },
        QuestionItem {
            index: 3,
            qtype: ss("填空题"),
            title: ss("Fill in: I ___ a student."),
            options: ss(""),
            answer: ss(""),
            source: ss(""),
            origin: ss(""),
        },
    ];
    c.set_work_title(ss("1.2 章节检测"));
    c.set_work_status(ss("正在查找答案"));
    c.set_work_phase(ss("questions"));
    c.set_work_questions(ModelRc::new(VecModel::from(qs)));
    c.set_work_count(2);
    c.set_work_index(1);
}

fn snap(a: &App, file: &str) {
    let dir = std::env::var_os("XXTPLUS_SNAPSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    match a.w.window().take_snapshot() {
        Ok(buf) => {
            let path = dir.join(file);
            let f = std::fs::File::create(&path).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(f), buf.width(), buf.height());
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let _ = w.write_image_data(buf.as_bytes());
            crate::gui_log(&format!("snapshot {}", path.display()));
        }
        Err(e) => crate::gui_log(&format!("snapshot failed: {e}")),
    }
}

/// The real window with its child windows (the WebView2 preview), via PrintWindow.
fn winsnap(a: &App, file: &str) {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::PrintWindow;
    const PW_RENDERFULLCONTENT: u32 = 2;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
    let dir = std::env::var_os("XXTPLUS_SNAPSHOT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    let hwnd = crate::hwnd(a) as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let mut r = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let wdc = GetDC(hwnd);
        let dc = CreateCompatibleDC(wdc);
        let bmp = CreateCompatibleBitmap(wdc, w, h);
        let old = SelectObject(dc, bmp as _);
        let ok = PrintWindow(hwnd, dc, PW_RENDERFULLCONTENT) != 0;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut px = vec![0u8; (w * h * 4) as usize];
        GetDIBits(dc, bmp, 0, h as u32, px.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        DeleteObject(bmp as _);
        DeleteDC(dc);
        ReleaseDC(hwnd, wdc);
        for p in px.chunks_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        let path = dir.join(file);
        let f = std::fs::File::create(&path).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let _ = wr.write_image_data(&px);
        crate::gui_log(&format!("winsnap {} ok={ok}", path.display()));
    }
}
