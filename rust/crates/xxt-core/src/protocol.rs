//! The worker's stdout protocol, both directions (worker.py + ui/output_parser.py).
//!
//! The task process writes loguru-style log lines, tqdm-style progress bars, the course list
//! as printed by main.py, input prompts, and `__CX_…__{json}` lines; the window turns them back
//! into [`Event`]s. Lines are the same as the Python worker's, so either side can be swapped.

use crate::event::Event;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

pub const VIDEO_PREVIEW_PREFIX: &str = "__CX_VIDEO_PREVIEW__";
pub const WORK_PREVIEW_PREFIX: &str = "__CX_WORK_PREVIEW__";
pub const MANUAL_TASK_PREFIX: &str = "__CX_MANUAL_TASK__";
pub const COURSES_PREFIX: &str = "__CX_COURSES__";
pub const SELFTEST_PREFIX: &str = "__CX_SELFTEST__";
pub const COURSE_PROMPT: &str = "请输入想要学习的课程列表";

const BAR: usize = 10;

/// One event as the text the worker writes (with line end), or None for events derived by the
/// reader itself (activity) or not sent through stdout.
pub fn to_line(e: &Event) -> Option<String> {
    Some(match e {
        Event::Log { level, message, time } => {
            if time.is_empty() {
                format!("{message}\n")
            } else {
                let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
                format!("{now} | {level:<8} | xxt - {message}\n")
            }
        }
        Event::Progress {
            name,
            percent,
            done,
            total,
        } => {
            let filled = (*percent as usize * BAR / 100).min(BAR);
            let bar = format!("{}{}", "█".repeat(filled), " ".repeat(BAR - filled));
            format!("{name}: {percent:>3}%|{bar}| {done}/{total}\n")
        }
        Event::VideoPreview {
            source,
            title,
            sources,
            message,
        } => {
            format!(
                "{VIDEO_PREVIEW_PREFIX}{}\n",
                json!({"source": source, "title": title, "sources": sources, "message": message})
            )
        }
        Event::WorkPreview { data, .. } => format!("{WORK_PREVIEW_PREFIX}{data}\n"),
        Event::ManualTask {
            course,
            chapter,
            kind,
            name,
            resolved,
            checking,
        } => format!(
            "{MANUAL_TASK_PREFIX}{}\n",
            json!({"course": course, "chapter": chapter, "kind": kind, "name": name, "resolved": resolved, "checking": checking})
        ),
        Event::CourseList { courses } => {
            let mut s = format!("{}课程列表{}\n", "*".repeat(10), "*".repeat(10));
            for c in courses {
                let g = |k: &str| c.get(k).map(crate::util::py_str).unwrap_or_default();
                s.push_str(&format!("ID: {} 班级ID: {} 课程名: {}\n", g("courseId"), g("clazzId"), g("title")));
            }
            s.push_str(&format!("{}\n提示: 同一 courseId 下若存在多个班级, 将分别完成。\n", "*".repeat(28)));
            s
        }
        Event::Activity { .. } | Event::Prompt { .. } | Event::Notify { .. } => return None,
    })
}

static ANSI: Lazy<Regex> = Lazy::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());
static LOGURU: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(\d{4}-\d{2}-\d{2} (\d{2}:\d{2}:\d{2})\.\d{3})\s*\|\s*([A-Z]+)\s*\|\s*(\S+)\s+-\s(.*)$").unwrap());
static TQDM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(.+?):\s*(\d{1,3})%\|.*\|\s*([^\s/]+)/(\S+)\s*$").unwrap());
static COURSE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^ID:\s*(\S+)\s+班级ID:\s*(\S+)\s+课程名:\s*(.*)$").unwrap());
static YES_NO: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\(Y/n\)\s*:?\s*$").unwrap());
const LEVELS: [&str; 7] = ["TRACE", "DEBUG", "INFO", "SUCCESS", "WARNING", "ERROR", "CRITICAL"];

/// "MM:SS" / "HH:MM:SS" (the worker's video bars) or a number, in seconds.
pub fn clock_seconds(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.contains(':') {
        let mut s = 0.0;
        for part in t.split(':') {
            s = s * 60.0 + part.parse::<f64>().ok()?;
        }
        return Some(s);
    }
    t.parse().ok()
}

fn obj(payload: &str) -> Option<serde_json::Map<String, Value>> {
    serde_json::from_str::<Value>(payload).ok()?.as_object().cloned()
}

/// Stateful splitter / classifier for the worker's output (ui/output_parser.OutputParser).
#[derive(Default)]
pub struct Parser {
    buffer: String,
    last_level: String,
    courses: Vec<Value>,
    prompt_reported: String,
}

impl Parser {
    pub fn new() -> Self {
        Parser {
            last_level: "INFO".into(),
            ..Default::default()
        }
    }

    pub fn feed(&mut self, chunk: &str, final_: bool) -> Vec<Event> {
        let pending = format!("{}{}", self.buffer, chunk);
        let mut parts: Vec<&str> = pending.split(['\n', '\r']).collect();
        self.buffer = if final_ {
            String::new()
        } else {
            parts.pop().unwrap_or("").to_string()
        };
        let mut events = Vec::new();
        for p in parts {
            events.extend(self.parse_line(p));
        }
        // input() prompts without a line end stay in the buffer
        let tail = ANSI.replace_all(&self.buffer, "").trim().to_string();
        if !tail.is_empty() && YES_NO.is_match(&tail) && tail != self.prompt_reported {
            self.prompt_reported = tail.clone();
            events.push(Event::Prompt { text: tail });
        }
        events
    }

    pub fn parse_line(&mut self, raw: &str) -> Vec<Event> {
        let line = ANSI.replace_all(raw, "").trim().to_string();
        if line.is_empty() {
            return vec![];
        }
        if !self.prompt_reported.is_empty() && line.starts_with(&self.prompt_reported) {
            let prompt = std::mem::take(&mut self.prompt_reported);
            let rest = line[prompt.len()..].trim().to_string();
            let mut out = vec![Event::Log {
                level: "WARNING".into(),
                message: prompt,
                time: String::new(),
            }];
            if !rest.is_empty() {
                out.extend(self.parse_line(&rest));
            }
            return out;
        }
        for prefix in [VIDEO_PREVIEW_PREFIX, WORK_PREVIEW_PREFIX, MANUAL_TASK_PREFIX] {
            if let Some(at) = line.find(prefix) {
                if at > 0 {
                    let (a, b) = line.split_at(at);
                    let mut out = self.parse_line(a);
                    out.extend(self.parse_line(b));
                    return out;
                }
            }
        }
        if let Some(p) = line.strip_prefix(MANUAL_TASK_PREFIX) {
            let Some(d) = obj(p) else { return vec![] };
            let s = |k: &str, def: &str| d.get(k).map(crate::util::py_str).unwrap_or_else(|| def.to_string());
            let b = |k: &str| d.get(k).is_some_and(crate::util::truthy);
            return vec![Event::ManualTask {
                course: s("course", ""),
                chapter: s("chapter", ""),
                kind: s("kind", "其他内容"),
                name: s("name", ""),
                resolved: b("resolved"),
                checking: b("checking"),
            }];
        }
        if let Some(p) = line.strip_prefix(VIDEO_PREVIEW_PREFIX) {
            let Some(d) = obj(p) else { return vec![] };
            let source = d.get("source").and_then(Value::as_str).unwrap_or("").to_string();
            let mut sources: Vec<String> = d
                .get("sources")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().filter(|s| !s.is_empty()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if !source.is_empty() && !sources.contains(&source) {
                sources.insert(0, source.clone());
            }
            let title = d
                .get("title")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .unwrap_or("学习通视频")
                .to_string();
            let message: String = d.get("message").and_then(Value::as_str).unwrap_or("").chars().take(80).collect();
            let source = if source.is_empty() {
                sources.first().cloned().unwrap_or_default()
            } else {
                source
            };
            return vec![Event::VideoPreview {
                source,
                title,
                sources,
                message,
            }];
        }
        if let Some(p) = line.strip_prefix(WORK_PREVIEW_PREFIX) {
            let Some(d) = obj(p) else { return vec![] };
            let phase = d.get("phase").map(crate::util::py_str).unwrap_or_default();
            return vec![Event::WorkPreview {
                phase,
                data: Value::Object(d),
            }];
        }
        if let Some(c) = TQDM.captures(&line) {
            return vec![Event::Progress {
                name: c[1].trim().to_string(),
                percent: c[2].parse::<u32>().unwrap_or(0).min(100),
                done: c[3].to_string(),
                total: c[4].to_string(),
            }];
        }
        if let Some(c) = COURSE.captures(&line) {
            self.courses
                .push(json!({"courseId": &c[1], "clazzId": &c[2], "title": c[3].trim()}));
            return vec![];
        }
        if line.contains(COURSE_PROMPT) {
            return vec![Event::CourseList {
                courses: std::mem::take(&mut self.courses),
            }];
        }
        if line.chars().all(|c| c == '*') || line.starts_with("**********课程列表") || line.starts_with("提示: 同一 courseId") {
            return vec![];
        }
        let (level, message, time) = match LOGURU.captures(&line) {
            Some(c) => {
                let level = if LEVELS.contains(&&c[3]) { c[3].to_string() } else { "INFO".into() };
                self.last_level = level.clone();
                (level, c[5].to_string(), c[2].to_string())
            }
            None => (self.last_level.clone(), line.clone(), String::new()),
        };
        let mut out = vec![Event::Log {
            level,
            message: message.clone(),
            time,
        }];
        if let Some((kind, value)) = crate::log::activity_from_message(&message) {
            out.push(Event::Activity { kind, value });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(e: Event) -> Vec<Event> {
        let mut p = Parser::new();
        p.feed(&to_line(&e).unwrap(), false)
    }

    #[test]
    fn lines_round_trip() {
        let got = roundtrip(Event::Log {
            level: "INFO".into(),
            message: "当前章节: 1.1 绪论".into(),
            time: "10:00:00".into(),
        });
        assert!(matches!(&got[0], Event::Log { level, message, .. } if level == "INFO" && message == "当前章节: 1.1 绪论"));
        assert_eq!(
            got[1],
            Event::Activity {
                kind: "chapter".into(),
                value: "1.1 绪论".into()
            }
        );
        let p = Event::Progress {
            name: "第一课.mp4".into(),
            percent: 42,
            done: "01:15".into(),
            total: "03:00".into(),
        };
        assert_eq!(roundtrip(p.clone()), vec![p]);
        let v = Event::VideoPreview {
            source: "https://s1.cldisk.com/a.mp4".into(),
            title: "t".into(),
            sources: vec!["https://s1.cldisk.com/a.mp4".into()],
            message: String::new(),
        };
        assert_eq!(roundtrip(v.clone()), vec![v]);
        let m = Event::ManualTask {
            course: "c".into(),
            chapter: "1".into(),
            kind: "问卷".into(),
            name: "n".into(),
            resolved: false,
            checking: true,
        };
        assert_eq!(roundtrip(m.clone()), vec![m]);
    }

    #[test]
    fn course_list_and_prompts() {
        let mut p = Parser::new();
        let list = Event::CourseList {
            courses: vec![json!({"courseId": "1", "clazzId": "2", "title": "高等 数学"})],
        };
        let mut evs = p.feed(&to_line(&list).unwrap(), false);
        evs.extend(p.feed("请输入想要学习的课程列表,以逗号分隔,例: 2151141,189191,198198\n", false));
        assert_eq!(
            evs,
            vec![Event::CourseList {
                courses: vec![json!({"courseId": "1", "clazzId": "2", "title": "高等 数学"})]
            }]
        );
        let evs = p.feed("大模型连接检查失败，无法准确答题，是否继续运行？(Y/n): ", false);
        assert!(matches!(&evs[..], [Event::Prompt { .. }]));
        // glued progress bar + preview line
        let glued = "视频: 10%|█         | 00:10/01:40__CX_VIDEO_PREVIEW__{\"source\":\"https://s1.cldisk.com/a.mp4\",\"title\":\"x\"}\n";
        let evs = p.feed(glued, false);
        assert!(
            matches!(
                &evs[..],
                [Event::Prompt { .. }]
                    | [Event::Log { .. }, Event::Progress { .. }, Event::VideoPreview { .. }]
                    | [Event::Progress { .. }, Event::VideoPreview { .. }]
            ),
            "{evs:?}"
        );
        assert_eq!(clock_seconds("01:02:03"), Some(3723.0));
    }
}
