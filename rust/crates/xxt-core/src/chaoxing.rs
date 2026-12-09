//! 学习通 courses and task points (api/base.py `Chaoxing`): login, course / chapter / task point
//! lists, watching videos (progress reports), documents, chapter tests (answer, submit, check the
//! score, redo), reading tasks, chapter learning counts.
//!
//! Courses, chapters and jobs stay JSON objects (`Obj`) as in the Python version: the fields come
//! from 学习通's pages and are passed back to it unchanged.

use crate::answer::Tiku;
use crate::decode::{self, Obj, Question};
use crate::error::{Result, TaskError};
use crate::event::{self, Event};
use crate::http::{self, Client, ClientOptions, Request, Response};
use crate::matching;
use crate::util::{get_str, py_str, rand_f64};
use crate::{cipher, cookies, net, pause, stop, telemetry};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub const VIDEO_REFERER: &str = "https://mooc1.chaoxing.com/ananas/modules/video/index.html?v=2025-0725-1842";
pub const AUDIO_REFERER: &str = "https://mooc1.chaoxing.com/ananas/modules/audio/index_new.html?v=2025-0725-1842";
const CARDS_URL: &str = "https://mooc1.chaoxing.com/mooc-ans/knowledge/cards";
const CARDS_V: &str = "2025-0424-1038-3";
const COURSE_LIST_URL: &str = "https://mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata";
/// Seconds between two steps of the watching loop (gc.THRESHOLD).
pub const THRESHOLD: f64 = 1.0;
/// Progress reports that may fail in a row before the video counts as failed.
/// Failed progress reports in a row before the video counts as failed (rules `video.report_retries`).
pub fn report_retries() -> u32 {
    crate::rules::u32_or("video.report_retries", 4)
}
/// Seconds before each read-only look at the card once the end was reported (21 s in all).
/// Seconds before each look at the task point after the end report (rules `video.confirm_checks`).
pub fn end_card_waits() -> Vec<f64> {
    crate::rules::list_f64("video.confirm_checks", &[3.0, 6.0, 12.0])
}
pub const END_FINAL_WAIT: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyResult {
    Success,
    Forbidden,
    Error,
    Timeout,
    /// Cannot be done automatically (e.g. a quiz page without questions): reported, not retried.
    NeedsUser,
}

impl StudyResult {
    pub fn is_success(self) -> bool {
        self == StudyResult::Success
    }
    pub fn is_failure(self) -> bool {
        !matches!(self, StudyResult::Success | StudyResult::NeedsUser)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Account {
    pub username: String,
    pub password: String,
}

/// Options of a run that the task code reads ([common] settings).
#[derive(Debug, Clone)]
pub struct Options {
    pub work_redo_enabled: bool,
    pub work_max_retries: u32,
    pub query_delay: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            work_redo_enabled: true,
            work_max_retries: 3,
            query_delay: 0.0,
        }
    }
}

pub struct RateLimiter {
    last: Mutex<f64>,
    interval: f64,
}

fn now_s() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

impl RateLimiter {
    pub fn new(interval: f64) -> Self {
        RateLimiter {
            last: Mutex::new(now_s()),
            interval,
        }
    }
    pub fn limit(&self, random: bool, lo: f64, hi: f64) {
        let wait = {
            let mut last = self.last.lock();
            let now = now_s();
            let base = (*last + self.interval - now).max(0.0);
            let extra = if random { rand_f64(lo, hi) } else { 0.0 };
            *last = now + base + extra;
            base + extra
        };
        stop::sleep(wait);
    }
}

/// The result marks a chapter-test failure leaves on its job (main.JobProcessor compares them).
pub const WORK_ERROR_REASONS: [&str; 4] = ["fetch", "answer", "submit", "result"];

pub fn work_error(job: &mut Obj, reason: &str, detail: &str) -> StudyResult {
    let r = if WORK_ERROR_REASONS.contains(&reason) { reason } else { "other" };
    telemetry::count(&format!("workid.err_{r}"));
    job.insert(
        "_work_err".into(),
        json!(format!("{reason}:{}", detail.chars().take(80).collect::<String>())),
    );
    StudyResult::Error
}

pub fn timestamp() -> String {
    http::timestamp_ms()
}

fn job_name(job: &Obj) -> String {
    let n = get_str(job, "name");
    if n.is_empty() {
        let id = get_str(job, "jobid");
        if id.is_empty() {
            "未知任务".into()
        } else {
            id
        }
    } else {
        n
    }
}

fn stopped() -> Result<()> {
    if stop::requested() {
        Err(TaskError::RunStopped("运行已停止".into()))
    } else {
        Ok(())
    }
}

/// Sleep; a pause that starts meanwhile is waited out too.
fn wait_paused(secs: f64) -> Result<()> {
    stop::sleep(secs.max(0.0));
    pause::wait_if_paused();
    stopped()
}

static PREVIEW_REFRESH_FILE: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

/// Where the window asks for a fresh preview address (the phone sets it; the desktop passes
/// CHAOXING_PREVIEW_REFRESH_FILE).
pub fn set_preview_refresh_file(p: Option<PathBuf>) {
    *PREVIEW_REFRESH_FILE.lock() = p;
}

fn preview_refresh_requested() -> bool {
    let p = PREVIEW_REFRESH_FILE.lock().clone().or_else(|| {
        std::env::var_os("CHAOXING_PREVIEW_REFRESH_FILE")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    match p {
        Some(p) => std::fs::remove_file(p).is_ok(),
        None => false,
    }
}

/// tqdm's unit_scale number format (format_sizeof): 5 -> "5.00", 42 -> "42.0", 300 -> "300", 1234 -> "1.23k".
pub fn fmt_sizeof(num: f64) -> String {
    let mut n = num;
    for unit in ["", "k", "M", "G", "T", "P", "E", "Z"] {
        if n.abs() < 999.5 {
            if n.abs() < 99.95 {
                if n.abs() < 9.995 {
                    return format!("{n:.2}{unit}");
                }
                return format!("{n:.1}{unit}");
            }
            return format!("{n:.0}{unit}");
        }
        n /= 1000.0;
    }
    format!("{n:.1}Y")
}

/// main.format_time (tqdm's number format is replaced with it during a run): "MM:SS" / "HH:MM:SS".
pub fn format_time(num: f64) -> String {
    let t = num.round_ties_even().max(0.0) as i64;
    let (h, m, s) = (t / 3600, (t % 3600) / 60, t % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn progress(name: &str, done: f64, total: f64) {
    let percent = if total > 0.0 {
        ((done / total) * 100.0).floor().clamp(0.0, 100.0) as u32
    } else {
        0
    };
    event::emit(Event::Progress {
        name: name.to_string(),
        percent,
        done: format_time(done.floor()),
        total: format_time(total),
    });
}

pub fn video_preview_sources(info: &Value) -> Vec<String> {
    let mut sources: Vec<String> = Vec::new();
    for key in ["httpshd", "httphd", "https", "http", "url", "mp4"] {
        let Some(c) = info.get(key).and_then(Value::as_str) else { continue };
        if sources.iter().any(|s| s == c) {
            continue;
        }
        let Ok(u) = url::Url::parse(c) else { continue };
        let host = u.host_str().unwrap_or("").to_lowercase();
        if matches!(u.scheme(), "http" | "https") && (host.ends_with(".chaoxing.com") || host.ends_with(".cldisk.com")) {
            sources.push(c.to_string());
        }
    }
    sources
}

fn emit_video_preview(info: &Value, job: &Obj) {
    let sources = video_preview_sources(info);
    let first = sources.first().cloned().unwrap_or_default();
    let title = get_str(job, "name");
    event::video_preview(&first, sources, if title.is_empty() { "学习通视频" } else { &title }, "");
}

fn work_preview_questions(qs: &[Question], sources: &[String], origins: &[String]) -> Vec<Value> {
    qs.iter()
        .enumerate()
        .map(|(i, q)| {
            json!({"index": i + 1, "type": q.qtype, "title": q.title, "options": q.options, "answer": q.answer,
                   "source": sources.get(i).cloned().unwrap_or_default(), "origin": origins.get(i).cloned().unwrap_or_default()})
        })
        .collect()
}

pub fn video_enc(clazz: &str, uid: &str, jobid: &str, object: &str, playing: i64, duration: i64) -> String {
    use md5::{Digest, Md5};
    let salt = crate::rules::str_or("video.enc_salt", "d_yHJ!$pdA~5");
    let s = format!(
        "[{clazz}][{uid}][{jobid}][{object}][{}][{salt}][{}][0_{duration}]",
        playing * 1000,
        duration * 1000
    );
    hex::encode(Md5::digest(s.as_bytes()))
}

/// The job's rt parameter as 学习通 states it ("0.9" / "1" / ""): sent back with the progress reports.
pub fn job_rt(job: &Obj) -> String {
    static RT: Lazy<Regex> = Lazy::new(|| Regex::new(r"-rt_([1d])").unwrap());
    let rt = job.get("rt").map(py_str).unwrap_or_default().trim().to_string();
    if !rt.is_empty() && rt != "None" && rt != "False" {
        return rt;
    }
    match RT.captures(&get_str(job, "otherinfo")) {
        Some(c) => {
            if &c[1] == "d" {
                "0.9".into()
            } else {
                "1".into()
            }
        }
        None => String::new(),
    }
}

/// isPassed of a progress report: true / 1 / "true" / "1"; anything else not.
pub fn parse_video_passed(v: &Value, job: &Obj) -> (bool, u16) {
    match v {
        Value::Bool(b) => return (*b, 200),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f == 0.0 || f == 1.0 {
                    return (f == 1.0, 200);
                }
            }
        }
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "true" | "1" => return (true, 200),
            "false" | "0" => return (false, 200),
            _ => {}
        },
        _ => {}
    }
    warn!("视频进度响应的 isPassed 值无效 (jobid={}): {}", get_str(job, "jobid"), v);
    (false, 0)
}

fn parse_progress_response(r: &Response, job: &Obj) -> (bool, u16) {
    let Some(data) = r.json() else {
        warn!("视频进度响应不是有效 JSON (jobid={})", get_str(job, "jobid"));
        return (false, 0);
    };
    match data.get("isPassed") {
        Some(v) if data.is_object() => parse_video_passed(v, job),
        _ => {
            warn!("视频进度响应缺少 isPassed 字段 (jobid={})", get_str(job, "jobid"));
            (false, 0)
        }
    }
}

/// Whether a card of the 任务点 page is the job's (live cards often have no top-level jobid).
pub fn same_card(card: &Obj, job: &Obj) -> bool {
    let empty = Obj::new();
    let prop = card.get("property").and_then(Value::as_object).unwrap_or(&empty);
    let jprop = job.get("property").and_then(Value::as_object).unwrap_or(&empty);
    let ids =
        |vals: Vec<Option<&Value>>| -> Vec<String> { vals.into_iter().flatten().filter(|v| crate::util::truthy(v)).map(py_str).collect() };
    let mine = ids(vec![job.get("jobid"), jprop.get("_jobid"), jprop.get("jobid")]);
    let theirs = ids(vec![card.get("jobid"), prop.get("_jobid"), prop.get("jobid"), card.get("id")]);
    if mine.iter().any(|m| theirs.contains(m)) {
        return true;
    }
    let live = job
        .get("liveId")
        .filter(|v| crate::util::truthy(v))
        .or_else(|| jprop.get("liveId").filter(|v| crate::util::truthy(v)));
    match live {
        Some(l) => prop.get("liveId").map(py_str).unwrap_or_default() == py_str(l),
        None => false,
    }
}

/// mArg of a cards page: the attachments list.
pub fn card_attachments(html: &str) -> Vec<Value> {
    static MARG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)mArg=\{(.*?)\};").unwrap());
    let compact = html.replace(' ', "");
    MARG.captures(&compact)
        .and_then(|c| serde_json::from_str::<Value>(&format!("{{{}}}", &c[1])).ok())
        .and_then(|v| v.get("attachments").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

pub struct Chaoxing {
    pub account: Account,
    pub tiku: Tiku,
    pub opts: Options,
    pub rollback_times: AtomicU32,
    rate: RateLimiter,
    video_log: RateLimiter,
    login_lock: Mutex<()>,
}

impl Chaoxing {
    pub fn new(account: Account, tiku: Tiku, opts: Options) -> Self {
        Chaoxing {
            account,
            tiku,
            opts,
            rollback_times: AtomicU32::new(0),
            rate: RateLimiter::new(0.5),
            video_log: RateLimiter::new(2.0),
            login_lock: Mutex::new(()),
        }
    }

    fn session(&self) -> std::sync::Arc<Client> {
        http::session()
    }

    // ------------------------------------------------------------- login

    pub fn update_cookies(&self) {
        self.session().set_cookies(&cookies::load());
    }

    /// Ok(msg) logged in; Err(msg) not (wrong password, expired cookies...). Network errors propagate.
    pub fn login(&self, with_cookies: bool) -> Result<std::result::Result<String, String>> {
        if with_cookies {
            info!("Logging in with cookies");
            self.update_cookies();
            debug!(
                "Logged in with cookies: {}",
                self.session()
                    .cookies()
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if !self.validate_cookie_session() {
                warn!("Cookie 登录校验失败，尝试使用账号密码重新登录");
                if !self.account.username.is_empty() && !self.account.password.is_empty() {
                    return self.login(false);
                }
                return Ok(Err("cookies 已失效，请更新 cookies 或提供账号密码".into()));
            }
            info!("登录成功...");
            self.log_name();
            return Ok(Ok("登录成功".into()));
        }
        let client = Client::new(ClientOptions {
            default_headers: http::browser_headers(),
            timeout: Some((Duration::from_secs(10), Duration::from_secs(20))),
            verify: true,
            ..Default::default()
        });
        let form = [
            ("fid", "-1".to_string()),
            ("uname", cipher::encrypt(&self.account.username)),
            ("password", cipher::encrypt(&self.account.password)),
            ("refer", "https%3A%2F%2Fi.chaoxing.com".into()),
            ("t", "True".into()),
            ("forbidotherlogin", "0".into()),
            ("validate", "".into()),
            ("doubleFactorLogin", "0".into()),
            ("independentId", "0".into()),
        ];
        trace!("正在尝试登录...");
        let resp = client.send(Request::post("https://passport2.chaoxing.com/fanyalogin").form(form))?;
        let data = resp.json().unwrap_or(Value::Null);
        if data.get("status") == Some(&Value::Bool(true)) {
            cookies::save(&client);
            self.update_cookies();
            info!("登录成功...");
            self.log_name();
            Ok(Ok("登录成功".into()))
        } else {
            let msg = data
                .get("msg2")
                .map(py_str)
                .unwrap_or_else(|| format!("登录失败（HTTP {}）", resp.status));
            Ok(Err(msg))
        }
    }

    fn log_name(&self) {
        let name = self.get_name();
        if !name.is_empty() {
            info!("当前登录用户: {}", crate::util::mask_name(&name));
        }
    }

    pub fn get_name(&self) -> String {
        static NAME: Lazy<Regex> = Lazy::new(|| Regex::new(r#"id="messageName"\s+value="([^"]*)""#).unwrap());
        match self
            .session()
            .send(Request::get("https://passport2.chaoxing.com/mooc/accountManage").timeout_all(10.0))
        {
            Ok(r) if r.status == 200 => NAME.captures(&r.text()).map(|c| c[1].trim().to_string()).unwrap_or_default(),
            Ok(_) => String::new(),
            Err(e) => {
                debug!("获取用户名失败: {}", e);
                String::new()
            }
        }
    }

    pub fn validate_cookie_session(&self) -> bool {
        let s = self.session();
        if s.cookie("_uid").is_none_or(|v| v.is_empty()) {
            return false;
        }
        let test = Client::new(ClientOptions {
            default_headers: http::browser_headers(),
            verify: true,
            ..Default::default()
        });
        test.set_cookies(&s.cookies());
        let req = Request::post(COURSE_LIST_URL)
            .form([("courseType", "1"), ("courseFolderId", "0"), ("query", ""), ("superstarClass", "0")])
            .timeout_all(8.0);
        match test.send(req) {
            Ok(r) => {
                let t = r.text();
                r.status == 200 && !t.contains("passport2.chaoxing.com") && !t.to_lowercase().contains("login")
            }
            Err(e) => {
                debug!("Cookie validation request failed: {}", e);
                false
            }
        }
    }

    /// Log in again when the cookies stopped working (one thread at a time).
    pub fn relogin_if_needed(&self) -> bool {
        let _g = self.login_lock.lock();
        if self.validate_cookie_session() {
            return true;
        }
        info!("Cookie session invalid, attempting thread-safe relogin...");
        if !self.account.username.is_empty() && !self.account.password.is_empty() {
            match self.login(false) {
                Ok(Ok(_)) => {
                    info!("Thread-safe relogin succeeded");
                    return true;
                }
                Ok(Err(m)) => warn!("Thread-safe relogin failed: {}", m),
                Err(e) => warn!("Thread-safe relogin failed: {}", e),
            }
        }
        false
    }

    pub fn get_fid(&self) -> String {
        self.session().cookie("fid").unwrap_or_else(|| "1024".into())
    }

    pub fn get_uid(&self) -> Result<String> {
        let s = self.session();
        s.cookie("_uid")
            .or_else(|| s.cookie("UID"))
            .ok_or_else(|| TaskError::other("Cannot get uid !"))
    }

    // ------------------------------------------------------------- courses and chapters

    pub fn get_course_list(&self) -> Result<Vec<Obj>> {
        let s = self.session();
        trace!("正在读取所有的课程列表...");
        let form = |folder: &str| {
            [
                ("courseType", "1".to_string()),
                ("courseFolderId", folder.to_string()),
                ("query", "".into()),
                ("superstarClass", "0".into()),
            ]
        };
        let resp = s.send(
            Request::post(COURSE_LIST_URL)
                .header(
                    "Referer",
                    "https://mooc2-ans.chaoxing.com/mooc2-ans/visit/interaction?moocDomain=https://mooc1-1.chaoxing.com/mooc-ans",
                )
                .form(form("0")),
        )?;
        info!("课程列表读取完毕...");
        let mut list = decode::decode_course_list(&resp.text());
        let inter = s.send(Request::get("https://mooc2-ans.chaoxing.com/mooc2-ans/visit/interaction"))?;
        for (id, _) in decode::decode_course_folder(&inter.text()) {
            let r = s.send(Request::post(COURSE_LIST_URL).form(form(&id)))?;
            list.extend(decode::decode_course_list(&r.text()));
        }
        Ok(list)
    }

    pub fn get_activity_list(&self, course: &Obj) -> Result<Vec<Value>> {
        let req = Request::get("https://mobilelearn.chaoxing.com/v2/apis/active/student/activelist")
            .query("fid", self.get_fid())
            .query("courseId", get_str(course, "courseId"))
            .query("classId", get_str(course, "clazzId"))
            .query("showNotStartedActive", 0)
            .query("_", timestamp())
            .no_redirects();
        let r = self.session().send(req)?;
        if r.status != 200 {
            error!("Failed to get activity list, return code: {}", r.status);
            debug!("Request url: {}", http::safe_url(&r.url));
            return Ok(Vec::new());
        }
        let data = r.json().unwrap_or(Value::Null);
        if data.get("result").and_then(Value::as_i64) != Some(1) {
            error!(
                "Unknown status: {} {}",
                data.get("result").map(py_str).unwrap_or_default(),
                data.get("errorMsg").map(py_str).unwrap_or_default()
            );
            return Ok(Vec::new());
        }
        Ok(data["data"]["activeList"].as_array().cloned().unwrap_or_default())
    }

    pub fn get_course_point(&self, course_id: &str, clazz_id: &str, cpi: &str) -> Result<decode::CoursePoints> {
        let url = format!(
            "https://mooc2-ans.chaoxing.com/mooc2-ans/mycourse/studentcourse?courseid={course_id}&clazzid={clazz_id}&cpi={cpi}&ut=s"
        );
        trace!("开始读取课程所有章节...");
        let r = self.session().send(Request::get(url))?;
        info!("课程章节读取成功...");
        Ok(decode::decode_course_point(&r.text()))
    }

    fn cards_request(&self, course: &Obj, knowledge: &str, num: &str) -> Request {
        Request::get(CARDS_URL)
            .query("clazzid", get_str(course, "clazzId"))
            .query("courseid", get_str(course, "courseId"))
            .query("knowledgeid", knowledge)
            .query("ut", "s")
            .query("cpi", get_str(course, "cpi"))
            .query("v", CARDS_V)
            .query("mooc2", 1)
            .query("num", num)
    }

    /// The chapter's task points (jobs) and its card info. A failed request is an error, not "no
    /// task points" (the chapter would count as done unchecked).
    pub fn get_job_list(&self, course: &Obj, point: &Obj) -> Result<(Vec<Obj>, Obj)> {
        self.rate.limit(false, 0.0, 0.0);
        let knowledge = get_str(point, "id");
        let mut jobs = Vec::new();
        let mut info = Obj::new();
        for num in ["0", "1", "2", "3", "4", "5", "6"] {
            trace!("开始读取章节所有任务点...");
            let r = self.session().send(self.cards_request(course, &knowledge, num))?;
            if r.status != 200 {
                return Err(TaskError::other(format!("读取章节任务点失败（HTTP {}）", r.status)));
            }
            let card = decode::decode_course_card(&r.text());
            if crate::util::get_bool(&card.info, "notOpen") {
                info!("该章节未开放");
                return Ok((Vec::new(), card.info));
            }
            for mut j in card.jobs {
                j.entry("card_num").or_insert(json!(num));
                j.entry("knowledgeid").or_insert(json!(knowledge));
                jobs.push(j);
            }
            for (k, v) in card.info {
                info.insert(k, v);
            }
        }
        if jobs.is_empty() {
            info!("章节没有需要完成的任务点（只有文字等内容）: {}", get_str(point, "title"));
            self.study_emptypage(course, point)?;
        }
        info!("章节任务点读取成功...");
        Ok((jobs, info))
    }

    /// True: 学习通 shows the task point as passed; false: shown, not passed; None: could not tell.
    pub fn card_state(&self, course: &Obj, job: &Obj) -> Option<bool> {
        let num = job.get("card_num").map(py_str)?;
        let knowledge = get_str(job, "knowledgeid");
        if knowledge.is_empty() {
            return None;
        }
        let r = match self.session().send(self.cards_request(course, &knowledge, &num)) {
            Ok(r) => r,
            Err(e) => {
                debug!("读取任务点卡片失败: {}", e);
                return None;
            }
        };
        let mine: Vec<Obj> = card_attachments(&r.text())
            .into_iter()
            .filter_map(|c| c.as_object().cloned())
            .filter(|c| same_card(c, job))
            .collect();
        if mine.is_empty() {
            return None;
        }
        Some(mine.iter().any(|c| c.get("isPassed").is_some_and(crate::util::truthy)))
    }

    pub fn card_passed(&self, course: &Obj, job: &Obj) -> bool {
        self.card_state(course, job) == Some(true)
    }

    // ------------------------------------------------------------- video

    /// One progress report. (passed, state): state 200 ok, 403 refused, 0 not delivered / unreadable.
    #[allow(clippy::too_many_arguments)]
    pub fn video_progress_log(
        &self,
        course: &Obj,
        job: &mut Obj,
        dtoken: &str,
        duration: i64,
        playing: i64,
        kind: &str,
        isdrag: i32,
    ) -> Result<(bool, u16)> {
        let referer = if kind == "Video" { VIDEO_REFERER } else { AUDIO_REFERER };
        self.video_log.limit(true, 0.0, 2.0);
        let other = get_str(job, "otherinfo");
        if other.contains("courseId") {
            error!("{}", other);
            return Err(TaskError::other("this is not possible"));
        }
        let uid = self.get_uid()?;
        let clazz = get_str(course, "clazzId");
        let jobid = get_str(job, "jobid");
        let object = get_str(job, "objectid");
        let enc = video_enc(&clazz, &uid, &jobid, &object, playing, duration);
        let mut params: Vec<(String, String)> = vec![
            ("clazzId".into(), clazz),
            ("playingTime".into(), playing.to_string()),
            ("duration".into(), duration.to_string()),
            ("clipTime".into(), format!("0_{duration}")),
            ("objectId".into(), object),
            ("otherInfo".into(), other),
            ("courseId".into(), get_str(course, "courseId")),
            ("jobid".into(), jobid.clone()),
            ("userid".into(), uid),
            ("isdrag".into(), isdrag.to_string()),
            ("view".into(), "pc".into()),
            ("enc".into(), enc),
            ("dtype".into(), kind.into()),
        ];
        for key in ["videoFaceCaptureEnc", "attDuration", "attDurationEnc"] {
            if let Some(v) = job.get(key).filter(|v| crate::util::truthy(v)) {
                params.push((key.into(), py_str(v)));
            }
        }
        let url = format!(
            "https://mooc1.chaoxing.com/mooc-ans/multimedia/log/a/{}/{dtoken}",
            get_str(course, "cpi")
        );

        let blocked_name = {
            let n = get_str(job, "name");
            if n.is_empty() {
                jobid.clone()
            } else {
                n
            }
        };
        let send = |rt: &str| -> Result<Option<Response>> {
            let req = Request::get(&url)
                .queries(params.iter().cloned())
                .query("rt", rt)
                .query("_t", timestamp())
                .header("Referer", referer);
            let res = match self.session().send(req.clone()) {
                Ok(r) => r,
                Err(e) => {
                    warn!("视频进度上报请求失败 (jobid={}): {}", jobid, e);
                    return Ok(None);
                }
            };
            let text = res.text();
            if res.status == 403 || text.contains("验证码") || text.contains("validate") {
                warn!("检测到验证码拦截，正在尝试自动通过验证码...");
                telemetry::count("captcha.seen");
                let ua = http::CHROME_UA;
                if crate::captcha::solve(ua) {
                    let req = Request::get(&url)
                        .queries(params.iter().cloned())
                        .query("rt", rt)
                        .query("_t", timestamp())
                        .header("Referer", referer);
                    return match self.session().send(req) {
                        Ok(r) => Ok(Some(r)),
                        Err(e) => {
                            warn!("验证码通过后进度上报失败 (jobid={}): {}", jobid, e);
                            Ok(None)
                        }
                    };
                }
                stopped()?;
                // 3 tries failed (often the captcha image itself cannot be fetched): the chapter
                // scheduler cools down, logs in again and starts the chapter over
                return Err(TaskError::CaptchaBlocked(blocked_name.clone()));
            }
            Ok(Some(res))
        };

        let rt = job_rt(job);
        let resp = if !rt.is_empty() {
            trace!("Got rt: {}", rt);
            job.insert("rt".into(), json!(rt));
            send(&rt)?
        } else {
            warn!("Failed to get rt");
            let mut last = None;
            let fallbacks: Vec<String> = crate::rules::list_f64("video.rt_fallback", &[0.9, 1.0])
                .iter()
                .map(|v| if v.fract() == 0.0 { format!("{v:.0}") } else { v.to_string() })
                .collect();
            for rt in fallbacks.iter().map(String::as_str) {
                let Some(r) = send(rt)? else { continue };
                if r.status == 200 {
                    return Ok(parse_progress_response(&r, job));
                } else if r.status == 403 {
                    warn!("出现403报错, 正常尝试切换rt");
                    last = Some(r);
                } else {
                    warn!(
                        "未知错误 jobid={}, status_code={}, 摘要:\n{}",
                        jobid,
                        r.status,
                        r.text().chars().take(200).collect::<String>()
                    );
                    last = Some(r);
                    break;
                }
            }
            last
        };
        let Some(r) = resp else { return Ok((false, 0)) };
        if r.status == 200 {
            return Ok(parse_progress_response(&r, job));
        }
        if r.status == 403 {
            debug!(
                "视频进度上报返回403, jobid={}, 摘要={}",
                jobid,
                r.text().chars().take(200).collect::<String>()
            );
            error!(
                "出现403报错, 尝试修复无效, 正在跳过当前任务点... (任务ID {}, 接口 {})",
                jobid,
                http::safe_url(&r.url)
            );
            return Ok((false, 403));
        }
        error!(
            "视频进度上报未知错误: 状态码 {} (任务ID {}, 接口 {})",
            r.status,
            jobid,
            http::safe_url(&r.url)
        );
        Ok((false, r.status))
    }

    pub fn refresh_video_status(&self, job: &Obj, kind: &str) -> Option<Value> {
        self.rate.limit(true, 0.0, 0.2);
        let referer = if kind == "Video" { VIDEO_REFERER } else { AUDIO_REFERER };
        let url = format!(
            "https://mooc1.chaoxing.com/ananas/status/{}?k={}&flag=normal",
            get_str(job, "objectid"),
            self.get_fid()
        );
        let r = match self.session().send(Request::get(url).header("Referer", referer).timeout_all(8.0)) {
            Ok(r) => r,
            Err(e) => {
                debug!("刷新视频状态失败: {}", e);
                return None;
            }
        };
        if r.status != 200 {
            debug!("刷新视频状态返回码异常: {}", r.status);
            return None;
        }
        let data = r.json()?;
        if data.get("status").and_then(Value::as_str) == Some("success") {
            return Some(data);
        }
        debug!("视频状态接口返回失败: {}", r.text().chars().take(200).collect::<String>());
        None
    }

    fn recover_after_forbidden(&self, job: &Obj, kind: &str) -> Option<Value> {
        self.update_cookies();
        if let Some(v) = self.refresh_video_status(job, kind) {
            return Some(v);
        }
        if self.relogin_if_needed() {
            return self.refresh_video_status(job, kind);
        }
        None
    }

    /// Watch one video / audio. However it ends, exactly one result line follows that the window
    /// reads to close the task's progress row: 任务完成 / 任务待确认 / 任务未完成.
    pub fn study_video(&self, course: &Obj, job: &mut Obj, kind: &str) -> Result<StudyResult> {
        let name = job_name(job);
        let result = self.study_video_inner(course, job, kind);
        let outcome = match &result {
            Ok(StudyResult::Success) => {
                if job.remove("_unconfirmed").is_some() {
                    "任务待确认"
                } else {
                    "任务完成"
                }
            }
            _ => "任务未完成",
        };
        info!("{}: {}", outcome, name);
        result
    }

    fn confirm_end(&self, course: &Obj, job: &mut Obj, dtoken: &str, duration: i64, kind: &str) -> Result<bool> {
        let started = Instant::now();
        for (i, wait) in end_card_waits().iter().enumerate() {
            info!("已到结尾，等待平台确认（第 {} 次查看任务点）", i + 1);
            wait_paused(*wait)?;
            if self.card_passed(course, job) {
                info!(
                    "平台已确认完成（任务点显示完成，用时 {:.0} 秒）: {}",
                    started.elapsed().as_secs_f64(),
                    get_str(job, "name")
                );
                return Ok(true);
            }
        }
        let mut passed = match self.video_progress_log(course, job, dtoken, duration, duration, kind, 4) {
            Ok((p, _)) => p,
            Err(TaskError::CaptchaBlocked(_)) => {
                warn!("结尾确认时遇到验证码，不再重复上报: {}", get_str(job, "name"));
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        if !passed {
            wait_paused(END_FINAL_WAIT)?;
            passed = self.card_passed(course, job);
        }
        if passed {
            info!(
                "平台已确认完成（用时 {:.0} 秒）: {}",
                started.elapsed().as_secs_f64(),
                get_str(job, "name")
            );
        }
        Ok(passed)
    }

    /// Watched to the end, not confirmed yet: not a failure (the catch-up pass looks again).
    fn unconfirmed(job: &mut Obj) -> StudyResult {
        telemetry::count("video.unconfirmed");
        job.insert("_unconfirmed".into(), json!(true));
        warn!("视频已看到结尾，平台暂未确认完成，补漏时再确认: {}", job_name(job));
        StudyResult::Success
    }

    fn study_video_inner(&self, course: &Obj, job: &mut Obj, kind: &str) -> Result<StudyResult> {
        let Some(info) = self.refresh_video_status(job, kind) else {
            error!("无法读取视频状态，任务跳过: {}", job_name(job));
            return Ok(StudyResult::Error);
        };
        emit_video_preview(&info, job);
        let mut dtoken = info
            .get("dtoken")
            .map(py_str)
            .filter(|s| !s.is_empty() && s != "None")
            .unwrap_or_default();
        let mut duration = info
            .get("duration")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        if dtoken.is_empty() || duration <= 0 {
            error!("视频状态缺少有效的 dtoken 或 duration: {}", job_name(job));
            return Ok(StudyResult::Error);
        }
        let name = get_str(job, "name");
        let recorded_ms = job
            .get("playTime")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        let mut play_time = (recorded_ms / 1000).clamp(0, duration) as f64;
        let mut last_iter = Instant::now();
        let mut wait_time = rand_f64(30.0, 90.0) as i64 as f64;
        info!("开始任务: {}, 总时长: {}s, 已进行: {}s", name, duration, play_time as i64);

        let mut forbidden_retry = 0;
        let pt = play_time as i64;
        let recorded = format!("{pt}/{duration}s（{}%）", pt * 100 / duration);
        let (mut passed, state) = self.video_progress_log(course, job, &dtoken, duration, pt, kind, 3)?;
        if passed {
            info!("平台确认已完成（按已记录的进度 {}）: {}", recorded, name);
            return Ok(StudyResult::Success);
        }
        if state != 200 && state != 403 {
            error!("首次视频进度上报失败，状态码: {}", state);
            return Ok(StudyResult::Error);
        }
        if pt >= duration - 5 {
            passed = self.card_passed(course, job);
            if !passed {
                passed = self.video_progress_log(course, job, &dtoken, duration, duration, kind, 4)?.0;
            }
            if passed {
                info!("平台确认已完成（按已记录的进度）: {}", name);
                return Ok(StudyResult::Success);
            }
            warn!("平台记录已看到结尾（{}）但未确认完成，从头重新观看: {}", recorded, name);
            play_time = 0.0;
            let (p, _) = self.video_progress_log(course, job, &dtoken, duration, 0, kind, 3)?;
            if p {
                info!("平台确认已完成: {}", name);
                return Ok(StudyResult::Success);
            }
            last_iter = Instant::now();
        }
        let mut last_log_time = play_time;
        let mut report_failures = 0u32;
        while !passed {
            stopped()?;
            if play_time - last_log_time >= wait_time || play_time as i64 == duration {
                let at_end = play_time as i64 >= duration;
                let (p, state) =
                    match self.video_progress_log(course, job, &dtoken, duration, play_time as i64, kind, if at_end { 4 } else { 0 }) {
                        Ok(v) => v,
                        Err(TaskError::CaptchaBlocked(n)) => {
                            if !at_end {
                                return Err(TaskError::CaptchaBlocked(n));
                            }
                            warn!("结尾上报遇到验证码，不重新开始本章: {}", name);
                            wait_paused(END_FINAL_WAIT)?;
                            if self.card_passed(course, job) {
                                info!("平台已确认完成（任务点显示完成）: {}", name);
                                break;
                            }
                            return Ok(Self::unconfirmed(job));
                        }
                        Err(e) => return Err(e),
                    };
                passed = p;
                if state == 403 {
                    if forbidden_retry >= 2 {
                        warn!("403重试失败, 跳过当前任务");
                        return Ok(StudyResult::Forbidden);
                    }
                    forbidden_retry += 1;
                    warn!("出现403报错, 正在尝试刷新会话状态 (第{}次)", forbidden_retry);
                    stop::sleep(rand_f64(2.0, 4.0));
                    let meta = self.recover_after_forbidden(job, kind);
                    let fresh_duration = meta
                        .as_ref()
                        .and_then(|m| m.get("duration"))
                        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                        .unwrap_or(0);
                    let fresh_token = meta.as_ref().and_then(|m| m.get("dtoken")).map(py_str).unwrap_or_default();
                    if !fresh_token.is_empty() && fresh_duration > 0 {
                        dtoken = fresh_token;
                        duration = fresh_duration;
                        if let Some(p) = meta
                            .as_ref()
                            .and_then(|m| m.get("playTime"))
                            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                        {
                            let p = if p > duration { p / 1000 } else { p };
                            play_time = p.clamp(0, duration) as f64;
                        }
                        debug!("刷新后的持续时间: {}, 播放时间: {}", duration, play_time);
                        continue;
                    }
                    error!("会话恢复失败，刷新后的元数据缺少必要字段 (dtoken, duration)");
                    return Ok(StudyResult::Error);
                } else if !passed && state == 0 {
                    // not delivered (connection reset, no network): wait for the network or retry
                    report_failures += 1;
                    if !net::online(Duration::from_secs(3)) {
                        net::wait_for_network();
                        report_failures = 0;
                    } else if report_failures >= report_retries() {
                        error!("视频进度连续 {} 次上报失败: {}", report_failures, name);
                        return Ok(StudyResult::Error);
                    } else {
                        warn!("视频进度上报没有成功，稍后重试（第 {} 次）", report_failures);
                        wait_paused(3.0 * report_failures as f64)?;
                    }
                    last_iter = Instant::now();
                    continue;
                } else if !passed && state != 200 {
                    return Ok(StudyResult::Error);
                }
                report_failures = 0;
                if !passed && at_end {
                    if self.confirm_end(course, job, &dtoken, duration, kind)? {
                        break;
                    }
                    return Ok(Self::unconfirmed(job));
                }
                wait_time = rand_f64(30.0, 90.0) as i64 as f64;
                last_log_time = play_time;
                trace!("Progress logged");
            }
            if passed {
                break;
            }
            // paused time is not watching time
            let paused = pause::wait_if_paused();
            if paused > 0.0 {
                last_iter += Duration::from_secs_f64(paused);
            }
            if preview_refresh_requested() {
                if let Some(fresh) = self.refresh_video_status(job, kind) {
                    emit_video_preview(&fresh, job);
                }
            }
            let dt = Instant::now().saturating_duration_since(last_iter).as_secs_f64();
            last_iter = Instant::now();
            play_time = (play_time + dt).min(duration as f64);
            progress(&name, play_time, duration as f64);
            stop::sleep(THRESHOLD);
        }
        progress(&name, duration as f64, duration as f64);
        Ok(StudyResult::Success)
    }

    // ------------------------------------------------------------- documents, reading, pages

    pub fn study_document(&self, course: &Obj, job: &Obj) -> Result<StudyResult> {
        static NODE: Lazy<Regex> = Lazy::new(|| Regex::new(r"nodeId_(.*?)-").unwrap());
        let other = get_str(job, "otherinfo");
        let jtoken = get_str(job, "jtoken");
        let Some(node) = NODE.captures(&other).map(|c| c[1].to_string()) else {
            warn!("课件缺少完成所需的参数（nodeId / jtoken）: {}", get_str(job, "name"));
            return Ok(StudyResult::Error);
        };
        if jtoken.is_empty() {
            warn!("课件缺少完成所需的参数（nodeId / jtoken）: {}", get_str(job, "name"));
            return Ok(StudyResult::Error);
        }
        let url = format!(
            "https://mooc1.chaoxing.com/ananas/job/document?jobid={}&knowledgeid={node}&courseid={}&clazzid={}&jtoken={jtoken}&_dc={}",
            get_str(job, "jobid"),
            get_str(course, "courseId"),
            get_str(course, "clazzId"),
            timestamp()
        );
        let r = self.session().send(Request::get(url))?;
        if r.status != 200 {
            return Ok(StudyResult::Error);
        }
        if let Some(data) = r.json() {
            if data.get("status") == Some(&Value::Bool(false)) {
                warn!("课件完成请求被拒绝: {}", data.get("msg").map(py_str).unwrap_or_default());
                return Ok(StudyResult::Error);
            }
        }
        Ok(StudyResult::Success)
    }

    pub fn study_read(&self, course: &Obj, job: &Obj, info: &Obj) -> Result<StudyResult> {
        let req = Request::get("https://mooc1.chaoxing.com/ananas/job/readv2")
            .query("jobid", get_str(job, "jobid"))
            .query("knowledgeid", get_str(info, "knowledgeid"))
            .query("jtoken", get_str(job, "jtoken"))
            .query("courseid", get_str(course, "courseId"))
            .query("clazzid", get_str(course, "clazzId"));
        let r = self.session().send(req)?;
        if r.status != 200 {
            error!("阅读任务学习失败 -> [{}]{}", r.status, r.text());
            return Ok(StudyResult::Error);
        }
        info!(
            "阅读任务学习 -> {}",
            r.json().and_then(|v| v.get("msg").map(py_str)).unwrap_or_default()
        );
        Ok(StudyResult::Success)
    }

    fn study_ajax(&self, course: &Obj, point: &Obj) -> Result<Response> {
        let req = Request::get("https://mooc1.chaoxing.com/mooc-ans/mycourse/studentstudyAjax")
            .query("courseId", get_str(course, "courseId"))
            .query("clazzid", get_str(course, "clazzId"))
            .query("chapterId", get_str(point, "id"))
            .query("cpi", get_str(course, "cpi"))
            .query("verificationcode", "")
            .query("mooc2", 1)
            .query("microTopicId", 0)
            .query("editorPreview", 0)
            .timeout_all(8.0);
        Ok(self.session().send(req)?)
    }

    pub fn study_emptypage(&self, course: &Obj, point: &Obj) -> Result<StudyResult> {
        let r = self.study_ajax(course, point)?;
        if r.status != 200 {
            error!("空页面任务失败 -> [{}]{}", r.status, get_str(point, "title"));
            return Ok(StudyResult::Error);
        }
        info!("空页面任务完成 -> {}", get_str(point, "title"));
        Ok(StudyResult::Success)
    }

    fn send_monitor_heartbeat(&self, course: &Obj, point: &Obj) {
        let callback = format!("jsonp{}", crate::util::rand_i64(100_000_000_000_000_000, 999_999_999_999_999_999));
        let referer = format!(
            "https://mooc1.chaoxing.com/mycourse/studentstudy?chapterId={}&courseId={}&clazzid={}&cpi={}&mooc2=1",
            get_str(point, "id"),
            get_str(course, "courseId"),
            get_str(course, "clazzId"),
            get_str(course, "cpi")
        );
        let req = Request::get("https://detect.chaoxing.com/api/monitor")
            .query("version", timestamp())
            .query("refer", "http://i.mooc.chaoxing.com")
            .query("from", "")
            .query("fid", self.get_fid())
            .query("jsoncallback", callback)
            .query("t", timestamp())
            .header("Referer", referer)
            .timeout_all(5.0);
        match self.session().send(req) {
            Ok(r) => trace!("Monitor heartbeat sent -> {}", r.status),
            Err(e) => trace!("Monitor heartbeat failed (non-critical): {}", e),
        }
    }

    fn send_setlog(&self, html: &str) {
        static SETLOG: Lazy<Regex> =
            Lazy::new(|| Regex::new(r#"<script[^>]+src="(https://fystat-ans\.chaoxing\.com/log/setlog[^"]+)""#).unwrap());
        let Some(url) = SETLOG.captures(html).map(|c| c[1].replace("&amp;", "&")) else {
            trace!("未在响应中找到 setlog URL");
            return;
        };
        match self.session().send(Request::get(url).timeout_all(5.0)) {
            Ok(r) => trace!("Setlog sent -> {}", r.status),
            Err(e) => trace!("Setlog failed (non-critical): {}", e),
        }
    }

    /// Visit chapters (setlog + monitor heartbeats 30 s apart) until `target` visits were made.
    pub fn increase_chapter_learning_count(&self, course: &Obj, points: &[Obj], target: u32) -> Result<StudyResult> {
        let mut total = 0;
        let mut failures = 0;
        info!("开始增加章节学习次数, 目标总次数: {}, 章节数: {}", target, points.len());
        if points.is_empty() {
            warn!("章节列表为空, 跳过章节学习次数增加");
            return Ok(StudyResult::Success);
        }
        while total < target {
            for point in points {
                if total >= target {
                    break;
                }
                stopped()?;
                self.rate.limit(true, 0.0, 0.2);
                let html = match self.study_ajax(course, point) {
                    Ok(r) if r.status == 200 => {
                        info!("章节访问成功 -> {}", get_str(point, "title"));
                        r.text()
                    }
                    Ok(r) => {
                        error!("章节访问失败 -> [{}]{}", r.status, get_str(point, "title"));
                        String::new()
                    }
                    Err(e) => {
                        if e.is_network() {
                            return Err(e);
                        }
                        String::new()
                    }
                };
                if html.is_empty() {
                    error!("章节学习次数增加失败, 当前章节: {}", get_str(point, "title"));
                    failures += 1;
                    if failures >= 10 {
                        error!("章节学习次数增加连续失败 {} 次, 终止任务", failures);
                        return Ok(StudyResult::Error);
                    }
                    continue;
                }
                failures = 0;
                self.send_setlog(&html);
                self.send_monitor_heartbeat(course, point);
                if !stop::sleep(30.0) {
                    stopped()?;
                }
                self.send_monitor_heartbeat(course, point);
                total += 1;
                info!("章节学习次数进度: {}/{}", total, target);
            }
        }
        info!("章节学习次数增加完成, 共完成: {} 次", total);
        Ok(StudyResult::Success)
    }

    // ------------------------------------------------------------- chapter tests

    pub fn post_work_form(&self, fields: &[(String, String)]) -> Result<Response> {
        let req = Request::post("https://mooc1.chaoxing.com/mooc-ans/work/addStudentWorkNew")
            .form(fields.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .header("Host", "mooc1.chaoxing.com")
            .header("sec-ch-ua-platform", "\"Windows\"")
            .header("X-Requested-With", "XMLHttpRequest")
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0.0.0 Safari/537.36 Edg/129.0.0.0")
            .header("Accept", "application/json, text/javascript, */*; q=0.01")
            .header("sec-ch-ua", "\"Microsoft Edge\";v=\"129\", \"Not=A?Brand\";v=\"8\", \"Chromium\";v=\"129\"")
            .header("Content-Type", "application/x-www-form-urlencoded; charset=UTF-8")
            .header("sec-ch-ua-mobile", "?0")
            .header("Origin", "https://mooc1.chaoxing.com")
            .header("Sec-Fetch-Site", "same-origin")
            .header("Sec-Fetch-Mode", "cors")
            .header("Sec-Fetch-Dest", "empty")
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8,en-GB;q=0.7,en-US;q=0.6,ja;q=0.5");
        Ok(self.session().send(req)?)
    }

    /// Look up and fill in every question's answer (`q.answer`); shared by chapter tests and
    /// homework. Unmatched questions get a random answer. Returns (found, sources, origins).
    pub fn fill_answers(&self, qs: &mut [Question], delay: f64, feedback: &[String]) -> (usize, Vec<String>, Vec<String>) {
        let total = qs.len();
        let mut answers = self.tiku.query_all(qs, delay, feedback);
        answers.resize(total, (None, None));
        let mut found = 0;
        let mut sources = Vec::with_capacity(total);
        let mut origins = Vec::with_capacity(total);
        for (q, (res, origin)) in qs.iter_mut().zip(answers) {
            origins.push(origin.unwrap_or_default());
            debug!("当前题目信息 -> {}", q.to_json());
            let res = res.filter(|r| !r.is_empty());
            let mut answer = String::new();
            let mut source = "random";
            match res {
                None => answer = matching::random_answer(&q.options, &q.qtype),
                Some(res) => {
                    match q.qtype.as_str() {
                        "multiple" => {
                            if let (Some(options), Some(res_list)) = (matching::multi_cut(&q.options), matching::multi_cut(&res)) {
                                for a in matching::clean_res(&res_list) {
                                    if let Some(o) = options.iter().find(|o| matching::is_subsequence(&a, o)) {
                                        answer.push_str(&o.chars().take(1).collect::<String>());
                                    } else {
                                        answer.push_str(&matching::best_option_by_similarity(
                                            &a,
                                            &options,
                                            crate::rules::f64_or("match.similarity", 0.8),
                                        ));
                                    }
                                }
                                let mut letters: Vec<char> = answer.chars().collect();
                                letters.sort();
                                letters.dedup();
                                answer = letters.into_iter().collect();
                            }
                        }
                        "single" => {
                            if let Some(options) = matching::multi_cut(&q.options) {
                                let t = matching::clean_res(std::slice::from_ref(&res));
                                if let Some(first) = t.first() {
                                    if let Some(o) = options.iter().find(|o| matching::is_subsequence(first, o)) {
                                        answer = o.chars().take(1).collect();
                                    }
                                    if answer.is_empty() {
                                        answer = matching::best_option_by_similarity(
                                            first,
                                            &options,
                                            crate::rules::f64_or("match.similarity", 0.8),
                                        );
                                    }
                                }
                            }
                        }
                        "judgement" => {
                            answer = if self.tiku.judgement_select(&res) {
                                "true".into()
                            } else {
                                "false".into()
                            }
                        }
                        _ => answer = res.clone(),
                    }
                    if answer.is_empty() {
                        warn!("找到答案但答案未能匹配 -> {}\t随机选择答案", res);
                        answer = matching::random_answer(&q.options, &q.qtype);
                    } else {
                        info!("成功获取到答案：{}", answer);
                        source = "cover";
                        found += 1;
                    }
                }
            }
            sources.push(source.to_string());
            q.answer = answer;
            info!("{} 填写答案为 {}", q.title, q.answer);
        }
        (found, sources, origins)
    }

    fn work_page_request(&self, course: &Obj, job: &Obj, info: &Obj, fallback_cpi: &str) -> Request {
        let jobid = get_str(job, "jobid");
        let pick = |k: &str| {
            let v = get_str(info, k);
            if v.is_empty() {
                get_str(job, k)
            } else {
                v
            }
        };
        let mut cpi = pick("cpi");
        if cpi.is_empty() {
            cpi = fallback_cpi.to_string();
        }
        Request::get("https://mooc1.chaoxing.com/mooc-ans/api/work")
            .query("api", "1")
            .query("workId", jobid.replace("work-", ""))
            .query("jobid", &jobid)
            .query("originJobId", &jobid)
            .query("needRedirect", "true")
            .query("skipHeader", "true")
            .query("knowledgeid", pick("knowledgeid"))
            .query("ktoken", pick("ktoken"))
            .query("cpi", cpi)
            .query("ut", "s")
            .query("clazzId", get_str(course, "clazzId"))
            .query("type", "")
            .query("enc", get_str(job, "enc"))
            .query("mooc2", "1")
            .query("courseid", get_str(course, "courseId"))
    }

    pub fn study_work(&self, course: &Obj, job: &mut Obj, info: &Obj) -> Result<StudyResult> {
        if self.tiku.disabled {
            return Ok(StudyResult::Success);
        }
        let title = {
            let n = get_str(job, "name");
            if n.is_empty() {
                get_str(job, "jobid")
            } else {
                n
            }
        };
        enum Fetch {
            Ok(String, decode::QuestionForm),
            Graded,
            NotCreated,
            Failed(String, u16, String),
        }
        // up to 3 tries a second apart (tenacity in the Python version)
        let fetch = || -> Result<Fetch> {
            let mut last = (0u16, String::new(), String::new());
            for attempt in 0..3 {
                if attempt > 0 {
                    stop::sleep(1.0);
                }
                let r = match self.session().send(self.work_page_request(course, job, info, "")) {
                    Ok(r) => r,
                    Err(e) => {
                        if attempt == 2 {
                            return Err(e.into());
                        }
                        last.2 = "ConnectionError".into();
                        continue;
                    }
                };
                let text = r.text();
                if text.contains("教师未创建完成该测验") {
                    return Ok(Fetch::NotCreated);
                }
                if matching::is_graded_work_page(&r.url, &text) {
                    return Ok(Fetch::Graded);
                }
                let form = decode::decode_questions_info(&text);
                match form {
                    Ok(f) if r.status == 200 && !f.questions.is_empty() => return Ok(Fetch::Ok(text, f)),
                    Ok(_) => {
                        warn!("无效响应 (Code: {}), 重试中...", r.status);
                        last = (r.status, text, "RuntimeError".into());
                    }
                    Err(e) => {
                        warn!("无效响应 (Code: {}), 重试中...", r.status);
                        last = (r.status, text, e.kind().into());
                    }
                }
            }
            Ok(Fetch::Failed(last.2, last.0, last.1))
        };

        let max_retries = if self.opts.work_redo_enabled {
            self.opts.work_max_retries.max(1)
        } else {
            0
        };
        let delay = self.opts.query_delay;
        let mut feedback: Vec<String> = Vec::new();
        let mut last_score: Option<f64> = None;

        for attempt in 0..=max_retries {
            if attempt > 0 {
                warn!("章节检测重做第 {}/{} 轮，携带上一轮错误反馈重新作答", attempt, max_retries);
                stop::sleep(2.0);
            }
            stopped()?;
            let (_html, mut form) = match fetch()? {
                Fetch::Ok(h, f) => (h, f),
                Fetch::Graded => {
                    telemetry::count("work.graded_skip");
                    if attempt > 0 {
                        info!(
                            "章节检测已批阅，不能再次作答，保留已提交的成绩 {} 分",
                            last_score.map(|s| s.to_string()).unwrap_or("None".into())
                        );
                    } else {
                        info!("章节检测已提交并批阅，不再重复提交: {}", title);
                    }
                    return Ok(StudyResult::Success);
                }
                Fetch::NotCreated => {
                    warn!("跳过章节检测: 教师未创建完成该测验");
                    return Ok(StudyResult::Success);
                }
                Fetch::Failed(kind_name, status, text) => {
                    if attempt > 0 {
                        warn!(
                            "无法重做章节检测（可能只允许作答一次），保留已提交的成绩 {} 分",
                            last_score.map(|s| s.to_string()).unwrap_or("None".into())
                        );
                        return Ok(StudyResult::Success);
                    }
                    match matching::classify_empty_work_page(status, &text) {
                        "submitted" => {
                            info!("章节检测已经提交过（待批阅 / 已批阅），跳过: {}", title);
                            return Ok(StudyResult::Success);
                        }
                        k @ ("closed" | "empty") => {
                            let why = if k == "closed" {
                                "已截止或未到作答时间"
                            } else {
                                "页面上没有读到题目"
                            };
                            warn!("章节检测无法自动作答（{}），请到学习通确认: {}", why, title);
                            job.insert("work_problem".into(), json!(k));
                            return Ok(StudyResult::NeedsUser);
                        }
                        _ => {
                            error!("获取章节检测题目失败, 达到最大重试次数: {}", kind_name);
                            return Ok(work_error(job, "fetch", &kind_name));
                        }
                    }
                }
            };

            let submit_now = form.field("pyFlag").unwrap_or("").is_empty();
            event::work_preview(json!({"phase": "questions", "title": title, "cover_rate": 0, "submit": submit_now,
                                       "questions": work_preview_questions(&form.questions, &[], &[])}));

            let total = form.questions.len();
            let (found, sources, origins) = self.fill_answers(&mut form.questions, delay, &feedback);
            let cover_rate = found as f64 / total as f64 * 100.0;
            info!("章节检测题库覆盖率： {:.0}%", cover_rate);
            let py_flag = if self.tiku.submit_params() == "1" {
                "1"
            } else if self.tiku.is_manual()
                || cover_rate >= self.tiku.cover_rate * 100.0
                || self.rollback_times.load(Ordering::Relaxed) >= 1
            {
                ""
            } else {
                info!("章节检测题库覆盖率低于{:.0}%，不予提交", self.tiku.cover_rate * 100.0);
                "1"
            };
            form.set_field("pyFlag", py_flag);
            let mut fields = form.fields.clone();
            fields.retain(|(k, _)| k != "answerwqbid");
            fields.push(("answerwqbid".into(), form.answerwqbid()));
            for (i, q) in form.questions.iter().enumerate() {
                let ans = if py_flag == "1" && sources[i] != "cover" {
                    String::new()
                } else {
                    q.answer.clone()
                };
                fields.push((format!("answer{}", q.id), ans));
                fields.push((format!("answertype{}", q.id), q.type_code.clone()));
            }
            event::work_preview(
                json!({"phase": "filled", "title": title, "cover_rate": cover_rate.round() as i64, "submit": py_flag.is_empty(),
                                       "questions": work_preview_questions(&form.questions, &sources, &origins)}),
            );

            let verb = if py_flag.is_empty() { "提交" } else { "保存" };
            let res = self.post_work_form(&fields)?;
            if res.status == 200 {
                let Some(data) = res.json() else {
                    error!(
                        "提交答题后学习通返回的不是预期内容: {}",
                        res.text().chars().take(200).collect::<String>()
                    );
                    return Ok(work_error(job, "submit", "not-json"));
                };
                let msg = data.get("msg").map(py_str).unwrap_or_default();
                if data.get("status").is_some_and(crate::util::truthy) {
                    info!("{}答题成功 -> {}", verb, msg);
                    event::work_preview(
                        json!({"phase": if py_flag.is_empty() { "submitted" } else { "saved" }, "title": title, "msg": msg}),
                    );
                } else {
                    error!("{}答题失败 -> {}", verb, msg);
                    event::work_preview(json!({"phase": "failed", "title": title, "msg": msg}));
                    return Ok(work_error(job, "submit", &msg));
                }
            } else {
                error!("{}答题失败 -> {}", verb, res.text());
                event::work_preview(json!({"phase": "failed", "title": title, "msg": format!("HTTP {}", res.status)}));
                return Ok(work_error(job, "submit", &format!("HTTP {}", res.status)));
            }
            if !py_flag.is_empty() {
                return Ok(StudyResult::Success);
            }

            let Some(result) = self.check_work_result(course, job, info, &form) else {
                return Ok(StudyResult::Success);
            };
            let score = result.score;
            if result.all_correct {
                info!("章节检测全部正确（成绩 {} 分），通过！", score);
                return Ok(StudyResult::Success);
            }
            if score >= 99.95 {
                if result.unknown > 0 {
                    warn!(
                        "成绩 {} 分达到满分, 以分数为准通过（{} 题答案字段未能解析, 建议人工复核）",
                        score, result.unknown
                    );
                } else {
                    info!("逐题比对存在格式差异, 但成绩 {} 分达到满分, 以分数为准, 通过！", score);
                }
                return Ok(StudyResult::Success);
            }
            if result.unknown > 0 {
                warn!("{} 题答案字段解析失败且成绩 {} 分未达满分, 跳过重做判定", result.unknown, score);
                return Ok(StudyResult::Success);
            }
            feedback = result.feedback;
            let wrong = feedback.len();
            if attempt >= max_retries {
                warn!(
                    "章节检测有 {}/{} 题回答错误（成绩 {} 分），已保留本次成绩, 请人工检查处理",
                    wrong, total, score
                );
                return Ok(StudyResult::Success);
            }
            warn!(
                "章节检测有 {}/{} 题回答错误（成绩 {} 分），已将错误反馈给AI，准备重新作答提交 (第 {}/{} 轮)",
                wrong,
                total,
                score,
                attempt + 1,
                max_retries + 1
            );
            self.rollback_times.fetch_add(1, Ordering::Relaxed);
            last_score = Some(score);
        }
        error!("章节检测重试 {} 次仍未全部正确，请人工检查处理", max_retries + 1);
        Ok(work_error(job, "result", "not-all-correct"))
    }

    /// After submitting: the latest attempt's score and which answers were wrong (None: unknown).
    pub fn check_work_result(&self, course: &Obj, job: &Obj, info: &Obj, form: &decode::QuestionForm) -> Option<WorkResult> {
        let f = |k: &str| form.field(k).unwrap_or("").to_string();
        let mut work_id = f("workId");
        if work_id.is_empty() {
            work_id = f("workRelationId");
        }
        if work_id.is_empty() {
            work_id = get_str(job, "jobid").replace("work-", "");
        }
        let answer_id = f("workAnswerId");
        let course_id = get_str(course, "courseId");
        let class_id = get_str(course, "clazzId");
        let mut cpi = get_str(course, "cpi");
        if cpi.is_empty() {
            cpi = f("cpi");
        }
        let s = self.session();
        let mut records = Vec::new();
        for attempt in 0..5 {
            let req = Request::get("https://mooc1.chaoxing.com/mooc-ans/work/record-list")
                .queries([
                    ("courseId", &course_id),
                    ("classId", &class_id),
                    ("workId", &work_id),
                    ("workAnswerId", &answer_id),
                    ("cpi", &cpi),
                ])
                .queries([("api", "1"), ("mooc2", "1"), ("ut", "s")])
                .timeout_all(20.0);
            match s.send(req) {
                Ok(r) => {
                    records = matching::parse_work_record_list(&r.text());
                    if !records.is_empty() {
                        break;
                    }
                }
                Err(e) => warn!("获取章节检测作答记录失败 (第{}次): {}", attempt + 1, e),
            }
            if attempt < 4 {
                stop::sleep(1.5);
            }
        }
        if records.is_empty() {
            warn!("无法获取章节检测作答记录，尝试通过题目页状态判断");
            let r = match s.send(self.work_page_request(course, job, info, &cpi).timeout_all(20.0)) {
                Ok(r) => r,
                Err(e) => {
                    warn!("兜底判断章节检测状态失败: {}", e);
                    return None;
                }
            };
            let html = r.text();
            if html.contains("answerwqbid") {
                warn!("题目页仍可编辑, 推断章节检测未全部正确(未核对成绩)");
                return Some(WorkResult {
                    all_correct: false,
                    feedback: vec![],
                    score: 0.0,
                    times: 0,
                    unknown: 0,
                });
            }
            if html.contains("正确答案") && html.contains("我的答案") {
                let detail = matching::parse_work_record_detail(&html);
                if !detail.is_empty() {
                    static SCORE: Lazy<Regex> = Lazy::new(|| Regex::new(r"本次成绩<i>([\d.]+)</i>分").unwrap());
                    let score = SCORE.captures(&html).and_then(|c| c[1].parse().ok()).unwrap_or(0.0);
                    let (all_correct, feedback, unknown) = judge(&detail, false);
                    return Some(WorkResult {
                        all_correct,
                        feedback,
                        score,
                        times: 0,
                        unknown,
                    });
                }
            }
            return None;
        }
        let latest = records.iter().map(|r| r.0).max().unwrap_or(0);
        // dict(records): the last entry for a times value wins
        let score = records.iter().rev().find(|r| r.0 == latest).map(|r| r.1).unwrap_or(0.0);
        let req = Request::get("https://mooc1.chaoxing.com/mooc-ans/work/record-detail")
            .queries([
                ("courseId", course_id.as_str()),
                ("classId", &class_id),
                ("workId", &work_id),
                ("workAnswerId", &answer_id),
            ])
            .query("times", latest)
            .query("cpi", &cpi)
            .queries([
                ("ut", "s"),
                ("isdisplaytable", "0"),
                ("firstHeader", "2"),
                ("isWork", "false"),
                ("workSystem", "0"),
                ("api", "1"),
                ("archive", "false"),
                ("mooc2", "1"),
            ])
            .timeout_all(20.0);
        let detail = match s.send(req) {
            Ok(r) => matching::parse_work_record_detail(&r.text()),
            Err(e) => {
                warn!("获取章节检测作答详情失败: {}", e);
                return None;
            }
        };
        if detail.is_empty() {
            warn!("章节检测作答详情解析为空，跳过成绩检查");
            return None;
        }
        let (all_correct, feedback, unknown) = judge(&detail, true);
        debug!(
            "章节检测成绩: {} 分, 全部正确: {}, 错题数: {}, 未解析题数: {}",
            score,
            all_correct,
            feedback.len(),
            unknown
        );
        Some(WorkResult {
            all_correct,
            feedback,
            score,
            times: latest,
            unknown,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkResult {
    pub all_correct: bool,
    pub feedback: Vec<String>,
    pub score: f64,
    pub times: i64,
    pub unknown: usize,
}

/// Compare my answers with the correct ones (or the right / wrong marks when 学习通 does not
/// publish the correct answers and `marks` is set).
fn judge(detail: &[matching::RecordQuestion], marks: bool) -> (bool, Vec<String>, usize) {
    let mut feedback = Vec::new();
    let mut all = true;
    let mut unknown = 0;
    for q in detail {
        if !q.parse_ok {
            unknown += 1;
            all = false;
            continue;
        }
        let mine = q.my_answer.trim();
        let correct = q.correct_answer.trim();
        let shown = if mine.is_empty() { "(空)" } else { mine };
        if marks && correct.is_empty() {
            if let Some(ok) = q.correct {
                if !ok {
                    all = false;
                    feedback.push(format!(
                        "- 题目：{}\n  题型：{}\n  你的上次答案：{}（判为错误，正确答案未公布，请换一个答案）",
                        q.title, q.type_label, shown
                    ));
                }
                continue;
            }
        }
        if matching::normalize_answer_text(mine) != matching::normalize_answer_text(correct) {
            all = false;
            feedback.push(format!(
                "- 题目：{}\n  题型：{}\n  你的上次答案：{}\n  正确答案：{}",
                q.title,
                q.type_label,
                shown,
                if correct.is_empty() { "(空)" } else { correct }
            ));
        }
    }
    (all, feedback, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enc_and_formats() {
        // md5 of the Python f-string with the same values
        assert_eq!(video_enc("1", "2", "3", "4", 5, 6).len(), 32);
        assert_eq!(fmt_sizeof(5.0), "5.00");
        assert_eq!(fmt_sizeof(42.0), "42.0");
        assert_eq!(fmt_sizeof(300.0), "300");
        assert_eq!(fmt_sizeof(1234.0), "1.23k");
        assert_eq!(format_time(65.0), "01:05");
        assert_eq!(format_time(3725.0), "01:02:05");
    }

    #[test]
    fn rt_and_passed() {
        let mut job = Obj::new();
        job.insert("otherinfo".into(), json!("nodeId_1-rt_d"));
        assert_eq!(job_rt(&job), "0.9");
        job.insert("rt".into(), json!("1"));
        assert_eq!(job_rt(&job), "1");
        assert_eq!(parse_video_passed(&json!("true"), &job), (true, 200));
        assert_eq!(parse_video_passed(&json!(0), &job), (false, 200));
        assert_eq!(parse_video_passed(&json!("yes"), &job), (false, 0));
    }

    fn o(v: Value) -> Obj {
        serde_json::from_value(v).unwrap()
    }

    /// Ported from tests/test_v130_live.py (SameCardTest).
    #[test]
    fn cards_match_by_any_of_their_ids_but_never_by_empty_ones() {
        assert!(same_card(&o(json!({"jobid": "a1"})), &o(json!({"jobid": "a1"}))));
        assert!(!same_card(&o(json!({"jobid": "a2"})), &o(json!({"jobid": "a1"}))));
        let card = o(json!({"id": 77, "property": {"_jobid": "live-9", "liveId": 555}, "isPassed": true}));
        let job = o(json!({"jobid": "77", "property": {"_jobid": "live-9"}}));
        assert!(same_card(&card, &job));
        assert!(same_card(&o(json!({"jobid": "live-9"})), &job));
        assert!(same_card(
            &o(json!({"property": {"liveId": 555}})),
            &o(json!({"jobid": "x", "liveId": "555"}))
        ));
        assert!(!same_card(
            &o(json!({"property": {"liveId": 556}})),
            &o(json!({"jobid": "x", "liveId": "555"}))
        ));
        assert!(!same_card(&o(json!({"jobid": ""})), &o(json!({"jobid": ""}))));
        assert!(!same_card(&Obj::new(), &o(json!({"type": "live"}))));
    }

    /// Ported from tests/test_v130_stability.py (the user name in logs).
    #[test]
    fn name_is_masked() {
        assert_eq!(crate::util::mask_name("张三丰"), "张**");
        assert_eq!(crate::util::mask_name("李"), "李*");
        assert_eq!(crate::util::mask_name(""), "");
    }

    #[test]
    fn live_card_matches_by_property() {
        let card: Obj = serde_json::from_value(json!({"id": "c1", "property": {"_jobid": "j9", "liveId": "L"}})).unwrap();
        let job: Obj = serde_json::from_value(json!({"jobid": "c1"})).unwrap();
        assert!(same_card(&card, &job));
        let job2: Obj = serde_json::from_value(json!({"jobid": "x", "liveId": "L"})).unwrap();
        assert!(same_card(&card, &job2));
    }
}
