//! A made-up run for the promo videos and screenshots (cargo feature `promo`, never in a release).
//!
//! `run::run` and `courses::list_courses` hand over to this module in promo builds, so the desktop
//! window and the phone app go through their real event paths while nothing touches the network:
//! no login, no account, made-up courses. promo/record.py and promo/phone_record.py record it.
//!
//! The video preview points at promo/lecture.py's made-up lectures through a cldisk address: on the
//! desktop the promo build's test origin (XXTPLUS_TEST_ORIGIN) sends it to the recorder's local file
//! server, on the phone the emulator's HTTP proxy does (promo/phone_record.py).

use crate::chaoxing::progress;
use crate::event::{self, Event};
use serde_json::{json, Value};

/// Promo builds play the made-up run unless `XXTPLUS_PROMO=off` (so the mock-server tests still
/// work with `--features promo`).
pub fn active() -> bool {
    std::env::var("XXTPLUS_PROMO").map_or(true, |v| v != "off")
}

/// The answer-source page's model list (no request to the AI provider).
pub fn models() -> Vec<String> {
    std::thread::sleep(std::time::Duration::from_millis(700));
    vec!["deepseek-chat".into(), "deepseek-reasoner".into()]
}

/// The courses 识别课程 finds.
pub const COURSES: [(&str, &str, &str); 3] = [
    ("大学物理（上）", "李明远", "2026 秋季学期"),
    ("大学英语（二）", "陈思雨", "2026 秋季学期"),
    ("马克思主义基本原理", "王建国", "2026 秋季学期"),
];

pub fn list_courses() -> Value {
    // the real call takes a moment (login + course page)
    crate::stop::sleep(1.2);
    let courses: Vec<Value> = COURSES
        .iter()
        .enumerate()
        .map(|(i, (title, teacher, desc))| {
            json!({"courseId": format!("{}", 260100 + i), "clazzId": format!("{}", 880200 + i),
                   "title": title, "teacher": teacher, "desc": desc})
        })
        .collect();
    json!({"ok": true, "courses": courses})
}

/// The quiz shown in the answer panel: two answers from the question bank, two from AI.
pub fn questions(filled: bool) -> Vec<Value> {
    let q = [
        ("single", "静电平衡状态下的导体，其内部场强为", "A. 处处为零\nB. 处处相等且不为零\nC. 由表面电荷分布决定\nD. 与外电场方向相同", "A", "tiku"),
        ("judgement", "导体处于静电平衡时，导体是一个等势体。", "", "true", "tiku"),
        ("multiple", "关于静电屏蔽，下列说法正确的是", "A. 空腔导体可以屏蔽外电场\nB. 接地的空腔导体可以屏蔽内部电荷的电场\nC. 屏蔽效果与导体厚度成正比\nD. 高压带电作业服利用了静电屏蔽", "ABD", "ai"),
        ("single", "孤立导体球带电后，电荷分布在", "A. 球心附近\nB. 整个球体内均匀分布\nC. 导体球的外表面\nD. 球体内部靠近表面处", "C", "ai"),
    ];
    q.iter()
        .enumerate()
        .map(|(i, (kind, title, options, answer, origin))| {
            json!({"index": i + 1, "type": kind, "title": title, "options": options,
                   "answer": if filled { *answer } else { "" }, "source": "cover",
                   "origin": if filled { *origin } else { "" }})
        })
        .collect()
}

fn lecture(clip: &str) -> String {
    // the phone only plays 学习通 / cldisk addresses (RunScreen.allowedVideo): phone_record.py points
    // the emulator's HTTP proxy at its lecture server; the desktop's test origin does the same
    if cfg!(target_os = "android") {
        format!("http://s1.cldisk.com/promo/{clip}.mp4")
    } else {
        format!("https://s1.cldisk.com/promo/{clip}.mp4")
    }
}

fn preview(title: &str, clip: &str) {
    let source = lecture(clip);
    event::emit(Event::VideoPreview {
        source: source.clone(),
        title: title.to_string(),
        sources: vec![source],
        message: String::new(),
    });
}

fn work(phase: &str, filled: bool) {
    let mut data = json!({"phase": phase, "title": "3.2 章节检测"});
    if phase == "questions" || phase == "filled" {
        data["cover_rate"] = json!(if filled { 100 } else { 0 });
        data["submit"] = json!(true);
        data["questions"] = Value::Array(questions(filled));
    }
    event::emit(Event::WorkPreview {
        phase: phase.to_string(),
        data,
    });
}

/// Waits like the real run (pauses hold it); false once the app stopped the run.
fn nap(secs: f64) -> bool {
    crate::pause::wait_if_paused();
    crate::stop::sleep(secs)
}

/// About 40 s of a run at screen-recording speed, then the last video plays on (with a network
/// drop and recovery) until the app stops it. Returns the "stopped" exit code.
pub fn run() -> i32 {
    let stopped = crate::run::EXIT_STOPPED;
    crate::info!("登录成功：张**");
    if !nap(0.5) {
        return stopped;
    }
    crate::info!("开始学习课程: 大学物理（上）");
    crate::info!("3 门课程，18 个未完成章节已开放；视频一次播放一个");
    if !nap(0.6) {
        return stopped;
    }
    crate::info!("当前章节: 2.4 高斯定理的应用");
    let (done, total) = ("2.4 高斯定理的应用.mp4", 612.0);
    crate::info!("开始任务: {done}, 总时长: {total}s, 已进行: 508s");
    preview(done, "gauss");
    for k in 0..26 {
        progress(done, 508.0 + k as f64 * 4.0, total);
        if !nap(0.25) {
            return stopped;
        }
    }
    progress(done, total, total);
    crate::success!("任务完成: {done}");
    if !nap(0.7) {
        return stopped;
    }
    crate::info!("当前章节: 3.2 静电场中的导体");
    crate::info!("开始任务: 3.1 课件《静电场》.pdf");
    if !nap(0.9) {
        return stopped;
    }
    crate::success!("任务完成: 3.1 课件《静电场》.pdf");
    if !nap(0.4) {
        return stopped;
    }
    crate::info!("开始任务: 3.2 章节检测");
    crate::info!("章节检测 3.2：共 4 题，正在查找答案");
    work("questions", false);
    if !nap(2.2) {
        return stopped;
    }
    work("filled", true);
    crate::info!("章节检测 3.2：4 题全部找到答案（题库 2 题，AI 2 题），正在提交");
    if !nap(3.5) {
        return stopped;
    }
    work("submitted", true);
    crate::success!("任务完成: 3.2 章节检测");
    crate::info!("章节检测 3.2：成绩 100 分");
    if !nap(1.5) {
        return stopped;
    }
    let (name, total) = ("3.2 导体的静电平衡.mp4", 754.0);
    crate::info!("开始任务: {name}, 总时长: {total}s, 已进行: 0s");
    preview(name, "conductor");
    let (mut pos, mut tick) = (0.0f64, 0u32);
    loop {
        tick += 1;
        let offline = (14..30).contains(&tick); // the network drop: no progress meanwhile
        if !offline {
            pos = (pos + 2.0).min(total);
        }
        progress(name, pos, total);
        match tick {
            8 => crate::info!("视频进度已同步：{name}"),
            14 => crate::warn!("网络连接中断，等待网络恢复后继续…"),
            24 => crate::warn!("仍在等待网络恢复（已等待约 2 分钟）"),
            30 => crate::info!("网络已恢复（中断约 162 秒），继续任务"),
            _ => {}
        }
        if !nap(0.5) {
            return stopped;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn courses_look_like_the_real_list() {
        let v = list_courses();
        assert_eq!(v["ok"], true);
        let courses = v["courses"].as_array().unwrap();
        assert_eq!(courses.len(), COURSES.len());
        for c in courses {
            for k in crate::courses::COURSE_KEYS {
                assert!(c[k].as_str().is_some_and(|s| !s.is_empty()), "{k}");
            }
        }
    }

    #[test]
    fn quiz_has_answers_only_when_filled() {
        assert!(questions(false).iter().all(|q| q["answer"] == ""));
        assert!(questions(true).iter().all(|q| q["answer"] != "" && q["origin"] != ""));
    }
}
