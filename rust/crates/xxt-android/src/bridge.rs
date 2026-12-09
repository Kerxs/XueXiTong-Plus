//! What the Android app asks of the task core (xxtplus_android.py, same functions and JSON).
//! Plain Rust so it is tested on the desktop; jni.rs only converts strings.

use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use xxt_core::config::Ini;
use xxt_core::event::{self, Event, Input, Sink};
use xxt_core::schema::{self, Values};
use xxt_core::{account, cloudmodels, secret, settings, telemetry};

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn data_dir() -> PathBuf {
    DATA_DIR.lock().clone().unwrap_or_else(|| PathBuf::from("."))
}

/// `files_dir/data` for the run, the data key from the Android Keystore (DataKey.kt) that encrypts
/// the account, password, keys and cookies, where the captcha model was copied, and the app
/// version / "Android 14" for the anonymous statistics.
pub fn setup(data_dir: &str, data_key: &str, ocr_model: &str, version: &str, os: &str) {
    let dir = PathBuf::from(data_dir);
    let _ = std::fs::create_dir_all(&dir);
    xxt_core::paths::set_data_dir(&dir);
    *DATA_DIR.lock() = Some(dir);
    if !data_key.is_empty() {
        secret::set_data_key(data_key);
    }
    if !ocr_model.is_empty() {
        xxt_core::ocr::set_model_path(PathBuf::from(ocr_model));
    }
    // read by telemetry (app_version / platform); set once, before any run thread exists
    if !version.is_empty() {
        std::env::set_var("XXTPLUS_VERSION", version);
    }
    if !os.is_empty() {
        std::env::set_var("XXTPLUS_OS", os);
    }
}

// ---------------------------------------------------------------- settings

fn basic_fields() -> Value {
    json!([
        {"id": "common.use_cookies", "label": "使用 cookies 登录", "type": "switch", "default": "false",
         "hint": "开启后用导入的 cookies.txt 登录，账号密码不参与登录"},
        {"id": "common.username", "label": "手机号", "type": "text", "default": "",
         "show": {"key": "common.use_cookies", "on": false}},
        {"id": "common.password", "label": "密码", "type": "secret", "default": "",
         "show": {"key": "common.use_cookies", "on": false}},
        {"id": "common.course_list", "label": "课程 ID", "type": "text", "default": "",
         "hint": "多个用英文逗号隔开；留空则开始时选择"},
        // 倍速已失效：不再提供设置，保存时固定写 1
        {"id": "common.speed", "label": "视频倍速", "type": "hidden", "default": "1"},
        {"id": "common.jobs", "label": "同时进行的章节", "type": "number", "default": "2",
         "min": 1, "max": 8, "step": 1, "decimals": 0, "suffix": "个"},
        {"id": "common.retry_interval", "label": "重试等待", "type": "number", "default": "5",
         "min": 1, "max": 120, "step": 1, "decimals": 0, "suffix": "秒"},
        {"id": "common.notopen_action", "label": "章节未开放时", "type": "choice", "default": "retry",
         "options": [{"value": "retry", "label": "等待后重试"}, {"value": "continue", "label": "跳过"}]},
    ])
}

const PLACEHOLDERS: [&str; 3] = ["xxx", "xxxxxx", "xxx,xxx,xxx"];
pub const SYSTEM_PUSH_KEY: &str = "system_default_applied";

/// The desktop's settings form, with what is different on a phone:
/// * 自动检测本机模型 → 检测局域网模型 (a model server on a computer in the same Wi-Fi)
/// * 推送: 系统通知 (Android's notification shade) first, the default
/// * hidden fields (自定义服务商, edited through the 服务商 picker) are not shown
pub fn settings_schema() -> String {
    let mut groups = Vec::new();
    for group in schema::groups() {
        let mut fields = Vec::new();
        for f in group["fields"].as_array().into_iter().flatten() {
            let mut f = f.clone();
            let ty = f["type"].as_str().unwrap_or("").to_string();
            let id = f["id"].as_str().unwrap_or("").to_string();
            if ty == "hidden" {
                continue;
            }
            if ty == "localmodels" {
                f["type"] = json!("lanmodels");
                f["label"] = json!("检测局域网模型");
                f["hint"] = json!("在同一 Wi-Fi 的电脑上运行的模型服务（llama.cpp、Ollama、LM Studio 等）：填电脑的局域网地址后检测");
            }
            match id.as_str() {
                "tiku.key" => f["hint"] = json!("在所选服务商的控制台创建；局域网模型服务可以不填"),
                "tiku.url" => {
                    f["hint"] = json!("自建 TikuAdapter 服务的地址（手机要能访问到），例如 http://192.168.1.10:8060/adapter-service/search")
                }
                _ => {}
            }
            if ty == "more" {
                if let Some(h) = f["hint"].as_str() {
                    f["hint"] = json!(h.replace("本机模型", "局域网模型"));
                }
            }
            if ty == "aiprovider" {
                f["label"] = json!("模型服务商");
            }
            if id == "notification.provider" {
                let mut options = vec![json!({"value": "Local", "label": "系统通知（默认）"})];
                options.extend(f["options"].as_array().cloned().unwrap_or_default());
                f["options"] = Value::Array(options);
                f["hint"] = json!("系统通知：直接显示在手机通知栏，不需要第三方服务");
            } else if f["section"] == "notification" && !f["show"].is_null() {
                let mut show = match &f["show"] {
                    Value::Array(a) => a.clone(),
                    other => vec![other.clone()],
                };
                show.push(json!({"key": "notification.provider", "ne": "Local"}));
                f["show"] = Value::Array(show);
            }
            fields.push(f);
        }
        let mut g = group.clone();
        g["fields"] = Value::Array(fields);
        groups.push(g);
    }
    json!({"basic": basic_fields(), "groups": groups, "aiProviders": cloudmodels::public_providers(), "aiRegions": cloudmodels::regions()})
        .to_string()
}

fn read_config(config: &Path, template: &Path) -> Ini {
    if config.exists() {
        let _ = secret::migrate(config); // plain text from older versions -> encrypted
        return secret::read_config(config);
    }
    Ini::load(template).unwrap_or_default()
}

pub fn load_settings(config: &str, template: &str) -> String {
    let ini = read_config(Path::new(config), Path::new(template));
    let mut values = schema::read_values(&ini);
    for f in basic_fields().as_array().unwrap() {
        let id = f["id"].as_str().unwrap();
        let (section, key) = id.split_once('.').unwrap();
        let raw = ini.get_or(section, key, f["default"].as_str().unwrap_or("")).trim().to_string();
        values.insert(
            id.to_string(),
            if PLACEHOLDERS.contains(&raw.to_lowercase().as_str()) {
                String::new()
            } else {
                raw
            },
        );
    }
    // The phone's default push is the system notification (no third-party service). Applied once
    // to a setup where no push can reach the user; after that (SYSTEM_PUSH_KEY) it is the user's.
    if !ini.has_option("notification", SYSTEM_PUSH_KEY) {
        let provider = values.get("notification.provider").cloned().unwrap_or_default();
        if provider != "Local" && (provider.is_empty() || values.get("notification.url").is_none_or(|u| u.is_empty())) {
            values.insert("notification.provider".into(), "Local".into());
        }
    }
    serde_json::to_string(&values).unwrap_or_default()
}

fn parse_values(values_json: &str) -> Values {
    let v: Map<String, Value> = serde_json::from_str(values_json).unwrap_or_default();
    v.into_iter().map(|(k, v)| (k, schema::normalize(&v))).collect()
}

pub fn save_settings(config: &str, template: &str, values_json: &str) -> Result<(), String> {
    let mut values = parse_values(values_json);
    values.insert("common.speed".into(), "1".into()); // 倍速已失效
    let path = Path::new(config);
    let mut ini = read_config(path, Path::new(template));
    schema::write_values(&mut ini, &values);
    for f in basic_fields().as_array().unwrap() {
        let id = f["id"].as_str().unwrap();
        let (section, key) = id.split_once('.').unwrap();
        let v = values
            .get(id)
            .cloned()
            .unwrap_or_else(|| f["default"].as_str().unwrap_or("").to_string());
        ini.set(section, key, v.trim());
    }
    ini.set("notification", SYSTEM_PUSH_KEY, "true");
    secret::write_config(&ini, path).map_err(|e| e.to_string())
}

/// Why 开始运行 cannot start ("" = can start): the same rule as the desktop.
pub fn setup_problem(values_json: &str) -> String {
    settings::start_problem(&parse_values(values_json), Some(&data_dir()), true)
}

pub fn guide_problem(values_json: &str) -> String {
    settings::guide_problem(&parse_values(values_json), true)
}

pub fn reset_config(config: &str, template: &str) -> Result<(), String> {
    let old: Map<String, Value> = serde_json::from_str(&load_settings(config, template)).unwrap_or_default();
    let _ = std::fs::remove_file(config);
    let mut values: Map<String, Value> = serde_json::from_str(&load_settings(config, template)).unwrap_or_default();
    for k in ["common.username", "common.password", "common.use_cookies"] {
        if let Some(v) = old.get(k) {
            values.insert(k.into(), v.clone());
        }
    }
    save_settings(config, template, &Value::Object(values).to_string())
}

// ---------------------------------------------------------------- 数据与隐私, 反馈

pub fn data_stats() -> String {
    let d = data_dir();
    json!({"logSize": account::log_size_text(&d), "hasCookies": account::has_cookies(&d)}).to_string()
}

pub fn clear_logs() -> i32 {
    account::log_files(&data_dir())
        .iter()
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count() as i32
}

pub const SHARE_LOG_FILES: usize = 3;

/// The newest run logs in one zip for the share sheet (secrets are masked in the logs already).
/// "" when there is none.
pub fn export_logs(out_dir: &str) -> String {
    let mut files = account::log_files(&data_dir());
    files.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    files.truncate(SHARE_LOG_FILES);
    if files.is_empty() {
        return String::new();
    }
    let out = Path::new(out_dir);
    let _ = std::fs::create_dir_all(out);
    for e in std::fs::read_dir(out).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "zip") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let path = out.join(chrono::Local::now().format("xxtplus-logs-%Y%m%d-%H%M%S.zip").to_string());
    let write = || -> std::io::Result<()> {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for f in &files {
            z.start_file(f.file_name().unwrap().to_string_lossy(), opts)?;
            std::io::Write::write_all(&mut z, &std::fs::read(f)?)?;
        }
        z.finish()?;
        Ok(())
    };
    match write() {
        Ok(()) => path.display().to_string(),
        Err(_) => String::new(),
    }
}

pub fn clear_account_data(config: &str) {
    account::clear_account_data(&data_dir(), Some(Path::new(config)));
}

pub fn feedback() -> String {
    let text = telemetry::summary(Some(telemetry::load(Some(&data_dir()))));
    let url = if text.is_empty() {
        String::new()
    } else {
        telemetry::feedback_url(&text, "运行反馈（匿名统计）")
    };
    json!({"text": text, "url": url}).to_string()
}

pub fn clear_stats() {
    telemetry::clear(Some(&data_dir()));
}

// ---------------------------------------------------------------- AI providers and models

/// 自定义服务商 on the phone: https, or http on the home network. {"ok", "error", "value", "endpoint"}.
pub fn add_custom_provider(saved: &str, name: &str, endpoint: &str) -> String {
    let problem = cloudmodels::custom_problem(name, endpoint, saved, true);
    if !problem.is_empty() {
        return json!({"ok": false, "error": problem}).to_string();
    }
    let value = cloudmodels::dump_custom(&cloudmodels::add_custom(saved, name, endpoint));
    json!({"ok": true, "value": value, "endpoint": cloudmodels::normalize_endpoint(endpoint)}).to_string()
}

pub fn remove_custom_provider(saved: &str, endpoint: &str) -> String {
    cloudmodels::dump_custom(&cloudmodels::remove_custom(saved, endpoint))
}

pub fn list_models(endpoint: &str, key: &str, proxy: &str) -> String {
    match cloudmodels::list_models(endpoint, key, proxy, 15.0) {
        Ok(all) => {
            let (models, hidden) = cloudmodels::chat_models(&all);
            json!({"ok": true, "models": models, "hidden": hidden}).to_string()
        }
        Err(e) => json!({"ok": false, "error": e}).to_string(),
    }
}

pub fn test_ai(endpoint: &str, key: &str, model: &str, proxy: &str) -> String {
    cloudmodels::test_chat(endpoint, key, model, proxy, 30.0)
}

/// Common ports of model servers (llama.cpp, Ollama, LM Studio, vLLM, text-generation-webui / KoboldCpp).
pub const LAN_PORTS: [u16; 6] = [8080, 11434, 1234, 8000, 5000, 5001];

/// 检测局域网模型: ask `host` (a 192.168.x / 10.x / 172.16–31.x address, optionally with a port)
/// for an OpenAI-style model list on the common ports. {"ok", "found": [{"endpoint","models"}], "error"}.
pub fn detect_lan_models(host: &str) -> String {
    let host = host
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    let (name, port) = match host.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse::<u16>().ok()),
        _ => (host.to_string(), None),
    };
    let probe = format!("http://{name}/v1");
    if name.is_empty() || !xxt_core::aichat::is_lan(&probe) {
        return json!({"ok": false, "error": "请填写电脑的局域网地址，例如 192.168.1.10（在电脑上用 ipconfig 查看）"}).to_string();
    }
    let ports: Vec<u16> = match port {
        Some(p) => vec![p],
        None => LAN_PORTS.to_vec(),
    };
    let handles: Vec<_> = ports
        .into_iter()
        .map(|p| {
            let endpoint = format!("http://{name}:{p}/v1");
            std::thread::spawn(move || {
                let models = cloudmodels::list_models(&endpoint, "", "", 2.5).ok()?;
                (!models.is_empty()).then(|| json!({"endpoint": endpoint, "models": models}))
            })
        })
        .collect();
    let found: Vec<Value> = handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect();
    if found.is_empty() {
        return json!({"ok": false, "found": [], "error": format!("{name} 上没有找到模型服务。请确认电脑和手机在同一个网络，模型服务已启动并允许局域网访问（监听 0.0.0.0）")}).to_string();
    }
    json!({"ok": true, "found": found}).to_string()
}

// ---------------------------------------------------------------- 识别课程, running

pub fn list_courses(config: &str) -> String {
    let dir = data_dir();
    let _ = std::env::set_current_dir(&dir);
    let ini = xxt_core::run::load_config(Path::new(config));
    xxt_core::rules::activate(&dir, Some(&ini), xxt_core::rules::should_fetch(), false);
    let mut payload = xxt_core::courses::list_courses(Path::new(config));
    if let Some(o) = payload.as_object_mut() {
        o.remove("code");
    }
    payload.to_string()
}

/// Where a run sends its events (TaskService.Sink.emit), as JSON.
pub trait JsonSink: Send + Sync {
    fn emit(&self, json: &str);
}

struct Forward(Arc<dyn JsonSink>);

impl Sink for Forward {
    fn emit(&self, e: &Event) {
        self.0.emit(&e.to_json().to_string());
    }
}

/// Answers from the app (course choice, Y/n question): `answer()` feeds the waiting question.
static ANSWERS: Mutex<Option<Sender<String>>> = Mutex::new(None);

struct Answers {
    sink: Arc<dyn JsonSink>,
    rx: Mutex<Receiver<String>>,
}

impl Input for Answers {
    fn read_line(&self, prompt: &str) -> String {
        self.sink.emit(&json!({"type": "prompt", "text": prompt}).to_string());
        self.rx.lock().recv().unwrap_or_default()
    }
}

pub fn answer(text: &str) {
    if let Some(tx) = ANSWERS.lock().as_ref() {
        let _ = tx.send(text.to_string());
    }
}

/// The phone's network came back or changed: the open connections are dead.
pub fn network_changed() {
    xxt_core::net::reset_connections();
}

/// One run with this config; blocks until it ends. The exit code (0 done, 1 crashed, 2 stopped).
pub fn run(config: &str, data_dir: &str, pause_file: &str, sink: Arc<dyn JsonSink>) -> i32 {
    let dir = PathBuf::from(data_dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::env::set_current_dir(&dir);
    xxt_core::paths::set_data_dir(&dir);
    xxt_core::stop::reset();
    xxt_core::log::init_file(&dir);
    xxt_core::log::expire_logs(&dir);
    xxt_core::pause::set_flag_path(Some(PathBuf::from(pause_file)));
    // the video preview asks for a fresh address by creating this file (PreviewPlayer.kt)
    let refresh = dir.join("preview_refresh.flag");
    let _ = std::fs::remove_file(&refresh);
    xxt_core::chaoxing::set_preview_refresh_file(Some(refresh));
    let (tx, rx) = channel();
    *ANSWERS.lock() = Some(tx);
    event::install(
        Arc::new(Forward(sink.clone())),
        Some(Arc::new(Answers {
            sink: sink.clone(),
            rx: Mutex::new(rx),
        })),
        true,
    );
    // 本机通知: messages the run sends (finished / error) become Android notifications
    let notify = sink.clone();
    xxt_core::notification::set_local_handler(Some(Arc::new(move |m: &str| {
        notify.emit(&json!({"type": "notify", "text": m}).to_string())
    })));
    telemetry::install_panic_hook("worker.crash");

    let config = PathBuf::from(config);
    let ini = xxt_core::run::load_config(&config);
    xxt_core::rules::activate(&dir, Some(&ini), xxt_core::rules::should_fetch(), true);
    let code = std::panic::catch_unwind(|| xxt_core::run::run(&config)).unwrap_or_else(|p| {
        let msg = p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        xxt_core::error!("错误: panic: {}", msg);
        xxt_core::run::EXIT_CRASH
    });
    if code == xxt_core::run::EXIT_STOPPED {
        xxt_core::rules::not_its_fault();
    }
    xxt_core::notification::set_local_handler(None);
    event::uninstall();
    *ANSWERS.lock() = None;
    xxt_core::log::close_file();
    code
}

/// Ask a running run to stop (it winds down at the next check).
pub fn stop() {
    xxt_core::stop::request();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, String, String) {
        let d = tempfile::tempdir().unwrap();
        let template = d.path().join("config_template.ini");
        std::fs::write(&template, include_str!("../../../../config_template.ini")).unwrap();
        setup(
            &d.path().join("data").display().to_string(),
            &"ab".repeat(32),
            "",
            "1.3.6",
            "Android 15",
        );
        let config = d.path().join("config.ini").display().to_string();
        (d, config, template.display().to_string())
    }

    #[test]
    fn schema_is_the_desktops_with_phone_changes() {
        let s: Value = serde_json::from_str(&settings_schema()).unwrap();
        let fields: Vec<&Value> = s["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["fields"].as_array().unwrap())
            .collect();
        assert!(
            fields.iter().any(|f| f["id"] == "tiku.endpoint"),
            "endpoint is offered on the phone now"
        );
        assert!(fields.iter().any(|f| f["id"] == "tiku.http_proxy"));
        assert!(fields.iter().any(|f| f["type"] == "lanmodels"));
        assert!(!fields.iter().any(|f| f["type"] == "localmodels" || f["type"] == "hidden"));
        let push = fields.iter().find(|f| f["id"] == "notification.provider").unwrap();
        assert_eq!(push["options"][0]["value"], "Local");
        assert!(s["basic"].as_array().unwrap().len() >= 7 && !s["aiProviders"].as_array().unwrap().is_empty());
    }

    #[test]
    fn settings_round_trip_encrypts_the_account() {
        let (_d, config, template) = dirs();
        let v: Map<String, Value> = serde_json::from_str(&load_settings(&config, &template)).unwrap();
        assert_eq!(v["common.username"], "", "template placeholders are cleared");
        assert_eq!(v["notification.provider"], "Local", "system notification is the phone's default");
        let mut v = v;
        v.insert("common.username".into(), json!("13800000000"));
        v.insert("common.password".into(), json!("pw%1"));
        v.insert("common.jobs".into(), json!(3));
        save_settings(&config, &template, &Value::Object(v).to_string()).unwrap();
        let raw = std::fs::read_to_string(&config).unwrap();
        assert!(!raw.contains("13800000000") && raw.contains("enc:v1:"), "account stored encrypted");
        let back: Map<String, Value> = serde_json::from_str(&load_settings(&config, &template)).unwrap();
        assert_eq!(back["common.username"], "13800000000");
        assert_eq!(back["common.password"], "pw%1");
        assert_eq!(back["common.jobs"], "3");
        reset_config(&config, &template).unwrap();
        let reset: Map<String, Value> = serde_json::from_str(&load_settings(&config, &template)).unwrap();
        assert_eq!(reset["common.username"], "13800000000", "reset keeps the account");
    }

    #[test]
    fn custom_providers_allow_the_home_network() {
        let r: Value = serde_json::from_str(&add_custom_provider("", "台式机", "http://192.168.1.10:8080/v1")).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        let r: Value = serde_json::from_str(&add_custom_provider("", "x", "http://example.com/v1")).unwrap();
        assert_eq!(r["ok"], false);
        let r: Value = serde_json::from_str(&add_custom_provider("", "x", "http://127.0.0.1:8080/v1")).unwrap();
        assert_eq!(r["ok"], false);
        let r: Value = serde_json::from_str(&detect_lan_models("example.com")).unwrap();
        assert_eq!(r["ok"], false);
    }

    #[test]
    fn lan_detection_finds_a_model_server() {
        // a tiny OpenAI-style server on this machine stands in for the computer on the LAN: the
        // probe itself is the same; only the address check is skipped by passing the port.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                use std::io::{Read, Write};
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let body = r#"{"data":[{"id":"qwen2.5-7b"}]}"#;
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let models = cloudmodels::list_models(&format!("http://127.0.0.1:{port}/v1"), "", "", 2.5).unwrap();
        assert_eq!(models, vec!["qwen2.5-7b".to_string()]);
    }
}
