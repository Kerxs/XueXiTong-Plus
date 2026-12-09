//! Chapter scheduling (main.py: process_job, process_chapter, JobProcessor).
//!
//! Chapters go through a priority queue (by index) to `jobs` worker threads. A failing chapter is
//! retried (5 tries), then after logging in again (5 more), then the run stops — unless every try
//! failed the same way on a chapter test, which is left to the user. Network outages do not use a
//! try. Captchas that cannot be passed cool down, log in again and restart the chapter (3 per
//! run). Chapters 学习通 has not opened yet wait until the earlier ones of their course are done.
//! Videos / audio / live streams play one at a time (MEDIA_LOCK) unless `parallel_media`.

use crate::chaoxing::{Chaoxing, StudyResult};
use crate::decode::Obj;
use crate::error::{Result, TaskError};
use crate::live::{self, Live, LiveResult};
use crate::util::{get_bool, get_str};
use crate::{manual, net, pause, stop, telemetry};
use once_cell::sync::Lazy;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Tries per chapter before logging in again (rules `chapter.max_tries`, 5).
pub fn max_tries() -> u32 {
    crate::rules::u32_or("chapter.max_tries", 5).max(1)
}
/// Seconds to wait after a captcha that cannot be passed (rules `captcha.cooldown`, 30).
pub fn captcha_cooldown() -> u32 {
    crate::rules::u32_or("captcha.cooldown", 30)
}
/// Captcha restarts per run (rules `captcha.max_restarts`, 3).
pub fn max_captcha_restarts() -> u32 {
    crate::rules::u32_or("captcha.max_restarts", 3)
}
/// At most one relogin per this many seconds for manual reminders (rules `manual.relogin_every`).
pub fn manual_relogin_every() -> f64 {
    crate::rules::f64_or("manual.relogin_every", 600.0)
}
pub const LIVE_CONFIRM_WAITS: [f64; 3] = [0.0, 5.0, 10.0];

/// Settings of a run that decide what is automated ([common]).
#[derive(Debug, Clone)]
pub struct RunSettings {
    pub auto_documents: bool,
    pub auto_live: bool,
    pub parallel_media: bool,
    pub jobs: usize,
    /// "retry" | "ask" | "continue"
    pub notopen_action: String,
    pub retry_interval: f64,
    pub use_cookies: bool,
}

impl Default for RunSettings {
    fn default() -> Self {
        RunSettings {
            auto_documents: true,
            auto_live: true,
            parallel_media: false,
            jobs: 4,
            notopen_action: "retry".into(),
            retry_interval: 5.0,
            use_cookies: false,
        }
    }
}

static MEDIA_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

pub fn automated(job: &Obj, s: &RunSettings) -> bool {
    match get_str(job, "type").as_str() {
        "video" | "workid" => true,
        "document" => s.auto_documents,
        "live" => s.auto_live,
        _ => false,
    }
}

fn is_media(job: &Obj) -> bool {
    matches!(get_str(job, "type").as_str(), "video" | "live")
}

/// One task point. Media wait for their turn unless `parallel_media`.
pub fn process_job(cx: &Chaoxing, s: &RunSettings, course: &Obj, job: &mut Obj, info: &Obj, point: &Obj) -> Result<StudyResult> {
    if is_media(job) && !s.parallel_media && automated(job, s) {
        let _g = MEDIA_LOCK.lock();
        return process_job_inner(cx, s, course, job, info, point);
    }
    process_job_inner(cx, s, course, job, info, point)
}

fn process_job_inner(cx: &Chaoxing, s: &RunSettings, course: &Obj, job: &mut Obj, info: &Obj, point: &Obj) -> Result<StudyResult> {
    pause::wait_if_paused();
    if stop::requested() {
        return Err(TaskError::RunStopped("运行已停止".into()));
    }
    if !automated(job, s) {
        manual::report(course, point, job, false);
        return Ok(StudyResult::Success);
    }
    let title = get_str(course, "title");
    match get_str(job, "type").as_str() {
        "video" => {
            trace!("识别到视频任务, 任务章节: {} 任务ID: {}", title, get_str(job, "jobid"));
            let media = get_str(job, "media");
            let result = if media == "Video" || media == "Audio" {
                cx.study_video(course, job, &media)?
            } else {
                let r = cx.study_video(course, job, "Video")?;
                if r.is_failure() {
                    warn!("无法从任务卡片判断是视频还是音频，视频方式失败，正在尝试按音频处理");
                    cx.study_video(course, job, "Audio")?
                } else {
                    r
                }
            };
            if result.is_failure() {
                warn!("出现异常任务 -> 任务章节: {} 任务ID: {}, 已跳过", title, get_str(job, "jobid"));
            } else {
                manual::resolve(course, &get_str(job, "name"));
            }
            Ok(result)
        }
        "document" => {
            trace!("识别到文档任务, 任务章节: {} 任务ID: {}", title, get_str(job, "jobid"));
            let r = cx.study_document(course, job)?;
            if r.is_failure() {
                warn!("课件「{}」未能自动完成，已加入需要手动完成的列表", get_str(job, "name"));
                manual::report(course, point, job, false);
                return Ok(StudyResult::Success);
            }
            let label = get_str(job, "file_label");
            info!(
                "已完成{}: {}",
                if label.is_empty() { "课件".to_string() } else { label },
                get_str(job, "name")
            );
            Ok(r)
        }
        "workid" => {
            trace!("识别到章节检测任务, 任务章节: {}", title);
            let r = cx.study_work(course, job, info)?;
            if r == StudyResult::NeedsUser {
                let mut j = job.clone();
                let problem = {
                    let p = get_str(job, "work_problem");
                    if p.is_empty() {
                        "empty".to_string()
                    } else {
                        p
                    }
                };
                j.insert("card_type".into(), json!(format!("workid-{problem}")));
                manual::report(course, point, &j, false);
                return Ok(StudyResult::Success);
            }
            Ok(r)
        }
        "read" => {
            trace!("识别到阅读任务, 任务章节: {}", title);
            cx.study_read(course, job, info)
        }
        "live" => {
            trace!("识别到直播任务, 任务章节: {} 任务ID: {}", title, get_str(job, "jobid"));
            let name = {
                let n = get_str(job, "name");
                if n.is_empty() {
                    "直播".to_string()
                } else {
                    n
                }
            };
            let uid = match cx.get_uid() {
                Ok(u) => u,
                Err(e) => {
                    error!("处理直播任务时出错: {}: {}", e.kind(), e);
                    return Ok(StudyResult::Error);
                }
            };
            let mut lv = Live::new(
                job.clone(),
                uid,
                get_str(course, "clazzId"),
                get_str(info, "knowledgeid"),
                get_str(course, "courseId"),
            );
            let jref = job.clone();
            let passed = || cx.card_passed(course, &jref);
            let status_ok = lv.get_status().is_some();
            let result = if status_ok {
                live::run_live(&mut lv, Some(&passed), &|secs| stop::sleep(secs))
            } else {
                warn!("读不到直播「{}」的状态（可能还没开始、已结束或没有回放）", lv.name);
                LiveResult::Unavailable
            };
            let started = status_ok;
            let outcome;
            let ret = match result {
                LiveResult::Done => {
                    outcome = if live_confirmed(cx, course, job, &lv) {
                        "任务完成"
                    } else {
                        "任务待确认"
                    };
                    Ok(StudyResult::Success)
                }
                LiveResult::Stopped => {
                    outcome = "任务未完成";
                    Err(TaskError::RunStopped("运行已停止".into()))
                }
                LiveResult::Unavailable => {
                    outcome = "任务未完成";
                    manual::report(course, point, job, false);
                    Ok(StudyResult::Success)
                }
            };
            if started {
                info!("{}: {}", outcome, name);
            }
            ret
        }
        other => {
            error!("未知任务类型: {}", other);
            Ok(StudyResult::Error)
        }
    }
}

/// A live stream watched to its length: finished when 学习通 shows the card passed, or the card
/// cannot be read and every report was accepted.
pub fn live_confirmed(cx: &Chaoxing, course: &Obj, job: &Obj, lv: &Live) -> bool {
    let mut state = None;
    for wait in LIVE_CONFIRM_WAITS {
        if wait > 0.0 {
            stop::sleep(wait);
        }
        state = cx.card_state(course, job);
        if state != Some(false) {
            break;
        }
    }
    if state == Some(true) {
        return true;
    }
    if state.is_none() && lv.all_accepted {
        info!(
            "直播观看时长已全部提交: {}",
            if get_str(job, "name").is_empty() {
                "直播".to_string()
            } else {
                get_str(job, "name")
            }
        );
        return true;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterResult {
    Success,
    Error,
    NotOpen,
    Pending,
}

fn push_attempt(point: &mut Obj, attempt: Vec<String>) {
    let list = point.entry("_attempts").or_insert(json!([]));
    if let Some(a) = list.as_array_mut() {
        a.push(json!(attempt));
    }
}

/// One chapter: read its task points and do them.
pub fn process_chapter(cx: &Chaoxing, s: &RunSettings, course: &Obj, point: &mut Obj) -> Result<ChapterResult> {
    pause::wait_if_paused();
    let title = get_str(point, "title");
    info!("当前章节: {}", title);
    if get_bool(point, "has_finished") {
        info!("章节：{} 已完成所有任务点", title);
        return Ok(ChapterResult::Success);
    }
    crate::chaoxing::RateLimiter::new(0.0).limit(true, 0.0, 0.2);
    let (mut jobs, info) = cx.get_job_list(course, point)?;
    if get_bool(&info, "notOpen") {
        return Ok(ChapterResult::NotOpen);
    }
    if !s.parallel_media {
        jobs.sort_by_key(is_media);
    }
    let mut results = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for job in jobs.iter_mut() {
        let kind = get_str(job, "type");
        let auto = automated(job, s);
        let started = Instant::now();
        let result = process_job(cx, s, course, job, &info, point)?;
        telemetry::timing(
            &format!("task.{}", if auto { kind.as_str() } else { "other" }),
            started.elapsed().as_secs_f64(),
        );
        results.push(result);
        if !auto {
            telemetry::count("other.manual");
        } else if result.is_failure() {
            telemetry::count(&format!("{kind}.retry"));
            let kinds = point.entry("_failed_kinds").or_insert(json!([]));
            if let Some(a) = kinds.as_array_mut() {
                if !a.iter().any(|v| v.as_str() == Some(&kind)) {
                    a.push(json!(kind));
                }
            }
            failures.push(format!("{}|{}|{}", kind, get_str(job, "jobid"), get_str(job, "_work_err")));
            if kind == "workid" {
                point.insert("_failed_work".into(), Value::Object(job.clone()));
            }
        } else {
            telemetry::count(&format!("{kind}.ok"));
        }
    }
    if !failures.is_empty() {
        failures.sort();
        push_attempt(point, failures);
        return Ok(ChapterResult::Error);
    }
    if results.iter().any(|r| r.is_failure()) {
        return Ok(ChapterResult::Error);
    }
    Ok(ChapterResult::Success)
}

#[derive(Debug, Clone)]
pub struct ChapterTask {
    pub index: usize,
    pub point: Obj,
    pub course: Obj,
    pub result: ChapterResult,
    pub tries: u32,
    pub relogged: bool,
    pub last_error: String,
    seq: u64,
}

impl ChapterTask {
    pub fn new(index: usize, point: Obj, course: Obj) -> Self {
        ChapterTask {
            index,
            point,
            course,
            result: ChapterResult::Pending,
            tries: 0,
            relogged: false,
            last_error: String::new(),
            seq: 0,
        }
    }
    fn key(&self) -> String {
        format!("{}/{}", get_str(&self.course, "courseId"), get_str(&self.course, "clazzId"))
    }
}

struct Queued(ChapterTask);

impl PartialEq for Queued {
    fn eq(&self, o: &Self) -> bool {
        self.0.index == o.0.index && self.0.seq == o.0.seq
    }
}
impl Eq for Queued {}
impl PartialOrd for Queued {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Queued {
    // BinaryHeap is a max-heap: the smallest index first
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (o.0.index, o.0.seq).cmp(&(self.0.index, self.0.seq))
    }
}

#[derive(Default)]
struct Sched {
    queue: BinaryHeap<Queued>,
    retry: BinaryHeap<Queued>,
    unfinished: usize,
    held: BTreeMap<String, Vec<ChapterTask>>,
    active: BTreeMap<String, usize>,
    shutdown: bool,
    seq: u64,
}

pub struct JobProcessor {
    cx: Arc<Chaoxing>,
    s: RunSettings,
    tasks: Mutex<Vec<ChapterTask>>,
    sched: Mutex<Sched>,
    cv: Condvar,
    stop_reason: Mutex<String>,
    pub failed: Mutex<Vec<ChapterTask>>,
    relogin_lock: Mutex<Option<Instant>>,
    captcha_restarts: Mutex<u32>,
    manual_relogin_at: Mutex<Option<Instant>>,
    sched_lock: parking_lot::ReentrantMutex<()>,
}

impl JobProcessor {
    pub fn new(cx: Arc<Chaoxing>, tasks: Vec<ChapterTask>, s: RunSettings) -> Arc<Self> {
        let mut s = s;
        if s.jobs == 0 {
            s.jobs = 4;
        }
        Arc::new(JobProcessor {
            cx,
            s,
            tasks: Mutex::new(tasks),
            sched: Mutex::new(Sched::default()),
            cv: Condvar::new(),
            stop_reason: Mutex::new(String::new()),
            failed: Mutex::new(Vec::new()),
            relogin_lock: Mutex::new(None),
            captcha_restarts: Mutex::new(0),
            manual_relogin_at: Mutex::new(None),
            sched_lock: parking_lot::ReentrantMutex::new(()),
        })
    }

    pub fn stop_reason(&self) -> String {
        self.stop_reason.lock().clone()
    }

    fn stopping(&self) -> bool {
        !self.stop_reason.lock().is_empty() || stop::requested()
    }

    fn enqueue_locked(sched: &mut Sched, mut task: ChapterTask) {
        *sched.active.entry(task.key()).or_insert(0) += 1;
        sched.seq += 1;
        task.seq = sched.seq;
        sched.unfinished += 1;
        sched.queue.push(Queued(task));
    }

    fn release(&self, key: &str) {
        let _g = self.sched_lock.lock();
        let held = {
            let mut sc = self.sched.lock();
            let empty = sc.held.get(key).is_none_or(|h| h.is_empty());
            if empty || sc.active.get(key).copied().unwrap_or(0) > 0 || !self.stop_reason.lock().is_empty() {
                return;
            }
            sc.held.remove(key).unwrap_or_default()
        };
        let course = held[0].course.clone();
        let fresh: BTreeMap<String, Obj> = match self.cx.get_course_point(
            &get_str(&course, "courseId"),
            &get_str(&course, "clazzId"),
            &get_str(&course, "cpi"),
        ) {
            Ok(p) => p.points.into_iter().map(|pt| (get_str(&pt, "id"), pt)).collect(),
            Err(e) => {
                debug!("重新读取章节列表失败，按原来的章节信息继续: {}: {}", e.kind(), e);
                BTreeMap::new()
            }
        };
        let mut held = held;
        for t in held.iter_mut() {
            if let Some(p) = fresh.get(&get_str(&t.point, "id")) {
                t.point = p.clone();
            }
        }
        let any_open = held.iter().any(|t| !get_bool(&t.point, "need_unlock"));
        let (ready, rest): (Vec<ChapterTask>, Vec<ChapterTask>) = if any_open {
            held.into_iter().partition(|t| !get_bool(&t.point, "need_unlock"))
        } else {
            let mut it = held.into_iter();
            let first: Vec<ChapterTask> = it.next().into_iter().collect();
            (first, it.collect())
        };
        let mut sc = self.sched.lock();
        if !rest.is_empty() {
            sc.held.insert(key.to_string(), rest);
        }
        for t in ready {
            Self::enqueue_locked(&mut sc, t);
        }
        drop(sc);
        self.cv.notify_all();
    }

    fn hold(&self, task: ChapterTask) {
        let _g = self.sched_lock.lock();
        let mut sc = self.sched.lock();
        let key = task.key();
        let list = sc.held.entry(key.clone()).or_default();
        list.push(task);
        list.sort_by_key(|t| t.index);
        let a = sc.active.entry(key).or_insert(0);
        *a = a.saturating_sub(1);
        sc.unfinished -= 1;
        drop(sc);
        self.cv.notify_all();
    }

    fn others_active(&self, task: &ChapterTask) -> bool {
        self.sched.lock().active.get(&task.key()).copied().unwrap_or(0) > 1
    }

    fn drop_locked(&self, task: &ChapterTask) {
        let n = {
            let mut sc = self.sched.lock();
            let Some(held) = sc.held.get_mut(&task.key()) else { return };
            let before = held.len();
            held.retain(|t| !get_bool(&t.point, "need_unlock"));
            before - held.len()
        };
        if n > 0 {
            warn!(
                "{}：「{}」未开放，后面还有 {} 个章节要等它完成后才开放，本次不再逐个尝试",
                get_str(&task.course, "title"),
                get_str(&task.point, "title"),
                n
            );
        }
    }

    /// Finished for this run: waiting chapters are queued before the count goes down.
    fn done(&self, task: &ChapterTask) {
        let _g = self.sched_lock.lock();
        let key = task.key();
        {
            let mut sc = self.sched.lock();
            let a = sc.active.entry(key.clone()).or_insert(0);
            *a = a.saturating_sub(1);
        }
        self.release(&key);
        let mut sc = self.sched.lock();
        sc.unfinished = sc.unfinished.saturating_sub(1);
        drop(sc);
        self.cv.notify_all();
    }

    fn retry(&self, task: ChapterTask) {
        let mut sc = self.sched.lock();
        sc.seq += 1;
        let mut task = task;
        task.seq = sc.seq;
        sc.retry.push(Queued(task));
        drop(sc);
        self.cv.notify_all();
    }

    pub fn run(self: &Arc<Self>) -> Result<()> {
        let tasks = std::mem::take(&mut *self.tasks.lock());
        let mut waiting = 0;
        let total_todo = tasks.iter().filter(|t| !get_bool(&t.point, "has_finished")).count();
        let courses: std::collections::BTreeSet<String> = tasks.iter().map(|t| t.key()).collect();
        {
            let _g = self.sched_lock.lock();
            let mut sorted = tasks;
            sorted.sort_by_key(|t| t.index);
            let mut sc = self.sched.lock();
            for t in sorted {
                if get_bool(&t.point, "need_unlock") && !get_bool(&t.point, "has_finished") {
                    sc.held.entry(t.key()).or_default().push(t);
                    waiting += 1;
                } else {
                    Self::enqueue_locked(&mut sc, t);
                }
            }
            let keys: Vec<String> = sc.held.keys().cloned().collect();
            drop(sc);
            for k in keys {
                self.release(&k);
            }
        }
        if waiting > 0 {
            info!(
                "同时进行最多 {} 个章节：{} 门课程，{} 个未完成章节已开放，{} 个章节等前面的完成后才开放",
                self.s.jobs,
                courses.len(),
                total_todo.saturating_sub(waiting),
                waiting
            );
        }
        let mut handles = Vec::new();
        for i in 0..self.s.jobs {
            let me = self.clone();
            handles.push(
                std::thread::Builder::new()
                    .name(format!("chapter-{i}"))
                    .spawn(move || me.worker())
                    .expect("thread"),
            );
        }
        let me = self.clone();
        let retry_handle = std::thread::Builder::new()
            .name("chapter-retry".into())
            .spawn(move || me.retry_loop())
            .expect("thread");

        loop {
            let mut sc = self.sched.lock();
            if self.stopping() || sc.unfinished == 0 {
                break;
            }
            self.cv.wait_for(&mut sc, Duration::from_millis(500));
        }
        stop::sleep(0.5);
        self.sched.lock().shutdown = true;
        self.cv.notify_all();
        // workers in the middle of a chapter finish it (or notice the stop); don't wait forever
        let deadline = Instant::now() + Duration::from_secs(if stop::requested() { 30 } else { 3600 * 24 });
        for h in handles {
            while !h.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = retry_handle;
        if stop::requested() {
            return Err(TaskError::RunStopped("运行已停止".into()));
        }
        let reason = self.stop_reason();
        if !reason.is_empty() {
            return Err(TaskError::RunStopped(reason));
        }
        Ok(())
    }

    fn take_task(&self) -> Option<ChapterTask> {
        let mut sc = self.sched.lock();
        loop {
            if sc.shutdown {
                return None;
            }
            if let Some(Queued(t)) = sc.queue.pop() {
                return Some(t);
            }
            self.cv.wait_for(&mut sc, Duration::from_millis(500));
        }
    }

    fn retry_loop(&self) {
        loop {
            let task = {
                let mut sc = self.sched.lock();
                loop {
                    if sc.shutdown {
                        return;
                    }
                    if let Some(Queued(t)) = sc.retry.pop() {
                        break t;
                    }
                    self.cv.wait_for(&mut sc, Duration::from_millis(500));
                }
            };
            // paused: closed / failed chapters are not put back (they would be retried over and over)
            pause::wait_if_paused();
            {
                let mut sc = self.sched.lock();
                sc.seq += 1;
                let mut t = task;
                t.seq = sc.seq;
                sc.queue.push(Queued(t));
            }
            self.cv.notify_all();
            stop::sleep(self.s.retry_interval);
        }
    }

    /// Log in again (once for all workers within a minute; `force`: 20 s). Err(why) when it failed.
    fn relogin(&self, force: bool) -> std::result::Result<(), String> {
        let mut last = self.relogin_lock.lock();
        if last.is_some_and(|t| t.elapsed().as_secs_f64() < if force { 20.0 } else { 60.0 }) {
            return Ok(());
        }
        warn!("多次重试失败，正在重新登录学习通…");
        let mut state = None;
        for attempt in 0..3 {
            match self.cx.login(self.s.use_cookies) {
                Ok(r) => {
                    state = Some(r);
                    break;
                }
                Err(e) if e.is_network() && attempt < 2 => {
                    warn!("重新登录时网络出错，等网络恢复后再试: {}", e.kind());
                    net::wait_for_network();
                    stop::sleep(3.0);
                }
                Err(e) => return Err(format!("重新登录时出错：{}: {}", e.kind(), e)),
            }
        }
        match state {
            Some(Ok(_)) => {
                *last = Some(Instant::now());
                telemetry::count("relogin");
                info!("已重新登录");
                Ok(())
            }
            Some(Err(m)) => Err(format!("重新登录失败：{}", if m.is_empty() { "原因未知".to_string() } else { m })),
            None => Err("重新登录失败：原因未知".into()),
        }
    }

    /// Read the chapter again: reminders whose task point is no longer listed are taken back.
    fn manual_left(
        &self,
        task: &ChapterTask,
        waiting: Vec<(String, manual::Pending)>,
    ) -> Result<(Vec<(String, manual::Pending)>, BTreeMap<String, Obj>, Obj)> {
        let (jobs, info) = self.cx.get_job_list(&task.course, &task.point)?;
        if get_bool(&info, "notOpen") {
            return Ok((waiting, BTreeMap::new(), info));
        }
        let fresh: BTreeMap<String, Obj> = jobs.into_iter().map(|j| (get_str(&j, "jobid"), j)).collect();
        let mut left = Vec::new();
        let mut found = BTreeMap::new();
        for (k, e) in waiting {
            match fresh.get(&get_str(&e.job, "jobid")) {
                None => manual::dismiss(&k),
                Some(j) => {
                    found.insert(k.clone(), j.clone());
                    left.push((k, e));
                }
            }
        }
        Ok((left, found, info))
    }

    /// The chapter's "可能需要手动" reminders are looked at again before they become popups.
    fn settle_manual(&self, task: &ChapterTask) {
        let mut waiting = manual::pending(Some((&task.course, &task.point)));
        if waiting.is_empty() {
            return;
        }
        let attempt = || -> Result<Vec<(String, manual::Pending)>> {
            let (mut w, mut found, mut info) = self.manual_left(task, waiting.clone())?;
            let due = self
                .manual_relogin_at
                .lock()
                .is_none_or(|t| t.elapsed().as_secs_f64() >= manual_relogin_every());
            if !w.is_empty() && due {
                *self.manual_relogin_at.lock() = Some(Instant::now());
                info!("仍有 {} 项内容没有完成，重新登录后再确认一次", w.len());
                if self.relogin(true).is_ok() {
                    (w, found, info) = self.manual_left(task, w)?;
                }
            }
            let again: Vec<String> = w
                .iter()
                .filter(|(k, _)| found.get(k).is_some_and(|j| automated(j, &self.s)))
                .map(|(k, _)| k.clone())
                .collect();
            if !again.is_empty() {
                for k in &again {
                    if let Some(mut j) = found.get(k).cloned() {
                        process_job(&self.cx, &self.s, &task.course, &mut j, &info, &task.point)?;
                    }
                }
                (w, _, _) = self.manual_left(task, w)?;
            }
            Ok(w)
        };
        match attempt() {
            Ok(w) => waiting = w,
            Err(e) => debug!("确认手动内容时出错: {}: {}", e.kind(), e),
        }
        for (k, _) in waiting {
            manual::confirm(&k);
        }
    }

    fn refresh_point(&self, task: &mut ChapterTask) {
        match self.cx.get_course_point(
            &get_str(&task.course, "courseId"),
            &get_str(&task.course, "clazzId"),
            &get_str(&task.course, "cpi"),
        ) {
            Ok(p) => {
                let id = get_str(&task.point, "id");
                if let Some(fresh) = p.points.into_iter().find(|pt| get_str(pt, "id") == id) {
                    task.point = fresh;
                }
            }
            Err(e) => warn!("重新读取章节列表失败，沿用原来的章节信息: {}: {}", e.kind(), e),
        }
    }

    fn stop_run(&self, task: &ChapterTask, why: &str) {
        telemetry::count("run.stopped");
        let name = format!("{} - {}", get_str(&task.course, "title"), get_str(&task.point, "title"));
        let mut r = if why.is_empty() {
            format!(
                "章节“{name}”重试 {n} 次失败，重新登录后又重试 {n} 次仍然失败，已停止运行。",
                n = max_tries()
            )
        } else {
            format!("章节“{name}”重试 {} 次失败，{why}，已停止运行。", max_tries())
        };
        if !task.last_error.is_empty() {
            r.push_str(&format!("最后一次错误：{}。", task.last_error));
        }
        r.push_str("可能是学习通接口有变化、账号被限制，或这一章需要手动处理。请先在学习通里打开这一章看看能否正常学习，稍后再开始运行。");
        *self.stop_reason.lock() = r;
        self.cv.notify_all();
    }

    fn count_failed(task: &ChapterTask) {
        if let Some(kinds) = task.point.get("_failed_kinds").and_then(Value::as_array) {
            for k in kinds {
                telemetry::count(&format!("{}.fail", k.as_str().unwrap_or("")));
            }
        }
    }

    fn captcha_restart(&self, task: ChapterTask, job_name: &str) {
        let restarts = {
            let mut c = self.captcha_restarts.lock();
            *c += 1;
            *c
        };
        let name = format!("{} - {}", get_str(&task.course, "title"), get_str(&task.point, "title"));
        if restarts > max_captcha_restarts() {
            telemetry::count("captcha.skipped");
            warn!(
                "本次运行已因验证码重新开始 {} 次，跳过「{}」，请到学习通打开播放一下",
                max_captcha_restarts(),
                job_name
            );
            let job = manual::obj(json!({"type": "other", "card_type": "captcha", "jobid": job_name, "name": job_name}));
            manual::report(&task.course, &task.point, &job, true);
            self.done(&task);
            return;
        }
        telemetry::count("captcha.restart");
        warn!(
            "遇到验证码且无法通过，{} 秒后重新登录并重新开始本章: {}（第 {}/{} 次）",
            captcha_cooldown(),
            name,
            restarts,
            max_captcha_restarts()
        );
        let mut waited = 0;
        while waited < captcha_cooldown() && !self.stopping() {
            pause::wait_if_paused();
            stop::sleep(1.0);
            waited += 1;
        }
        if let Err(problem) = self.relogin(true) {
            Self::count_failed(&task);
            self.stop_run(&task, &problem);
            self.failed.lock().push(task.clone());
            self.done(&task);
            return;
        }
        self.retry(task);
    }

    /// The last max_tries() attempts failed identically, only on chapter tests with a known reason.
    pub fn same_work_failure(point: &Obj) -> bool {
        let attempts = point.get("_attempts").and_then(Value::as_array).cloned().unwrap_or_default();
        let n = max_tries() as usize;
        if attempts.len() < n {
            return false;
        }
        let last = &attempts[attempts.len() - n..];
        if last.iter().any(|a| a != &last[0]) {
            return false;
        }
        last[0].as_array().is_some_and(|parts| {
            parts.iter().all(|p| {
                let s = p.as_str().unwrap_or("");
                let v: Vec<&str> = s.splitn(3, '|').collect();
                v.len() == 3 && v[0] == "workid" && !v[2].is_empty()
            })
        })
    }

    fn leave_work_to_user(&self, task: &ChapterTask) {
        let job = task
            .point
            .get("_failed_work")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let err = get_str(&job, "_work_err");
        let mut parts = err.splitn(2, ':');
        let reason = parts.next().unwrap_or("").to_string();
        let detail = parts.next().filter(|d| !d.is_empty()).map(str::to_string).unwrap_or(reason);
        let name = [get_str(&job, "name"), get_str(&job, "jobid"), get_str(&task.point, "title")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        warn!(
            "章节检测「{}」连续 {} 次因同样原因失败（{}），程序做不了，请到学习通手动完成；其他章节继续",
            name,
            max_tries(),
            detail
        );
        telemetry::count("workid.stuck");
        Self::count_failed(task);
        let mut j = job.clone();
        j.insert("card_type".into(), json!("workid-error"));
        manual::report(&task.course, &task.point, &j, true);
        self.done(task);
    }

    fn give_up_or_relogin(&self, mut task: ChapterTask) {
        if task.relogged {
            Self::count_failed(&task);
            self.stop_run(&task, "");
            self.failed.lock().push(task.clone());
            self.done(&task);
            return;
        }
        if let Err(problem) = self.relogin(false) {
            Self::count_failed(&task);
            self.stop_run(&task, &problem);
            self.failed.lock().push(task.clone());
            self.done(&task);
            return;
        }
        self.refresh_point(&mut task);
        task.relogged = true;
        task.tries = 0;
        info!(
            "重新登录后再试 {} 次: {} - {}",
            max_tries(),
            get_str(&task.course, "title"),
            get_str(&task.point, "title")
        );
        self.retry(task);
    }

    fn worker(&self) {
        while let Some(mut task) = self.take_task() {
            if self.stopping() {
                self.done(&task);
                continue;
            }
            let course = task.course.clone();
            let outcome = process_chapter(&self.cx, &self.s, &course, &mut task.point);
            task.result = match outcome {
                Ok(r) => r,
                Err(TaskError::CaptchaBlocked(name)) => {
                    self.captcha_restart(task, &name);
                    continue;
                }
                Err(TaskError::RunStopped(_)) if stop::requested() => {
                    self.done(&task);
                    continue;
                }
                Err(e) if e.is_network() => {
                    net::wait_for_network();
                    self.retry(task);
                    continue;
                }
                Err(e) => {
                    error!(
                        "处理章节出错: {} - {}: {}: {}",
                        get_str(&task.course, "title"),
                        get_str(&task.point, "title"),
                        e.kind(),
                        e
                    );
                    task.last_error = format!("{}: {}", e.kind(), e);
                    push_attempt(&mut task.point, vec![format!("exception|{}", e.kind())]);
                    ChapterResult::Error
                }
            };
            let (ct, pt) = (get_str(&task.course, "title"), get_str(&task.point, "title"));
            match task.result {
                ChapterResult::Success => {
                    debug!("Task success: {} - {}", ct, pt);
                    self.settle_manual(&task);
                    self.done(&task);
                }
                ChapterResult::NotOpen => {
                    if self.others_active(&task) {
                        debug!("章节未开启，等前面的章节完成后再试: {} - {}", ct, pt);
                        self.hold(task);
                        continue;
                    }
                    if self.s.notopen_action == "continue" {
                        warn!("章节未开启: {} - {}, 正在跳过", ct, pt);
                        self.drop_locked(&task);
                        self.done(&task);
                        continue;
                    }
                    task.tries += 1;
                    if task.tries >= max_tries() {
                        error!(
                            "章节未开启: {} - {} 可能由于上一章节的章节检测未完成, 也可能由于该章节因为时效已关闭，请手动检查完成并提交再重试。或者在配置中配置(自动跳过关闭章节/开启题库并启用提交)",
                            ct, pt
                        );
                        self.drop_locked(&task);
                        self.done(&task);
                        continue;
                    }
                    self.retry(task);
                }
                ChapterResult::Error => {
                    task.tries += 1;
                    telemetry::count("chapter.retry");
                    warn!("重试任务 {} - {} ({}/{} 次尝试)", ct, pt, task.tries, max_tries());
                    if task.tries >= max_tries() {
                        error!("任务重试次数达到上限: {} - {}", ct, pt);
                        if Self::same_work_failure(&task.point) {
                            self.leave_work_to_user(&task);
                        } else {
                            self.give_up_or_relogin(task);
                        }
                        continue;
                    }
                    self.retry(task);
                }
                ChapterResult::Pending => {
                    error!("任务 {:?} 的状态无效 {}", task.result, pt);
                    Self::count_failed(&task);
                    self.failed.lock().push(task.clone());
                    self.done(&task);
                }
            }
        }
    }
}

/// Every course's chapter list again: chapters not shown finished, and per course (done, total).
pub fn unfinished_chapters(cx: &Chaoxing, courses: &[Obj]) -> (Vec<ChapterTask>, Vec<(String, (usize, usize))>) {
    let mut left = Vec::new();
    let mut stats: Vec<(String, (usize, usize))> = Vec::new();
    for c in courses {
        let points = match cx.get_course_point(&get_str(c, "courseId"), &get_str(c, "clazzId"), &get_str(c, "cpi")) {
            Ok(p) => p.points,
            Err(e) => {
                debug!("重新读取章节列表失败: {}: {}", get_str(c, "title"), e);
                continue;
            }
        };
        let done = points.iter().filter(|p| get_bool(p, "has_finished")).count();
        let mut name = get_str(c, "title");
        if courses.iter().filter(|o| get_str(o, "title") == name).count() > 1 {
            name = format!("{name}（班级 {}）", get_str(c, "clazzId"));
        }
        match stats.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = (done, points.len()),
            None => stats.push((name, (done, points.len()))),
        }
        for (i, p) in points.into_iter().enumerate() {
            if !get_bool(&p, "has_finished") {
                left.push(ChapterTask::new(i, p, c.clone()));
            }
        }
    }
    (left, stats)
}

/// "完成情况：高等数学 30/32 章、C语言 12/12 章（共 95%）" ("" when nothing was read).
pub fn completion_report(stats: &[(String, (usize, usize))]) -> String {
    if stats.is_empty() {
        return String::new();
    }
    let done: usize = stats.iter().map(|(_, (d, _))| d).sum();
    let total: usize = stats.iter().map(|(_, (_, t))| t).sum();
    let parts = stats
        .iter()
        .map(|(n, (d, t))| format!("{n} {d}/{t} 章"))
        .collect::<Vec<_>>()
        .join("、");
    let rate = (done * 100).checked_div(total).map(|r| format!("（共 {r}%）")).unwrap_or_default();
    format!("完成情况：{parts}{rate}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_work_failure_rules() {
        let p = |a: Value| -> Obj { manual::obj(json!({"_attempts": a})) };
        let same = json!([
            ["workid|1|fetch:x"],
            ["workid|1|fetch:x"],
            ["workid|1|fetch:x"],
            ["workid|1|fetch:x"],
            ["workid|1|fetch:x"]
        ]);
        assert!(JobProcessor::same_work_failure(&p(same)));
        let short = json!([["workid|1|fetch:x"], ["workid|1|fetch:x"]]);
        assert!(!JobProcessor::same_work_failure(&p(short)));
        let exc = json!([["exception|X"], ["exception|X"], ["exception|X"], ["exception|X"], ["exception|X"]]);
        assert!(!JobProcessor::same_work_failure(&p(exc)));
        let video = json!([["video|1|"], ["video|1|"], ["video|1|"], ["video|1|"], ["video|1|"]]);
        assert!(!JobProcessor::same_work_failure(&p(video)));
    }

    #[test]
    fn report_text() {
        let s = vec![("高等数学".to_string(), (30, 32)), ("C语言".to_string(), (12, 12))];
        assert_eq!(completion_report(&s), "完成情况：高等数学 30/32 章、C语言 12/12 章（共 95%）");
        assert_eq!(completion_report(&[]), "");
    }
}
