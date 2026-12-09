//! Task points this program does not complete, reported for manual completion (api/manual.py).
//!
//! Two steps so that few reminders become popups: `report` only says "可能需要手动，正在确认"
//! (the event carries `checking`); the scheduler looks again (`scheduler::settle_manual`) and then
//! `dismiss`es or `confirm`s. `urgent` reminders skip the first step.

use crate::decode::Obj;
use crate::event::{self, Event};
use crate::notification::Notifier;
use crate::util::get_str;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const KIND_LABELS: &[(&str, &str)] = &[
    ("document", "文档 / 课件"),
    ("read", "阅读"),
    ("live", "直播"),
    ("questionnaire", "问卷"),
    ("survey", "问卷"),
    ("insertsurvey", "问卷"),
    ("vote", "投票"),
    ("bbs", "讨论"),
    ("insertbbs", "讨论"),
    ("topic", "讨论"),
    ("hyperlink", "链接"),
    ("insertbook", "图书"),
    ("insertimage", "图片"),
    ("work", "作业"),
    ("homework", "作业"),
    ("exam", "考试"),
    ("test", "测验"),
    ("quiz", "测验"),
    ("insertdoc", "文档 / 课件"),
    ("insertpdf", "文档 / 课件"),
    ("insertppt", "文档 / 课件"),
    ("text", "文字内容"),
    ("inserttext", "文字内容"),
    ("richtext", "文字内容"),
    ("link", "链接"),
    ("insertlink", "链接"),
    ("flash", "动画"),
    ("insertflash", "动画"),
    ("audio", "音频"),
    ("insertaudio", "音频"),
    ("signin", "签到"),
    ("sign", "签到"),
    ("evaluation", "评价"),
    ("insertevaluation", "评价"),
    ("workid-closed", "章节检测（已截止或未到作答时间）"),
    ("quiz-open", "随堂练习（正在进行，请尽快完成）"),
    ("captcha", "视频需要验证（请到学习通打开播放一下）"),
    ("task-open", "课堂任务（进行中）"),
    ("workid-empty", "章节检测（没有读到题目）"),
    ("workid-error", "章节检测（程序做不了，请手动完成）"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub course: String,
    pub chapter: String,
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Pending {
    pub item: Item,
    pub course: Obj,
    pub point: Obj,
    pub job: Obj,
}

struct State {
    seen: HashSet<String>,
    items: Vec<Item>,
    pending: BTreeMap<String, Pending>,
    order: Vec<String>,
    notifier: Option<Notifier>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    Mutex::new(State {
        seen: HashSet::new(),
        items: Vec::new(),
        pending: BTreeMap::new(),
        order: Vec::new(),
        notifier: None,
    })
});

pub fn set_notifier(n: Option<Notifier>) {
    STATE.lock().notifier = n;
}

pub fn reset() {
    let mut s = STATE.lock();
    s.seen.clear();
    s.items.clear();
    s.pending.clear();
    s.order.clear();
}

pub fn kind_label(job: &Obj) -> String {
    let fl = get_str(job, "file_label");
    if !fl.is_empty() {
        return fl;
    }
    let mut kind = get_str(job, "card_type");
    if kind.is_empty() {
        kind = get_str(job, "type");
    }
    let kind = kind.to_lowercase();
    if let Some((_, l)) = KIND_LABELS.iter().find(|(k, _)| *k == kind) {
        return l.to_string();
    }
    if let Some((_, l)) = KIND_LABELS.iter().find(|(k, _)| kind.contains(k)) {
        return l.to_string();
    }
    if !kind.is_empty() && kind != "other" {
        format!("其他内容（{kind}）")
    } else {
        "其他内容".into()
    }
}

fn what(i: &Item) -> String {
    if i.name.is_empty() {
        i.kind.clone()
    } else {
        format!("{}「{}」", i.kind, i.name)
    }
}

fn emit(i: &Item, resolved: bool, checking: bool) {
    event::emit(Event::ManualTask {
        course: i.course.clone(),
        chapter: i.chapter.clone(),
        kind: i.kind.clone(),
        name: i.name.clone(),
        resolved,
        checking,
    });
}

fn point_id(point: &Obj) -> String {
    match point.get("id") {
        Some(v) => crate::util::py_str(v),
        None => get_str(point, "title"),
    }
}

pub fn key(course: &Obj, point: &Obj, job: &Obj) -> String {
    let t = job
        .get("type")
        .map(|v| if v.is_null() { "None".to_string() } else { crate::util::py_str(v) })
        .unwrap_or_else(|| "None".into());
    format!(
        "{}/{}/{}/{}",
        get_str(course, "courseId"),
        point_id(point),
        get_str(job, "jobid"),
        t
    )
}

/// One task point that may need the user (once per task point per run).
pub fn report(course: &Obj, point: &Obj, job: &Obj, urgent: bool) {
    let k = key(course, point, job);
    let mut name = get_str(job, "name");
    if name.is_empty() {
        name = get_str(job, "title");
    }
    let item = Item {
        course: get_str(course, "title"),
        chapter: get_str(point, "title"),
        kind: kind_label(job),
        name: name.trim().to_string(),
    };
    {
        let mut s = STATE.lock();
        if !s.seen.insert(k.clone()) {
            return;
        }
        s.order.push(k.clone());
        s.pending.insert(
            k.clone(),
            Pending {
                item: item.clone(),
                course: course.clone(),
                point: point.clone(),
                job: job.clone(),
            },
        );
    }
    if urgent {
        confirm(&k);
        return;
    }
    info!("可能需要手动完成，正在确认：{}（{} / {}）", what(&item), item.course, item.chapter);
    emit(&item, false, true);
}

/// What is being looked at again (for one chapter when `course` and `point` are given), in report order.
pub fn pending(filter: Option<(&Obj, &Obj)>) -> Vec<(String, Pending)> {
    let s = STATE.lock();
    s.order
        .iter()
        .filter_map(|k| s.pending.get(k).map(|p| (k.clone(), p.clone())))
        .filter(|(_, p)| match filter {
            None => true,
            Some((c, pt)) => p.course.get("courseId") == c.get("courseId") && p.point.get("id") == pt.get("id"),
        })
        .collect()
}

/// Still there after looking again: popup / push / summary.
pub fn confirm(k: &str) {
    let (item, notifier) = {
        let mut s = STATE.lock();
        let Some(p) = s.pending.remove(k) else { return };
        s.items.push(p.item.clone());
        (p.item, s.notifier.clone())
    };
    let w = what(&item);
    warn!("需要手动完成：{}（{} / {}），程序无法自动完成", w, item.course, item.chapter);
    emit(&item, false, false);
    if let Some(n) = notifier {
        n.send(&format!("chaoxing : 需要手动完成：{}\n{} / {}", w, item.course, item.chapter));
    }
}

pub fn confirm_all() {
    for (k, _) in pending(None) {
        confirm(&k);
    }
}

/// Gone after looking again: no reminder.
pub fn dismiss(k: &str) {
    let item = {
        let mut s = STATE.lock();
        match s.pending.remove(k) {
            Some(p) => p.item,
            None => return,
        }
    };
    info!("确认完毕，不需要手动处理：{}", what(&item));
    emit(&item, true, false);
}

/// The task was done after all: take its reminder back.
pub fn resolve(course: &Obj, name: &str) {
    let title = get_str(course, "title");
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let gone: Vec<Item> = {
        let mut s = STATE.lock();
        let mut gone: Vec<Item> = s.items.iter().filter(|i| i.course == title && i.name == name).cloned().collect();
        s.items.retain(|i| !(i.course == title && i.name == name));
        let keys: Vec<String> = s
            .pending
            .iter()
            .filter(|(_, p)| p.item.course == title && p.item.name == name)
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            if let Some(p) = s.pending.remove(&k) {
                gone.push(p.item);
            }
        }
        gone
    };
    for i in gone {
        info!("已自动完成，不再需要手动处理：{}「{}」", i.kind, i.name);
        emit(&i, true, false);
    }
}

pub fn items() -> Vec<Item> {
    STATE.lock().items.clone()
}

pub fn summary() -> String {
    let found = items();
    if found.is_empty() {
        return String::new();
    }
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for i in &found {
        match kinds.iter_mut().find(|(k, _)| *k == i.kind) {
            Some(slot) => slot.1 += 1,
            None => kinds.push((i.kind.clone(), 1)),
        }
    }
    let detail = kinds.iter().map(|(k, n)| format!("{k} {n} 项")).collect::<Vec<_>>().join("、");
    format!("有 {} 项内容需要手动完成（{}），请到学习通完成", found.len(), detail)
}

pub fn obj(v: Value) -> Obj {
    v.as_object().cloned().unwrap_or_default()
}
