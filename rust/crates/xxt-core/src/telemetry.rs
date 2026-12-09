//! Anonymous usage statistics (api/telemetry.py; on by default since 1.3.0, the guide says so and
//! the switch turns it off).
//!
//! Only counts under fixed names, durations, sizes, the app version, the system and a random
//! install id; for a crash the error type and where in this program it happened. Names outside
//! `KEY` are dropped. Every failure is swallowed; uploads run in their own thread.
//!
//! Upload only from released builds (release profile) or when XXTPLUS_TELEMETRY_URL names a
//! server; `XXTPLUS_TELEMETRY_URL=off` turns uploading off (tests must set it).

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const REPO: &str = "Kerxs/XueXiTong-Plus";
pub const TELEMETRY_URL: &str = "https://113.44.140.180:8443/v1/report";
pub const TELEMETRY_CERT: &str = "-----BEGIN CERTIFICATE-----
MIIBnjCCAUSgAwIBAgIUPxCkBNlopGqCPazLUhRi1s1vQ5AwCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwReHh0cGx1cy10ZWxlbWV0cnkwHhcNMjYxMjAyMTI1MzM4WhcN
MzYxMTI5MTI1MzM4WjAcMRowGAYDVQQDDBF4eHRwbHVzLXRlbGVtZXRyeTBZMBMG
ByqGSM49AgEGCCqGSM49AwEHA0IABEwHfcrNvQ1KfzxpDb5RDHYmFjs47dZLjA7x
nsI6XxvzxJtSQA5ZzL2rJHRty+4kflSSqdnKuku54ilrUo59ChCjZDBiMB0GA1Ud
DgQWBBQ9BVyFubMX+pLktjKCnU8n/5zDnDAfBgNVHSMEGDAWgBQ9BVyFubMX+pLk
tjKCnU8n/5zDnDAPBgNVHRMBAf8EBTADAQH/MA8GA1UdEQQIMAaHBHEsjLQwCgYI
KoZIzj0EAwIDSAAwRQIhAJUAhNoNQ3ma5+K+ayamPyC9c0mO0QhdavNwCyXX24KU
AiAKZ4Tja0CKzrZbVsUycRLzvq2144BwcHRA41q0ZFyN4w==
-----END CERTIFICATE-----
";
pub const STATS_FILE: &str = "stats.json";
pub const MAX_BODY: usize = 6000;
pub const MAX_QUEUE: usize = 50;
pub const MAX_QUEUE_BYTES: usize = 200_000;
pub const MAX_REPORT_BYTES: usize = 16_000;
pub const UPLOAD_TIMEOUT: u64 = 10;
pub const SCHEMA: i64 = 1;

pub const LABELS: &[(&str, &str)] = &[
    ("runs", "运行次数"),
    ("video.ok", "视频完成"),
    ("video.fail", "视频失败"),
    ("video.unconfirmed", "视频看完但平台暂未确认"),
    ("workid.ok", "章节检测完成"),
    ("workid.fail", "章节检测失败"),
    ("work.graded_skip", "章节检测已批阅（跳过）"),
    ("document.ok", "课件完成"),
    ("document.fail", "课件失败"),
    ("live.ok", "直播完成"),
    ("live.fail", "直播失败"),
    ("other.manual", "需要手动完成的内容"),
    ("homework.submitted", "作业已提交"),
    ("homework.saved", "作业只保存"),
    ("homework.skipped", "作业已交过"),
    ("homework.failed", "作业未能完成"),
    ("workid.err_fetch", "章节检测：读不到题目"),
    ("workid.err_answer", "章节检测：查答案出错"),
    ("workid.err_submit", "章节检测：提交被拒绝"),
    ("workid.err_result", "章节检测：重做后仍有错题"),
    ("workid.err_other", "章节检测：其他错误"),
    ("workid.stuck", "章节检测同样原因反复失败（转手动）"),
    ("captcha.seen", "遇到验证码"),
    ("captcha.restart", "因验证码重新开始"),
    ("captcha.skipped", "验证码次数用完（转手动）"),
    ("relogin", "重新登录"),
    ("chapter.retry", "章节重试"),
    ("run.stopped", "运行被停止（有原因）"),
    ("run.login_ssl", "登录时加密连接被拦截"),
    ("network.wait", "等待网络恢复"),
    ("chapters.done", "已完成章节"),
    ("chapters.total", "章节总数"),
    ("ai.requests", "AI 请求次数"),
    ("ai.questions", "交给 AI 的题目"),
    ("net.requests", "网络请求"),
    ("net.fail", "网络请求失败"),
    ("net.timeout", "网络请求超时"),
    ("app.start", "应用启动"),
    ("app.exit", "应用正常退出"),
    ("app.crash", "应用崩溃"),
    ("app.hotfix_bad", "任务代码更新出错、已退回自带版本"),
    ("worker.crash", "任务进程异常退出"),
    ("worker.hang", "任务卡住"),
    ("worker.restart", "任务自动重新开始"),
    ("preview.fail", "视频预览失败"),
];

static KEY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(runs|video|audio|live|workid|work|document|other|homework|captcha|relogin|chapter|chapters|run|network|net|ai|app|worker|preview|task|perf|cfg|rules)(\.[a-z][a-z0-9_]{0,23}){0,3}$",
    )
    .unwrap()
});

struct State {
    enabled: bool,
    folder: Option<PathBuf>,
    process: String,
    started: Instant,
    counts: BTreeMap<String, i64>,
    timings: BTreeMap<String, (f64, i64)>,
    gauges: BTreeMap<String, f64>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    Mutex::new(State {
        enabled: false,
        folder: None,
        process: "worker".into(),
        started: Instant::now(),
        counts: BTreeMap::new(),
        timings: BTreeMap::new(),
        gauges: BTreeMap::new(),
    })
});
static UPLOADING: Lazy<Mutex<Option<std::thread::JoinHandle<()>>>> = Lazy::new(|| Mutex::new(None));

pub fn configure(enabled: bool, folder: Option<&Path>, process: &str) {
    {
        let mut s = STATE.lock();
        s.enabled = enabled;
        s.folder = Some(folder.map(Path::to_path_buf).unwrap_or_else(crate::paths::data_dir));
        s.process = if process == "gui" { "gui".into() } else { "worker".into() };
        s.started = Instant::now();
        s.counts.clear();
        s.timings.clear();
        s.gauges.clear();
    }
    if !enabled {
        discard(folder);
    }
}

pub fn enabled() -> bool {
    STATE.lock().enabled
}

pub fn ok_key(key: &str) -> bool {
    KEY.is_match(key)
}

pub fn count(key: &str) {
    count_n(key, 1);
}

pub fn count_n(key: &str, n: i64) {
    let mut s = STATE.lock();
    if !s.enabled || n == 0 || !ok_key(key) {
        return;
    }
    *s.counts.entry(key.to_string()).or_insert(0) += n;
}

pub fn timing(key: &str, seconds: f64) {
    let mut s = STATE.lock();
    if !s.enabled || !ok_key(key) || seconds < 0.0 {
        return;
    }
    let slot = s.timings.entry(key.to_string()).or_insert((0.0, 0));
    slot.0 += seconds;
    slot.1 += 1;
}

pub fn gauge(key: &str, value: f64) {
    let mut s = STATE.lock();
    if !s.enabled || !ok_key(key) {
        return;
    }
    let e = s.gauges.entry(key.to_string()).or_insert(f64::NEG_INFINITY);
    *e = e.max(value);
}

/// `let _t = telemetry::timed("task.video");` records the time when dropped.
pub struct Timed {
    key: String,
    start: Instant,
}

pub fn timed(key: &str) -> Timed {
    Timed {
        key: key.to_string(),
        start: Instant::now(),
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        timing(&self.key, self.start.elapsed().as_secs_f64());
    }
}

// ----------------------------------------------------------------- files

fn folder(f: Option<&Path>) -> PathBuf {
    f.map(Path::to_path_buf)
        .or_else(|| STATE.lock().folder.clone())
        .unwrap_or_else(crate::paths::data_dir)
}

pub fn path(f: Option<&Path>) -> PathBuf {
    folder(f).join(STATS_FILE)
}

fn queue_path(f: Option<&Path>, process: Option<&str>) -> PathBuf {
    let p = process.map(str::to_string).unwrap_or_else(|| STATE.lock().process.clone());
    folder(f).join(format!("telemetry_queue_{p}.json"))
}

pub fn load(f: Option<&Path>) -> Map<String, Value> {
    std::fs::read(path(f))
        .ok()
        .and_then(|r| serde_json::from_slice::<Value>(&r).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write(file: &Path, data: &Value) {
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    if serde::Serialize::serialize(data, &mut ser).is_ok() {
        let _ = crate::config::write_atomic(file, &buf);
    }
}

pub fn install_id(f: Option<&Path>, create: bool) -> String {
    static HEX32: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[0-9a-f]{32}$").unwrap());
    let mut data = load(f);
    let value = data.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if HEX32.is_match(&value) {
        return value;
    }
    if !create {
        return String::new();
    }
    let id: String = (0..16).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
    data.insert("id".into(), json!(id));
    write(&path(f), &Value::Object(data));
    id
}

pub fn clear(f: Option<&Path>) {
    discard(f);
}

pub fn discard(f: Option<&Path>) {
    for file in [path(f), queue_path(f, Some("gui")), queue_path(f, Some("worker"))] {
        let _ = std::fs::remove_file(file);
    }
}

// ----------------------------------------------------------------- this process

pub fn peak_memory_mb() -> f64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut info: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        info.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut info, info.cb) != 0 {
            return info.PeakWorkingSetSize as f64 / 1048576.0;
        }
        0.0
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmHWM:"))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
            })
            .map(|kb| kb / 1024.0)
            .unwrap_or(0.0)
    }
}

pub fn platform() -> String {
    let named = std::env::var("XXTPLUS_OS").unwrap_or_default();
    if !named.trim().is_empty() {
        return named.trim().chars().take(40).collect();
    }
    #[cfg(windows)]
    {
        let build = windows_build();
        return if build >= 22000 { "Windows 11".into() } else { "Windows 10".into() };
    }
    #[cfg(target_os = "android")]
    {
        return "Android".into();
    }
    #[allow(unreachable_code)]
    std::env::consts::OS.to_string()
}

#[cfg(windows)]
pub fn windows_build() -> u32 {
    // RtlGetVersion is not lied to by compatibility shims (GetVersionEx is).
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: std::mem::size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
    };
    unsafe {
        RtlGetVersion(&mut info);
    }
    info.build
}

fn cpu_seconds() -> f64 {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let mut c: FILETIME = std::mem::zeroed();
        let mut e = c;
        let mut k = c;
        let mut u = c;
        if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) != 0 {
            let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
            return t(k) + t(u);
        }
        0.0
    }
    #[cfg(not(windows))]
    {
        0.0
    }
}

pub fn app_version() -> String {
    let v = std::env::var("XXTPLUS_VERSION").unwrap_or_default();
    if !v.trim().is_empty() {
        return v.trim().to_string();
    }
    crate::version().to_string()
}

// ----------------------------------------------------------------- reports

fn report(
    kind: &str,
    counts: &BTreeMap<String, i64>,
    timings: &BTreeMap<String, (f64, i64)>,
    gauges: &BTreeMap<String, f64>,
    crash: Option<Value>,
) -> Value {
    let process = STATE.lock().process.clone();
    let mut r = json!({
        "v": SCHEMA, "kind": kind, "id": install_id(None, true), "app": app_version().chars().take(20).collect::<String>(),
        "os": platform(), "proc": process, "day": chrono::Local::now().format("%Y-%m-%d").to_string(),
        "counts": counts.iter().filter(|(k, v)| ok_key(k) && **v != 0).map(|(k, v)| (k.clone(), json!(v))).collect::<Map<_, _>>(),
    });
    if !timings.is_empty() {
        r["timings"] = timings
            .iter()
            .filter(|(k, v)| ok_key(k) && v.1 != 0)
            .map(|(k, v)| (k.clone(), json!([(v.0 * 1000.0).round() as i64, v.1])))
            .collect::<Map<_, _>>()
            .into();
    }
    if !gauges.is_empty() {
        r["gauges"] = gauges
            .iter()
            .filter(|(k, _)| ok_key(k))
            .map(|(k, v)| (k.clone(), json!((v * 10.0).round() / 10.0)))
            .collect::<Map<_, _>>()
            .into();
    }
    if let Some(c) = crash {
        r["crash"] = c;
    }
    r
}

fn enqueue(report: Value) {
    if serde_json::to_string(&report).map(|s| s.len()).unwrap_or(usize::MAX) > MAX_REPORT_BYTES {
        return;
    }
    let file = queue_path(None, None);
    let mut queue: Vec<Value> = std::fs::read(&file)
        .ok()
        .and_then(|r| serde_json::from_slice(&r).ok())
        .unwrap_or_default();
    queue.push(report);
    if queue.len() > MAX_QUEUE {
        queue.drain(..queue.len() - MAX_QUEUE);
    }
    while queue.len() > 1 && serde_json::to_string(&queue).map(|s| s.len()).unwrap_or(0) > MAX_QUEUE_BYTES {
        queue.remove(0);
    }
    write(&file, &Value::Array(queue));
}

/// End of a run (or of the app): merge into stats.json, queue a report, try to send.
pub fn save(kind: &str) {
    if !enabled() {
        return;
    }
    gauge("perf.mem_peak_mb", peak_memory_mb());
    gauge("perf.cpu_s", cpu_seconds());
    let started = STATE.lock().started;
    gauge("perf.run_s", started.elapsed().as_secs_f64());
    let (mut run, timings, gauges) = {
        let mut s = STATE.lock();
        (
            std::mem::take(&mut s.counts),
            std::mem::take(&mut s.timings),
            std::mem::take(&mut s.gauges),
        )
    };
    if kind == "run" {
        *run.entry("runs".into()).or_insert(0) += 1;
    }
    let mut data = load(None);
    let mut counts: Map<String, Value> = data.get("counts").and_then(Value::as_object).cloned().unwrap_or_default();
    for (k, v) in &run {
        let cur = counts.get(k).and_then(Value::as_i64).unwrap_or(0);
        counts.insert(k.clone(), json!(cur + v));
    }
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let version = std::env::var("XXTPLUS_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| data.get("version").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(app_version);
    let since = data
        .get("since")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| today.clone());
    data.insert("id".into(), json!(install_id(None, true)));
    data.insert("version".into(), json!(version));
    data.insert("platform".into(), json!(platform()));
    data.insert("since".into(), json!(since));
    data.insert("updated".into(), json!(today));
    data.insert("counts".into(), Value::Object(counts));
    write(&path(None), &Value::Object(data));
    enqueue(report(kind, &run, &timings, &gauges, None));
    flush(0.0);
}

// ----------------------------------------------------------------- crashes

pub fn scrub_text(text: &str) -> String {
    static URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"https?://\S+").unwrap());
    static PATH: Lazy<Regex> = Lazy::new(|| Regex::new(r#"[A-Za-z]:[\\/][^\s'"]*|(?:/[\w.\-]+){2,}"#).unwrap());
    static MAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"\S+@\S+\.\S+").unwrap());
    static DIGITS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d{5,}").unwrap());
    static CJK: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\x{3400}-\x{9FFF}\x{F900}-\x{FAFF}]+").unwrap());
    let t = crate::log::redact(text);
    let t = URL.replace_all(&t, "<url>");
    let t = PATH.replace_all(&t, "<path>");
    let t = MAIL.replace_all(&t, "<mail>");
    let t = DIGITS.replace_all(&t, "<n>");
    let t = CJK.replace_all(&t, "<文>");
    t.chars().take(200).collect()
}

/// A crash: the error type, a scrubbed message and where (file:function:line inside this program).
pub fn record_crash(kind: &str, message: &str, frames: &[String], key: &str) {
    if !enabled() {
        return;
    }
    let crash = json!({"type": kind.chars().take(60).collect::<String>(), "message": scrub_text(message), "frames": frames.iter().rev().take(12).rev().collect::<Vec<_>>()});
    let mut counts = BTreeMap::new();
    counts.insert(key.to_string(), 1);
    enqueue(report("crash", &counts, &BTreeMap::new(), &BTreeMap::new(), Some(crash)));
    let mut data = load(None);
    let mut c: Map<String, Value> = data.get("counts").and_then(Value::as_object).cloned().unwrap_or_default();
    let cur = c.get(key).and_then(Value::as_i64).unwrap_or(0);
    c.insert(key.into(), json!(cur + 1));
    data.insert("counts".into(), Value::Object(c));
    write(&path(None), &Value::Object(data));
}

/// Crash reports for panics: the panic location is inside this program (crate paths only).
pub fn install_panic_hook(key: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let frame = info.location().map(|l| {
            let f = l.file().replace('\\', "/");
            let short = f.rsplit_once("/src/").map(|(_, r)| format!("src/{r}")).unwrap_or(f);
            format!("{short}:{}", l.line())
        });
        record_crash("panic", &msg, &frame.into_iter().collect::<Vec<_>>(), key);
        previous(info);
    }));
}

// ----------------------------------------------------------------- upload

pub fn released() -> bool {
    cfg!(not(debug_assertions)) && std::env::var_os("XXTPLUS_DEV").is_none()
}

pub fn upload_url() -> String {
    let over = std::env::var("XXTPLUS_TELEMETRY_URL").unwrap_or_default().trim().to_string();
    if over.eq_ignore_ascii_case("off") {
        return String::new();
    }
    let url = if !over.is_empty() {
        over
    } else if released() {
        TELEMETRY_URL.to_string()
    } else {
        String::new()
    };
    let Ok(u) = url::Url::parse(&url) else { return String::new() };
    let host = u.host_str().unwrap_or("");
    if u.scheme() == "https" || (u.scheme() == "http" && (host == "127.0.0.1" || host == "localhost")) {
        url
    } else {
        String::new()
    }
}

/// Trusts exactly the collector's own (self-signed) certificate: compares the presented
/// certificate byte for byte, then checks the handshake signatures with it.
#[derive(Debug)]
struct Pinned {
    der: Vec<u8>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.der.as_slice() {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer))
        }
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn pem_der(pem: &str) -> Vec<u8> {
    use base64::Engine;
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD.decode(body).unwrap_or_default()
}

/// POST to the pinned collector over rustls (ureq cannot pin a self-signed CA certificate).
fn post_pinned(url: &url::Url, body: &[u8]) -> Result<u16, String> {
    let host = url.host_str().ok_or("no host")?.to_string();
    let port = url.port_or_known_default().unwrap_or(443);
    let provider = crate::http::crypto_provider();
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned {
            der: pem_der(TELEMETRY_CERT),
            provider,
        }))
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let addr = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port))
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(UPLOAD_TIMEOUT)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(UPLOAD_TIMEOUT))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(UPLOAD_TIMEOUT))).ok();
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nUser-Agent: XueXiTong-Plus\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        url.path(),
        host,
        port,
        body.len()
    );
    tls.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    tls.write_all(body).map_err(|e| e.to_string())?;
    let mut resp = Vec::new();
    let _ = tls.read_to_end(&mut resp);
    let line = String::from_utf8_lossy(&resp);
    line.split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "no response".into())
}

fn post(url: &str, report: &Value) -> bool {
    let body = serde_json::to_vec(report).unwrap_or_default();
    if url == TELEMETRY_URL {
        return url::Url::parse(url)
            .ok()
            .and_then(|u| post_pinned(&u, &body).ok())
            .is_some_and(|s| (200..300).contains(&s));
    }
    let client = crate::http::Client::plain(Some(String::new()), true);
    let req = crate::http::Request::post(url)
        .header("Content-Type", "application/json")
        .header("User-Agent", "XueXiTong-Plus")
        .timeout_all(UPLOAD_TIMEOUT as f64);
    let mut req = req;
    req.body = Some(("application/json".into(), body));
    client.send(req).is_ok_and(|r| (200..300).contains(&r.status))
}

fn send_queue() {
    let url = upload_url();
    if url.is_empty() || !enabled() {
        return;
    }
    let file = queue_path(None, None);
    let Some(mut left) = std::fs::read(&file)
        .ok()
        .and_then(|r| serde_json::from_slice::<Vec<Value>>(&r).ok())
    else {
        return;
    };
    while !left.is_empty() && enabled() {
        if !post(&url, &left[0]) {
            break;
        }
        left.remove(0);
    }
    if !enabled() {
        return;
    }
    if left.is_empty() {
        let _ = std::fs::remove_file(&file);
    } else {
        write(&file, &Value::Array(left));
    }
}

/// Send what is waiting in a background thread; `wait` seconds to give it before returning.
pub fn flush(wait: f64) {
    if !enabled() || upload_url().is_empty() {
        return;
    }
    let mut slot = UPLOADING.lock();
    if slot.as_ref().is_none_or(|h| h.is_finished()) {
        *slot = std::thread::Builder::new().name("telemetry-upload".into()).spawn(send_queue).ok();
    }
    drop(slot);
    if wait > 0.0 {
        let end = Instant::now() + Duration::from_secs_f64(wait);
        while Instant::now() < end && UPLOADING.lock().as_ref().is_some_and(|h| !h.is_finished()) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub fn pending(f: Option<&Path>) -> usize {
    ["gui", "worker"]
        .iter()
        .map(|p| {
            std::fs::read(queue_path(f, Some(p)))
                .ok()
                .and_then(|r| serde_json::from_slice::<Vec<Value>>(&r).ok())
                .map(|v| v.len())
                .unwrap_or(0)
        })
        .sum()
}

// ----------------------------------------------------------------- what the user sees

pub fn summary(stats: Option<Map<String, Value>>) -> String {
    let stats = stats.unwrap_or_else(|| load(None));
    let counts = stats.get("counts").and_then(Value::as_object).cloned().unwrap_or_default();
    if counts.is_empty() {
        return String::new();
    }
    let g = |k: &str, d: &str| {
        stats
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(d)
            .to_string()
    };
    let mut lines = vec![
        "### 匿名使用统计".to_string(),
        String::new(),
        format!("- 版本：{}　系统：{}", g("version", "未知"), g("platform", "未知")),
        format!("- 统计时间：{} 至 {}", g("since", "?"), g("updated", "?")),
        String::new(),
        "| 项目 | 次数 |".into(),
        "| --- | ---: |".into(),
    ];
    let order: Vec<&str> = LABELS.iter().map(|(k, _)| *k).collect();
    let mut keys: Vec<&String> = counts.keys().collect();
    keys.sort_by_key(|k| (order.iter().position(|o| o == k).unwrap_or(order.len()), (*k).clone()));
    for k in keys {
        let label = LABELS.iter().find(|(key, _)| key == k).map(|(_, l)| *l).unwrap_or(k);
        lines.push(format!("| {} | {} |", label, crate::util::py_str(&counts[k])));
    }
    let done = counts.get("chapters.done").and_then(Value::as_i64).unwrap_or(0);
    let total = counts.get("chapters.total").and_then(Value::as_i64).unwrap_or(0);
    if total > 0 {
        lines.push(String::new());
        lines.push(format!("章节完成率：{}%", done * 100 / total));
    }
    lines.push(String::new());
    lines.push("（由学习通 PLUS 生成，只含计数，不含账号、课程、题目和日志。）".into());
    lines.join("\n")
}

pub fn feedback_url(text: &str, title: &str) -> String {
    let body = if text.chars().count() <= MAX_BODY {
        text.to_string()
    } else {
        format!("{}\n…（内容过长已截断）", text.chars().take(MAX_BODY).collect::<String>())
    };
    let q = |s: &str| {
        url::form_urlencoded::byte_serialize(s.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    };
    format!("https://github.com/{REPO}/issues/new?title={}&body={}", q(title), q(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_whitelisted_and_scrubbed() {
        assert!(ok_key("video.ok"));
        assert!(ok_key("cfg.hotfix_id"));
        assert!(!ok_key("高等数学"));
        assert!(!ok_key("video.OK"));
        let s = scrub_text("C:\\Users\\张三\\x.txt https://a.b/c 13800000000 王五 a@b.cn");
        assert!(!s.contains("张三") && !s.contains("13800000000") && !s.contains("https"), "{s}");
    }

    /// Ported from tests/test_v130_telemetry.py. One test: the counters are process-wide.
    #[test]
    fn queue_whitelist_crashes_and_switching_off() {
        // a release-mode test run would talk to the real collector: never from a test
        if !upload_url().is_empty() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("xxtplus-telemetry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = Some(dir.as_path());
        let queue = |d: Option<&Path>| -> Vec<Value> {
            std::fs::read(queue_path(d, Some("worker")))
                .ok()
                .and_then(|r| serde_json::from_slice(&r).ok())
                .unwrap_or_default()
        };

        configure(true, d, "worker");
        count("video.ok");
        count("高等数学"); // course names are never a key
        count("video.OK");
        save("run");
        let stats = load(d);
        assert_eq!(stats["counts"]["video.ok"], 1);
        assert_eq!(stats["counts"]["runs"], 1);
        assert!(stats["counts"].as_object().unwrap().keys().all(|k| ok_key(k)), "{stats:?}");
        let q = queue(d);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0]["counts"]["video.ok"], 1);
        // no address in a development build: nothing is sent, the report waits
        assert_eq!(pending(d), 1);

        // the queue is bounded
        for _ in 0..MAX_QUEUE + 10 {
            count("video.ok");
            save("run");
        }
        assert_eq!(pending(d), MAX_QUEUE);

        // crashes: type, scrubbed message, frames inside the program
        record_crash(
            "ValueError",
            r"C:\Users\张三\cookies.txt 13800000000 https://x.chaoxing.com/a?uid=1",
            &["src/scheduler.rs:120".into()],
            "worker.crash",
        );
        let crash = queue(d).last().unwrap()["crash"].clone();
        let msg = crash["message"].as_str().unwrap();
        assert!(
            !msg.contains("张三") && !msg.contains("13800000000") && !msg.contains("chaoxing.com"),
            "{msg}"
        );
        assert_eq!(crash["frames"], json!(["src/scheduler.rs:120"]));

        // clearing gives a new install id
        let id = install_id(d, true);
        clear(d);
        assert_ne!(install_id(d, true), id);

        // switched off: what was waiting is deleted and nothing new is written
        configure(false, d, "worker");
        assert_eq!(pending(d), 0);
        assert!(!path(d).exists());
        count("video.ok");
        save("run");
        record_crash("X", "y", &[], "worker.crash");
        assert_eq!(pending(d), 0);
        assert!(!path(d).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_cert_parses() {
        assert!(pem_der(TELEMETRY_CERT).len() > 300);
    }
}
