//! One run from start to end (main.py `main()`): settings, login, courses, chapters, catch-up
//! pass, 作业 / 课堂活动, completion report, summary push, 章节学习次数. Returns the exit code
//! (0 done or cancelled by the user, 2 stopped / login failed, 1 crashed).

use crate::answer::Tiku;
use crate::chaoxing::{Account, Chaoxing, Options};
use crate::config::Ini;
use crate::decode::Obj;
use crate::error::{Result, TaskError};
use crate::event::{self, Event};
use crate::notification::Notifier;
use crate::scheduler::{self, ChapterTask, JobProcessor, RunSettings};
use crate::util::get_str;
use crate::{homework, log, manual, net, pause, secret, stop, telemetry};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

pub const EXIT_OK: i32 = 0;
pub const EXIT_CRASH: i32 = 1;
pub const EXIT_STOPPED: i32 = 2;

pub const SSL_LOGIN_HINT: &str = "无法建立到学习通的加密连接（SSL 错误）。常见原因是代理、VPN、抓包工具，\
或杀毒软件的“HTTPS 扫描 / 网页防护”拦截了连接，请关闭后再试；也请检查电脑的日期和时间是否正确。";

pub const COURSE_PROMPT: &str = "请输入想要学习的课程列表,以逗号分隔,例: 2151141,189191,198198";
pub const LLM_PROMPT: &str = "大模型连接检查失败，无法准确答题，是否继续运行？(Y/n): ";

enum Outcome {
    Cancelled(String),
}

/// Values of [common] the run uses.
#[derive(Debug, Clone)]
pub struct Common {
    pub username: String,
    pub password: String,
    pub use_cookies: bool,
    pub course_list: Vec<String>,
    pub speed: f64,
    pub settings: RunSettings,
    pub work_max_retries: u32,
    pub work_redo_enabled: bool,
    pub telemetry: bool,
    pub auto_homework: bool,
    pub homework_submit: bool,
    pub watch_activities: bool,
    pub add_learning_count: bool,
    pub target_count: u32,
}

impl Common {
    pub fn from_ini(ini: &Ini) -> Self {
        let g = |k: &str, d: &str| ini.get_or("common", k, d);
        let b = |k: &str, d: bool| ini.get_bool("common", k, d);
        let course_list = g("course_list", "")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let notopen = {
            let v = g("notopen_action", "retry");
            if ["retry", "ask", "continue"].contains(&v.as_str()) {
                v
            } else {
                "retry".into()
            }
        };
        Common {
            username: g("username", "").trim().to_string(),
            password: g("password", "").trim().to_string(),
            use_cookies: b("use_cookies", false),
            course_list,
            speed: g("speed", "1").trim().parse().unwrap_or(1.0),
            settings: RunSettings {
                auto_documents: b("auto_documents", true),
                auto_live: b("auto_live", true),
                parallel_media: b("parallel_media", false),
                jobs: g("jobs", "4").trim().parse::<usize>().unwrap_or(4).max(1),
                notopen_action: notopen,
                retry_interval: g("retry_interval", "5").trim().parse().unwrap_or(5.0),
                use_cookies: b("use_cookies", false),
            },
            work_max_retries: g("work_max_retries", "3").trim().parse().unwrap_or(3),
            work_redo_enabled: b("work_redo_enabled", true),
            telemetry: b("telemetry", true),
            auto_homework: b("auto_homework", true),
            homework_submit: b("homework_submit", true),
            watch_activities: b("watch_activities", true),
            add_learning_count: b("add_learning_count", false),
            target_count: g("target_count", "100").trim().parse().unwrap_or(100),
        }
    }
}

/// Account, keys, tokens and push addresses never appear in logs or push messages.
pub fn register_config_secrets(ini: &Ini) {
    log::register_secret(&ini.get_or("common", "username", ""));
    log::register_secret(&ini.get_or("common", "password", ""));
    for key in ["tokens", "key", "siliconflow_key", "go_authorization"] {
        for part in ini.get_or("tiku", key, "").split(',') {
            log::register_secret(part.trim());
        }
    }
    for p in crate::aiproviders::parse(&ini.get_or("tiku", crate::aiproviders::CONFIG_KEY, "")) {
        log::register_secret(&p.key);
    }
    log::register_secret(&ini.get_or("notification", "url", ""));
}

/// Read config.ini (old plain-text secrets are encrypted on the way).
pub fn load_config(path: &Path) -> Ini {
    secret::migrate(path);
    secret::read_config(path)
}

fn login_at_start(cx: &Chaoxing, use_cookies: bool) -> Result<()> {
    let mut state = None;
    for attempt in 0..3 {
        match cx.login(use_cookies) {
            Ok(s) => {
                state = Some(s);
                break;
            }
            Err(e) if e.is_tls() => {
                if attempt == 2 {
                    return Err(TaskError::Login(SSL_LOGIN_HINT.into()));
                }
                warn!("连接学习通时加密连接出错，稍后重试: {}", e.kind());
                stop::sleep(5.0);
            }
            Err(e) if attempt < 2 && e.is_network() => {
                net::wait_for_network();
            }
            Err(e) => return Err(e),
        }
    }
    match state {
        Some(Ok(_)) => Ok(()),
        Some(Err(msg)) => Err(TaskError::Login(msg)),
        None => Err(TaskError::Login("原因未知".into())),
    }
}

/// The courses to study. No course ids configured: list them and ask the window.
pub fn filter_courses(all: &[Obj], wanted: &[String]) -> Vec<Obj> {
    let mut wanted: Vec<String> = wanted.to_vec();
    if wanted.is_empty() {
        let courses: Vec<Value> = all
            .iter()
            .map(|c| json!({"courseId": get_str(c, "courseId"), "clazzId": get_str(c, "clazzId"), "title": get_str(c, "title")}))
            .collect();
        event::emit(Event::CourseList { courses });
        let answer = event::ask(COURSE_PROMPT, "");
        wanted = answer.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    let mut seen = std::collections::HashSet::new();
    let mut picked = Vec::new();
    for c in all {
        let key = (get_str(c, "courseId"), get_str(c, "clazzId"));
        if wanted.contains(&key.0) && seen.insert(key) {
            picked.push(c.clone());
        }
    }
    if picked.is_empty() {
        picked = all.to_vec();
    }
    picked
}

fn build_chaoxing(common: &Common, ini: &Ini) -> std::result::Result<Chaoxing, Outcome> {
    let tiku = Tiku::from_config(ini);
    let provider = ini.get_or("tiku", "provider", "");
    let uses_llm = provider.split(',').map(str::trim).any(|n| n == "AI" || n == "SiliconFlow");
    if uses_llm && ini.get_or("tiku", "check_llm_connection", "true").to_lowercase() == "true" {
        info!("正在验证大模型配置 (provider={})...", provider);
        if !tiku.check_llm_connection() {
            error!("大模型连接检查失败");
            let choice = event::ask(LLM_PROMPT, "y").trim().to_lowercase();
            if !["", "y", "yes"].contains(&choice.as_str()) {
                return Err(Outcome::Cancelled(
                    "大模型连接检查未通过，已按你的选择停止运行。请在 设置 → 高级选项 → 答题来源 中检查接口地址、API Key 和模型名称".into(),
                ));
            }
            info!("用户选择继续运行...");
        }
    }
    let opts = Options {
        work_redo_enabled: common.work_redo_enabled,
        work_max_retries: common.work_max_retries,
        query_delay: ini.get_f64("tiku", "delay", 0.0),
    };
    Ok(Chaoxing::new(
        Account {
            username: common.username.clone(),
            password: common.password.clone(),
        },
        tiku,
        opts,
    ))
}

fn chapter_tasks(cx: &Chaoxing, courses: &[Obj]) -> Result<Vec<ChapterTask>> {
    let mut tasks = Vec::new();
    for c in courses {
        let title = get_str(c, "title");
        info!("正在读取课程章节: {}", title);
        let points = net::retry(&format!("读取课程章节 {title}"), 5, || {
            cx.get_course_point(&get_str(c, "courseId"), &get_str(c, "clazzId"), &get_str(c, "cpi"))
        })?;
        for (i, p) in points.points.into_iter().enumerate() {
            tasks.push(ChapterTask::new(i, p, c.clone()));
        }
    }
    Ok(tasks)
}

/// The run itself; errors are turned into exit codes by [`run`].
fn run_inner(ini: &Ini, notifier: &mut Option<Notifier>) -> std::result::Result<(), RunEnd> {
    let mut common = Common::from_ini(ini);
    if (common.speed - 1.0).abs() > f64::EPSILON {
        warn!("视频倍速设置已失效，统一按 1 倍速观看");
    }
    common.speed = 1.0;
    telemetry::gauge("cfg.jobs", common.settings.jobs as f64);
    if let Some(line) = crate::rules::describe() {
        info!("{}", line);
    }
    telemetry::gauge("cfg.parallel_media", if common.settings.parallel_media { 1.0 } else { 0.0 });
    if !common.settings.parallel_media && common.settings.jobs > 1 {
        info!("视频一次只看一个（避免学习通判定异常、清掉已看的进度），章节检测等其他任务照常并行");
    }

    if !common.use_cookies && (common.username.is_empty() || common.password.is_empty()) {
        return Err(RunEnd::Login("还没有填写账号和密码".into()));
    }
    let cx = match build_chaoxing(&common, ini) {
        Ok(c) => Arc::new(c),
        Err(Outcome::Cancelled(m)) => return Err(RunEnd::Cancelled(m)),
    };
    let n = Notifier::from_config(ini);
    manual::reset();
    manual::set_notifier(Some(n.clone()));
    *notifier = Some(n.clone());

    login_at_start(&cx, common.use_cookies).map_err(RunEnd::from)?;
    let all = net::retry("读取课程列表", 5, || cx.get_course_list()).map_err(RunEnd::from)?;
    crate::rules::mark_healthy();
    let courses = filter_courses(&all, &common.course_list);
    info!("课程列表过滤完毕, 当前课程任务数量: {}", courses.len());

    let tasks = chapter_tasks(&cx, &courses).map_err(RunEnd::from)?;
    JobProcessor::new(cx.clone(), tasks, common.settings.clone())
        .run()
        .map_err(RunEnd::from)?;

    let (leftover, _) = scheduler::unfinished_chapters(&cx, &courses);
    if !leftover.is_empty() {
        info!("补漏：还有 {} 个章节没有显示完成，再处理一遍", leftover.len());
        let mut s = common.settings.clone();
        s.notopen_action = "continue".into();
        JobProcessor::new(cx.clone(), leftover, s).run().map_err(RunEnd::from)?;
    }

    if common.auto_homework || common.watch_activities {
        let mut totals = homework::Counts::default();
        for c in &courses {
            pause::wait_if_paused();
            if stop::requested() {
                return Err(RunEnd::Stopped("运行已停止".into()));
            }
            if common.auto_homework {
                let r = homework::run_homework(&cx, c, common.homework_submit);
                for (k, v) in [
                    ("submitted", r.submitted),
                    ("saved", r.saved),
                    ("skipped", r.skipped),
                    ("failed", r.failed),
                ] {
                    telemetry::count_n(&format!("homework.{k}"), v as i64);
                }
                totals.submitted += r.submitted;
                totals.saved += r.saved;
                totals.skipped += r.skipped;
                totals.failed += r.failed;
            }
            if common.watch_activities {
                homework::watch_activities(c);
            }
        }
        if common.auto_homework && totals.submitted + totals.saved + totals.skipped + totals.failed > 0 {
            info!(
                "作业：提交 {} 份，只保存 {} 份，已交过 {} 份，未能完成 {} 份",
                totals.submitted, totals.saved, totals.skipped, totals.failed
            );
        }
    }

    let (_, stats) = scheduler::unfinished_chapters(&cx, &courses);
    telemetry::count_n("chapters.done", stats.iter().map(|(_, (d, _))| *d as i64).sum());
    telemetry::count_n("chapters.total", stats.iter().map(|(_, (_, t))| *t as i64).sum());
    let report = scheduler::completion_report(&stats);
    if !report.is_empty() {
        info!("{}", report);
    }
    manual::confirm_all();
    let pending = manual::summary();
    let tail = if report.is_empty() { String::new() } else { format!("\n{report}") };
    if !pending.is_empty() {
        warn!("自动任务已处理完；{}", pending);
        n.send(&format!("chaoxing : 自动任务已处理完；{pending}{tail}"));
    } else {
        info!("所有课程学习任务已完成");
        n.send(&format!("chaoxing : 所有课程学习任务已完成{tail}"));
    }

    if common.add_learning_count {
        info!("刷课完成，开始增加章节学习次数...");
        for c in &courses {
            let title = get_str(c, "title");
            info!("开始为课程 [{}] 增加章节学习次数, 目标总次数: {}", title, common.target_count);
            let result = cx
                .get_course_point(&get_str(c, "courseId"), &get_str(c, "clazzId"), &get_str(c, "cpi"))
                .and_then(|p| {
                    if p.points.is_empty() {
                        warn!("课程 [{}] 没有章节, 跳过", title);
                        return Ok(None);
                    }
                    info!("课程 [{}] 共有 {} 个章节", title, p.points.len());
                    cx.increase_chapter_learning_count(c, &p.points, common.target_count).map(Some)
                });
            match result {
                Ok(Some(r)) if !r.is_failure() => info!("课程 [{}] 章节学习次数增加完成", title),
                Ok(Some(_)) => error!("课程 [{}] 章节学习次数增加失败", title),
                Ok(None) => {}
                Err(e) if e.is_network() => warn!("课程 [{}] 增加章节学习次数时网络出错，已跳过: {}", title, e.kind()),
                Err(e) => return Err(RunEnd::from(e)),
            }
        }
        info!("所有课程章节学习次数增加完成");
        n.send("chaoxing : 所有课程章节学习次数增加完成");
    }
    Ok(())
}

enum RunEnd {
    Cancelled(String),
    Stopped(String),
    Login(String),
    Crash(TaskError),
}

impl From<TaskError> for RunEnd {
    fn from(e: TaskError) -> Self {
        match e {
            TaskError::RunStopped(m) => RunEnd::Stopped(m),
            TaskError::Login(m) => RunEnd::Login(m),
            other => RunEnd::Crash(other),
        }
    }
}

/// A whole run with the settings in `config` (config.ini). Telemetry is configured by the caller
/// (the worker knows the data folder); the queue is saved and sent here at the end.
pub fn run(config: &Path) -> i32 {
    #[cfg(feature = "promo")]
    if crate::promo::active() {
        return crate::promo::run();
    }
    let ini = load_config(config);
    register_config_secrets(&ini);
    let common = Common::from_ini(&ini);
    telemetry::configure(common.telemetry, Some(&crate::paths::data_dir()), "worker");
    telemetry::flush(0.0);
    let mut notifier = None;
    let code = match run_inner(&ini, &mut notifier) {
        Ok(()) => EXIT_OK,
        Err(RunEnd::Cancelled(m)) => {
            warn!("{}", m);
            EXIT_OK
        }
        Err(RunEnd::Stopped(m)) => {
            if stop::requested() {
                info!("运行已停止");
            } else {
                error!("{}", m);
                if let Some(n) = &notifier {
                    n.send(&format!("chaoxing : {m}"));
                }
            }
            EXIT_STOPPED
        }
        Err(RunEnd::Login(m)) => {
            if m == SSL_LOGIN_HINT {
                telemetry::count("run.login_ssl");
                error!("登录失败：{}", m);
            } else {
                error!("登录失败：{}。请检查账号密码，或重新导入 cookies 后再试", m);
            }
            if let Some(n) = &notifier {
                n.send(&format!("chaoxing : 登录失败：{m}"));
            }
            EXIT_STOPPED
        }
        Err(RunEnd::Crash(e)) => {
            error!("错误: {}: {}", e.kind(), e);
            telemetry::record_crash(e.kind(), &e.to_string(), &[], "worker.crash");
            if let Some(n) = &notifier {
                n.send(&format!("chaoxing : 出现错误 {}: {}", e.kind(), e));
            }
            EXIT_CRASH
        }
    };
    telemetry::save("worker");
    telemetry::flush(6.0);
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn course(id: &str, clazz: &str) -> Obj {
        manual::obj(json!({"courseId": id, "clazzId": clazz, "title": format!("课程{id}")}))
    }

    #[test]
    fn filter_keeps_classes_and_falls_back_to_all() {
        let all = vec![course("1", "a"), course("1", "b"), course("2", "c"), course("1", "a")];
        let picked = filter_courses(&all, &["1".into()]);
        assert_eq!(picked.len(), 2);
        let none = filter_courses(&all, &["9".into()]);
        assert_eq!(none.len(), 4);
    }

    #[test]
    fn common_defaults() {
        let ini = Ini::parse("[common]\nuse_cookies = true\njobs = 0\nnotopen_action = bogus\ncourse_list = 1, 2,,\n");
        let c = Common::from_ini(&ini);
        assert!(c.use_cookies && c.settings.use_cookies);
        assert_eq!(c.settings.jobs, 1);
        assert_eq!(c.settings.notopen_action, "retry");
        assert_eq!(c.course_list, vec!["1", "2"]);
        assert!(c.auto_homework && c.settings.auto_documents && !c.settings.parallel_media);
        assert_eq!(c.settings.retry_interval, 5.0);
    }
}
