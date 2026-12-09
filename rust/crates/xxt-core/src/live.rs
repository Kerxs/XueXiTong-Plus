//! Live-stream task points (api/live.py + api/live_process.py): the watch time is reported once a
//! minute, in real time, until the stream's length is reached.

use crate::decode::Obj;
use crate::event;
use crate::http::{self, Request};
use crate::util::{get_str, py_str};
use crate::{pause, stop};
use serde_json::Value;

pub const REPORT_EVERY: u32 = 59;
pub const DEFAULT_MINUTES: i64 = 30;
pub const MAX_FAILURES: u32 = 3;
const REFERER: &str = "https://mooc1.chaoxing.com/ananas/modules/live/index.html?v=2022-1214-1139";

/// Whether 学习通 accepted a saveTimePc report: the old plain "@success" or the JSON form
/// {"result":1,"legacy":"@success","data":{"accepted":true}}.
pub fn accepted(text: &str) -> bool {
    let body = text.trim();
    let markers = crate::rules::list_str("live.success_markers");
    if body == "@success" || markers.iter().any(|m| m == body) {
        return true;
    }
    let Ok(data) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let Some(o) = data.as_object() else { return false };
    if o.get("data").and_then(Value::as_object).and_then(|d| d.get("accepted")) == Some(&Value::Bool(false)) {
        return false;
    }
    if o.get("legacy")
        .and_then(Value::as_str)
        .is_some_and(|l| l == "@success" || markers.iter().any(|m| m == l))
    {
        return true;
    }
    matches!(o.get("result"), Some(Value::Bool(true))) || o.get("result").map(py_str).is_some_and(|s| s == "1")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveResult {
    Done,
    Unavailable,
    Stopped,
}

pub struct Live {
    pub attachment: Obj,
    pub user_id: String,
    pub clazz_id: String,
    pub knowledge_id: String,
    pub course_id: String,
    pub name: String,
    pub all_accepted: bool,
}

fn prop(o: &Obj, k: &str) -> String {
    o.get("property")
        .and_then(Value::as_object)
        .map(|p| get_str(p, k))
        .unwrap_or_default()
}

impl Live {
    pub fn new(attachment: Obj, user_id: String, clazz_id: String, knowledge_id: String, course_id: String) -> Self {
        let name = {
            let t = prop(&attachment, "title");
            if t.is_empty() {
                "未知直播".to_string()
            } else {
                t
            }
        };
        Live {
            attachment,
            user_id,
            clazz_id,
            knowledge_id,
            course_id,
            name,
            all_accepted: false,
        }
    }

    fn request(url: String) -> Request {
        Request::get(url)
            .headers(&http::browser_headers())
            .header("Referer", REFERER)
            .timeout_all(10.0)
    }

    /// Report the watch time once.
    pub fn do_finish(&self) -> bool {
        let stream = prop(&self.attachment, "streamName");
        let vdoid = prop(&self.attachment, "vdoid");
        if stream.is_empty() || vdoid.is_empty() || self.user_id.is_empty() {
            error!("缺少直播必要参数，无法提交时长");
            return false;
        }
        let url = format!(
            "https://zhibo.chaoxing.com/saveTimePc?streamName={stream}&vdoid={vdoid}&userId={}&isStart=0&t={}&courseId={}",
            self.user_id,
            http::timestamp_ms(),
            self.course_id
        );
        match http::session().send(Self::request(url)) {
            Ok(r) if (200..300).contains(&r.status) => {
                let text = r.text();
                debug!("直播时长提交响应: {}", text);
                if accepted(&text) {
                    return true;
                }
                warn!("直播时长提交未被接受，返回: {}", text.trim().chars().take(200).collect::<String>());
                false
            }
            Ok(r) => {
                error!("提交直播时长失败: HTTP {}", r.status);
                false
            }
            Err(e) => {
                error!("提交直播时长失败: {}", e);
                false
            }
        }
    }

    pub fn get_status(&self) -> Option<Value> {
        let live_id = prop(&self.attachment, "liveId");
        if live_id.is_empty() || self.user_id.is_empty() || self.clazz_id.is_empty() || self.knowledge_id.is_empty() {
            error!("缺少直播状态查询必要参数");
            return None;
        }
        let url = format!(
            "https://mooc1.chaoxing.com/ananas/live/liveinfo?liveid={live_id}&userid={}&clazzid={}&knowledgeid={}&courseid={}&jobid={}&ut=s",
            self.user_id,
            self.clazz_id,
            self.knowledge_id,
            self.course_id,
            prop(&self.attachment, "_jobid")
        );
        match http::session().send(Self::request(url)) {
            Ok(r) if (200..300).contains(&r.status) => match serde_json::from_slice(&r.body) {
                Ok(v) => Some(v),
                Err(e) => {
                    error!("获取直播状态失败: {}", e);
                    None
                }
            },
            Ok(r) => {
                error!("获取直播状态失败: HTTP {}", r.status);
                None
            }
            Err(e) => {
                error!("获取直播状态失败: {}", e);
                None
            }
        }
    }
}

/// The stream's length in minutes, rounded up (DEFAULT_MINUTES when not stated).
pub fn live_minutes(status: &Value) -> i64 {
    let d = &status["temp"]["data"]["duration"];
    let seconds = d.as_f64().or_else(|| d.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0);
    if seconds <= 0.0 {
        warn!("无法获取直播总时长，按 {} 分钟处理", DEFAULT_MINUTES);
        return DEFAULT_MINUTES;
    }
    ((seconds as i64 + 59) / 60).max(1)
}

/// mp4 addresses on 学习通's hosts in the status (a replay the preview can play), https first.
pub fn preview_sources(status: &Value) -> Vec<String> {
    fn walk(v: &Value, depth: usize, found: &mut Vec<String>) {
        if depth > 6 {
            return;
        }
        match v {
            Value::Object(o) => o.values().for_each(|x| walk(x, depth + 1, found)),
            Value::Array(a) => a.iter().take(50).for_each(|x| walk(x, depth + 1, found)),
            Value::String(s) if (s.starts_with("http://") || s.starts_with("https://")) && !found.contains(s) => {
                if let Ok(u) = url::Url::parse(s) {
                    let host = u.host_str().unwrap_or("").to_lowercase();
                    if u.path().to_lowercase().ends_with(".mp4") && (host.ends_with(".chaoxing.com") || host.ends_with(".cldisk.com")) {
                        found.push(s.clone());
                    }
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(status, 0, &mut found);
    found.sort_by_key(|u| !u.starts_with("https://"));
    found
}

fn emit_preview(live: &Live, status: &Value) {
    let sources = preview_sources(status);
    let first = sources.first().cloned().unwrap_or_default();
    let msg = if sources.is_empty() {
        "直播观看中（这场直播没有可预览的画面）"
    } else {
        ""
    };
    event::video_preview(&first, sources, &live.name, msg);
}

/// Report the watch time minute by minute. `passed`: whether 学习通 already shows the task point
/// finished (checked every 5 minutes).
pub fn run_live(live: &mut Live, passed: Option<&dyn Fn() -> bool>, sleep: &dyn Fn(f64) -> bool) -> LiveResult {
    let Some(status) = live.get_status() else {
        warn!("读不到直播「{}」的状态（可能还没开始、已结束或没有回放）", live.name);
        return LiveResult::Unavailable;
    };
    let minutes = live_minutes(&status);
    let total = minutes * 60;
    live.all_accepted = false;
    info!("开始任务: {}, 总时长: {}s, 已进行: 0s", live.name, total);
    emit_preview(live, &status);
    let mut failures = 0;
    let mut refused = 0;
    let name = live.name.clone();
    let bar = |n: i64| crate::chaoxing::progress(&name, n as f64, total as f64);
    bar(0);
    for minute in 0..minutes {
        pause::wait_if_paused();
        if stop::requested() {
            return LiveResult::Stopped;
        }
        if live.do_finish() {
            failures = 0;
        } else {
            failures += 1;
            refused += 1;
            if failures >= MAX_FAILURES {
                warn!("直播「{}」的观看时长连续 {} 次没有提交成功，停止观看", live.name, failures);
                return LiveResult::Unavailable;
            }
            warn!("直播观看时长提交失败，下一分钟再试（第 {} 次）", failures);
        }
        if let Some(p) = passed {
            if minute % 5 == 4 && p() {
                info!("学习通已显示直播「{}」完成", live.name);
                return LiveResult::Done;
            }
        }
        for second in 0..REPORT_EVERY as i64 {
            // `sleep` returns false when a stop was requested (stop::sleep).
            if !sleep(1.0) {
                return LiveResult::Stopped;
            }
            pause::wait_if_paused();
            bar((minute * 60 + second + 1).min(total));
        }
    }
    bar(total);
    live.all_accepted = refused == 0;
    LiveResult::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepted_both_formats() {
        assert!(accepted("@success"));
        assert!(accepted(r#"{"result":1,"msg":"","legacy":"@success","data":{"accepted":true}}"#));
        assert!(!accepted(r#"{"result":1,"data":{"accepted":false}}"#));
        assert!(accepted(r#"{"result":"1"}"#));
        assert!(!accepted("error"));
    }

    /// Ported from tests/test_v130_live.py (only mp4 replays on 学习通 hosts are previewed).
    #[test]
    fn only_mp4_on_chaoxing_hosts() {
        let status = json!({"temp": {"data": {"duration": 60, "a": "http://s1.cldisk.com/x/replay.mp4?k=1",
            "b": "https://zhibo.chaoxing.com/live/a.m3u8",
            "c": ["https://s2.cldisk.com/y/replay.mp4", "https://evil.example/x.mp4"]}}});
        assert_eq!(
            preview_sources(&status),
            ["https://s2.cldisk.com/y/replay.mp4", "http://s1.cldisk.com/x/replay.mp4?k=1"]
        );
        assert!(preview_sources(&json!({"temp": null})).is_empty());
    }

    fn live_job() -> Obj {
        crate::manual::obj(json!({"property": {"liveId": "L1", "streamName": "S1", "vdoid": "V1",
            "_jobid": "J1", "title": "第一讲直播"}}))
    }

    fn live_server(duration: i64, save: &'static str) -> crate::testsrv::Server {
        use crate::testsrv::{Reply, Server};
        Server::start(move |h| {
            if h.path.contains("/ananas/live/liveinfo") {
                Reply::json(&json!({"temp": {"data": {"duration": duration}}}))
            } else if h.path.contains("/saveTimePc") {
                Reply::ok(save)
            } else {
                Reply::new(404, "")
            }
        })
    }

    /// Ported from tests/test_v130_telemetry.py LiveTest.test_watched_minute_by_minute. Regression:
    /// run_live treated stop::sleep's "slept the whole time" (true) as "stopped", so every live
    /// stream ended after one second and its chapter failed.
    #[test]
    fn watched_minute_by_minute() {
        let _g = crate::testsrv::lock();
        crate::stop::reset();
        let srv = live_server(125, "@success");
        let _o = crate::testsrv::Origin::set(&srv);
        let mut lv = Live::new(live_job(), "U".into(), "C".into(), "K".into(), "CO".into());
        let slept = std::sync::atomic::AtomicUsize::new(0);
        let r = run_live(&mut lv, None, &|_| {
            slept.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            true
        });
        assert_eq!(r, LiveResult::Done);
        assert!(lv.all_accepted);
        let saves = srv.hits_to("/saveTimePc");
        assert_eq!(saves.len(), 3, "125 s = 3 minutes, one report each");
        assert_eq!(crate::testsrv::query(&saves[0].path, "streamName").as_deref(), Some("S1"));
        assert_eq!(crate::testsrv::query(&saves[0].path, "userId").as_deref(), Some("U"));
        assert_eq!(slept.load(std::sync::atomic::Ordering::SeqCst), 3 * REPORT_EVERY as usize);
    }

    /// A stop while waiting between reports ends the stream at once.
    #[test]
    fn a_stop_while_waiting_stops() {
        let _g = crate::testsrv::lock();
        crate::stop::reset();
        let srv = live_server(600, "@success");
        let _o = crate::testsrv::Origin::set(&srv);
        let mut lv = Live::new(live_job(), "U".into(), "C".into(), "K".into(), "CO".into());
        assert_eq!(run_live(&mut lv, None, &|_| false), LiveResult::Stopped);
        assert_eq!(srv.hits_to("/saveTimePc").len(), 1);
    }

    /// test_no_status_is_left_to_the_user / test_refused_reports_stop_instead_of_pretending /
    /// test_stops_early_when_the_platform_shows_it_finished.
    #[test]
    fn no_status_refused_reports_and_early_finish() {
        let _g = crate::testsrv::lock();
        crate::stop::reset();
        let none = crate::testsrv::Server::start(|_| crate::testsrv::Reply::new(500, ""));
        {
            let _o = crate::testsrv::Origin::set(&none);
            let mut lv = Live::new(live_job(), "U".into(), "C".into(), "K".into(), "CO".into());
            assert_eq!(run_live(&mut lv, None, &|_| true), LiveResult::Unavailable);
            assert!(none.hits_to("/saveTimePc").is_empty());
        }
        let refused = live_server(600, "error");
        {
            let _o = crate::testsrv::Origin::set(&refused);
            let mut lv = Live::new(live_job(), "U".into(), "C".into(), "K".into(), "CO".into());
            assert_eq!(run_live(&mut lv, None, &|_| true), LiveResult::Unavailable);
            assert_eq!(refused.hits_to("/saveTimePc").len(), MAX_FAILURES as usize);
            assert!(!lv.all_accepted);
        }
        let ok = live_server(3600, "@success");
        {
            let _o = crate::testsrv::Origin::set(&ok);
            let mut lv = Live::new(live_job(), "U".into(), "C".into(), "K".into(), "CO".into());
            let checks = std::sync::atomic::AtomicUsize::new(0);
            let passed = || checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1;
            assert_eq!(run_live(&mut lv, Some(&passed), &|_| true), LiveResult::Done);
            // checked after minutes 5 and 10; the second check says finished
            assert_eq!(ok.hits_to("/saveTimePc").len(), 10);
        }
    }

    /// test_length: 125 s → 3 minutes; no length → 30.
    #[test]
    fn length_rounding_and_default() {
        assert_eq!(live_minutes(&json!({"temp": {"data": {"duration": 125}}})), 3);
        assert_eq!(live_minutes(&json!({"temp": {"data": {"duration": "60"}}})), 1);
        assert_eq!(live_minutes(&json!({})), DEFAULT_MINUTES);
        assert_eq!(live_minutes(&json!({"temp": null})), DEFAULT_MINUTES);
    }

    #[test]
    fn minutes_and_sources() {
        assert_eq!(live_minutes(&json!({"temp": {"data": {"duration": 61}}})), 2);
        let s = json!({"a": ["http://x.chaoxing.com/a.mp4", "https://s1.cldisk.com/b.mp4", "https://evil.com/c.mp4", "https://x.chaoxing.com/l.m3u8"]});
        assert_eq!(
            preview_sources(&s),
            vec!["https://s1.cldisk.com/b.mp4", "http://x.chaoxing.com/a.mp4"]
        );
    }
}
