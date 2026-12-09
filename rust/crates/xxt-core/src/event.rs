//! Events from a run to the window (desktop through the worker's stdout, Android directly).
//!
//! The JSON form is the one the Android app has always consumed (the Python bridge turned the
//! parsed worker output into these objects): `{"type": "log" | "activity" | "progress" |
//! "videopreview" | "workpreview" | "manualtask" | "courselist" | "prompt" | "notify", ...}`.

use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Log {
        level: String,
        message: String,
        time: String,
    },
    /// course | chapter | task_started | task_finished | task_pending | task_failed
    Activity {
        kind: String,
        value: String,
    },
    Progress {
        name: String,
        percent: u32,
        done: String,
        total: String,
    },
    VideoPreview {
        source: String,
        title: String,
        sources: Vec<String>,
        message: String,
    },
    WorkPreview {
        phase: String,
        data: Value,
    },
    ManualTask {
        course: String,
        chapter: String,
        kind: String,
        name: String,
        resolved: bool,
        checking: bool,
    },
    CourseList {
        courses: Vec<Value>,
    },
    Prompt {
        text: String,
    },
    Notify {
        text: String,
    },
}

impl Event {
    pub fn to_json(&self) -> Value {
        match self {
            Event::Log { level, message, time } => json!({"type": "log", "level": level, "message": message, "time": time}),
            Event::Activity { kind, value } => json!({"type": "activity", "kind": kind, "value": value}),
            Event::Progress {
                name,
                percent,
                done,
                total,
            } => {
                json!({"type": "progress", "name": name, "percent": percent, "done": done, "total": total})
            }
            Event::VideoPreview {
                source,
                title,
                sources,
                message,
            } => json!({
                "type": "videopreview", "source": source, "title": title, "valid": true,
                "sources": sources, "message": message,
            }),
            Event::WorkPreview { phase, data } => json!({"type": "workpreview", "phase": phase, "data": data, "valid": true}),
            Event::ManualTask {
                course,
                chapter,
                kind,
                name,
                resolved,
                checking,
            } => json!({
                "type": "manualtask", "course": course, "chapter": chapter, "kind": kind, "name": name,
                "resolved": resolved, "checking": checking,
            }),
            Event::CourseList { courses } => json!({"type": "courselist", "courses": courses}),
            Event::Prompt { text } => json!({"type": "prompt", "text": text}),
            Event::Notify { text } => json!({"type": "notify", "text": text}),
        }
    }

    /// Parse the JSON form back (the desktop reads the worker's lines with this).
    pub fn from_json(v: &Value) -> Option<Event> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        Some(match v.get("type")?.as_str()? {
            "log" => Event::Log {
                level: s("level"),
                message: s("message"),
                time: s("time"),
            },
            "activity" => Event::Activity {
                kind: s("kind"),
                value: s("value"),
            },
            "progress" => Event::Progress {
                name: s("name"),
                percent: v.get("percent").and_then(Value::as_u64).unwrap_or(0) as u32,
                done: s("done"),
                total: s("total"),
            },
            "videopreview" => Event::VideoPreview {
                source: s("source"),
                title: s("title"),
                sources: v
                    .get("sources")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default(),
                message: s("message"),
            },
            "workpreview" => Event::WorkPreview {
                phase: s("phase"),
                data: v.get("data").cloned().unwrap_or(Value::Null),
            },
            "manualtask" => Event::ManualTask {
                course: s("course"),
                chapter: s("chapter"),
                kind: s("kind"),
                name: s("name"),
                resolved: b("resolved"),
                checking: b("checking"),
            },
            "courselist" => Event::CourseList {
                courses: v.get("courses").and_then(Value::as_array).cloned().unwrap_or_default(),
            },
            "prompt" => Event::Prompt { text: s("text") },
            "notify" => Event::Notify { text: s("text") },
            _ => return None,
        })
    }
}

pub trait Sink: Send + Sync {
    fn emit(&self, event: &Event);
}

/// Answers for the run's questions (course choice, Y/n); the window supplies them.
pub trait Input: Send + Sync {
    /// Blocks until the user answered.
    fn read_line(&self, prompt: &str) -> String;
}

struct Hub {
    sink: Option<Arc<dyn Sink>>,
    input: Option<Arc<dyn Input>>,
    preview: bool,
}

static HUB: Lazy<RwLock<Hub>> = Lazy::new(|| {
    RwLock::new(Hub {
        sink: None,
        input: None,
        preview: false,
    })
});
static PROGRESS_SENT: Lazy<Mutex<HashMap<String, Instant>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Where events go for this process. `preview`: the window shows the video / quiz panels.
pub fn install(sink: Arc<dyn Sink>, input: Option<Arc<dyn Input>>, preview: bool) {
    let mut hub = HUB.write();
    hub.sink = Some(sink);
    hub.input = input;
    hub.preview = preview;
}

pub fn uninstall() {
    let mut hub = HUB.write();
    hub.sink = None;
    hub.input = None;
    hub.preview = false;
}

pub fn preview_enabled() -> bool {
    HUB.read().preview
}

pub fn emit(event: Event) {
    // progress bars redraw every second; ~2 updates a second per bar is plenty for the window
    if let Event::Progress { name, percent, .. } = &event {
        let mut sent = PROGRESS_SENT.lock();
        let now = Instant::now();
        if *percent < 100 {
            if let Some(last) = sent.get(name) {
                if now.duration_since(*last).as_secs_f64() < 0.5 {
                    return;
                }
            }
        }
        sent.insert(name.clone(), now);
    }
    let sink = HUB.read().sink.clone();
    if let Some(sink) = sink {
        sink.emit(&event);
    }
}

/// Ask the window (blocking). Without a window the default answer is returned.
pub fn ask(prompt: &str, default: &str) -> String {
    let input = HUB.read().input.clone();
    match input {
        Some(i) => i.read_line(prompt),
        None => default.to_string(),
    }
}

pub fn has_input() -> bool {
    HUB.read().input.is_some()
}

/// Video preview event (only when the window shows previews).
pub fn video_preview(source: &str, sources: Vec<String>, title: &str, message: &str) {
    if !preview_enabled() {
        return;
    }
    let mut sources = sources;
    if !source.is_empty() && !sources.iter().any(|s| s == source) {
        sources.insert(0, source.to_string());
    }
    let source = if source.is_empty() {
        sources.first().cloned().unwrap_or_default()
    } else {
        source.to_string()
    };
    let title = if title.is_empty() {
        "学习通视频".to_string()
    } else {
        title.to_string()
    };
    let message: String = message.chars().take(80).collect();
    emit(Event::VideoPreview {
        source,
        title,
        sources,
        message,
    });
}

pub fn work_preview(data: Value) {
    if !preview_enabled() {
        return;
    }
    let phase = data.get("phase").and_then(Value::as_str).unwrap_or("").to_string();
    emit(Event::WorkPreview { phase, data });
}
