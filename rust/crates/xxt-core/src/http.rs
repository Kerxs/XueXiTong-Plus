//! HTTP for everything that talks to 学习通 and the answer services.
//!
//! [`Session`] mirrors the Python `SessionManager`: one shared cookie jar and connection pool,
//! browser headers, (connect 10 s, read 20 s) timeouts, and retries with backoff for connection
//! failures and 502/503/504 (GET only for statuses and read failures, like urllib3's Retry).

use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use ureq::http;

pub const CHROME_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/118.0.0.0 Safari/537.36";

pub fn browser_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".into(), CHROME_UA.into()),
        (
            "sec-ch-ua".into(),
            r#""Chromium";v="118", "Google Chrome";v="118", "Not=A?Brand";v="99""#.into(),
        ),
        ("sec-ch-ua-mobile".into(), "?0".into()),
        ("sec-ch-ua-platform".into(), r#""Windows""#.into()),
    ]
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// Connection-level failure (no network, refused, reset, timeout): wait for the network.
    #[error("网络错误: {0}")]
    Network(String),
    #[error("请求错误: {0}")]
    Other(String),
}

impl HttpError {
    pub fn is_network(&self) -> bool {
        matches!(self, HttpError::Network(_))
    }
    /// The encrypted connection failed (proxy, packet capture, antivirus HTTPS scanning, clock).
    pub fn is_tls(&self) -> bool {
        match self {
            HttpError::Other(m) | HttpError::Network(m) => {
                let l = m.to_lowercase();
                l.starts_with("tls:") || l.contains("rustls") || l.contains("certificate") || l.contains("handshake")
            }
        }
    }
    pub fn is_timeout(&self) -> bool {
        matches!(self, HttpError::Network(m) if m.contains("timeout") || m.contains("超时"))
    }
}

fn classify(e: ureq::Error) -> HttpError {
    match e {
        ureq::Error::Timeout(t) => HttpError::Network(format!("timeout ({t})")),
        ureq::Error::HostNotFound => HttpError::Network("host not found".into()),
        ureq::Error::ConnectionFailed => HttpError::Network("connection failed".into()),
        ureq::Error::Io(io) => HttpError::Network(format!("io: {io}")),
        ureq::Error::Protocol(p) => HttpError::Network(format!("protocol: {p}")),
        ureq::Error::Tls(t) => HttpError::Other(format!("tls: {t}")),
        other => HttpError::Other(other.to_string()),
    }
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(String::as_str)
    }
    pub fn ok(&self) -> bool {
        self.status == 200
    }
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Option<(String, Vec<u8>)>,
    pub timeout: Option<(Duration, Duration)>,
    pub no_redirects: bool,
    /// Retry connection failures / 502-504 (true for the 学习通 session).
    pub retry: Option<bool>,
}

impl Request {
    pub fn get(url: impl Into<String>) -> Self {
        Request {
            method: "GET".into(),
            url: url.into(),
            ..Default::default()
        }
    }
    pub fn post(url: impl Into<String>) -> Self {
        Request {
            method: "POST".into(),
            url: url.into(),
            ..Default::default()
        }
    }
    pub fn query<K: ToString, V: ToString>(mut self, k: K, v: V) -> Self {
        self.query.push((k.to_string(), v.to_string()));
        self
    }
    pub fn queries<K: ToString, V: ToString>(mut self, items: impl IntoIterator<Item = (K, V)>) -> Self {
        for (k, v) in items {
            self.query.push((k.to_string(), v.to_string()));
        }
        self
    }
    pub fn header<K: ToString, V: ToString>(mut self, k: K, v: V) -> Self {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(&k.to_string()));
        self.headers.push((k.to_string(), v.to_string()));
        self
    }
    pub fn headers(mut self, items: &[(String, String)]) -> Self {
        for (k, v) in items {
            self = self.header(k, v);
        }
        self
    }
    pub fn form<K: AsRef<str>, V: AsRef<str>>(mut self, items: impl IntoIterator<Item = (K, V)>) -> Self {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in items {
            ser.append_pair(k.as_ref(), v.as_ref());
        }
        self.body = Some(("application/x-www-form-urlencoded".into(), ser.finish().into_bytes()));
        self
    }
    pub fn json(mut self, v: &Value) -> Self {
        self.body = Some(("application/json".into(), serde_json::to_vec(v).unwrap_or_default()));
        self
    }
    pub fn timeout(mut self, connect: f64, read: f64) -> Self {
        self.timeout = Some((Duration::from_secs_f64(connect), Duration::from_secs_f64(read)));
        self
    }
    pub fn timeout_all(self, secs: f64) -> Self {
        self.timeout(secs, secs)
    }
    pub fn no_redirects(mut self) -> Self {
        self.no_redirects = true;
        self
    }
    pub fn no_retry(mut self) -> Self {
        self.retry = Some(false);
        self
    }

    pub fn full_url(&self) -> String {
        if self.query.is_empty() {
            return self.url.clone();
        }
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in &self.query {
            ser.append_pair(k, v);
        }
        let sep = if self.url.contains('?') { '&' } else { '?' };
        format!("{}{}{}", self.url, sep, ser.finish())
    }
}

#[derive(Clone, Default)]
pub struct ClientOptions {
    pub proxy: Option<String>,
    /// PEM certificates to trust instead of the public roots (pinned telemetry server).
    pub pinned_pem: Option<Vec<u8>>,
    pub verify: bool,
    pub default_headers: Vec<(String, String)>,
    pub timeout: Option<(Duration, Duration)>,
    pub retry: bool,
    pub count_stats: bool,
}

pub struct Client {
    agent: RwLock<ureq::Agent>,
    opts: ClientOptions,
}

/// A ureq agent configured like the client (for streaming downloads: update, video preview).
pub fn build_agent(opts: &ClientOptions) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    let mut tls = TlsConfig::builder().unversioned_rustls_crypto_provider(crypto_provider());
    if let Some(pem) = &opts.pinned_pem {
        let certs: Vec<_> = ureq::tls::parse_pem(pem)
            .filter_map(|p| match p {
                Ok(ureq::tls::PemItem::Certificate(c)) => Some(c),
                _ => None,
            })
            .collect();
        tls = tls.root_certs(RootCerts::new_with_certs(&certs));
    } else {
        tls = tls.root_certs(RootCerts::WebPki);
    }
    if !opts.verify && opts.pinned_pem.is_none() {
        tls = tls.disable_verification(true);
    }
    let proxy = match &opts.proxy {
        Some(p) if !p.is_empty() => ureq::Proxy::new(p).ok(),
        Some(_) => None,
        None => ureq::Proxy::try_from_env(),
    };
    let (connect, read) = opts.timeout.unwrap_or((Duration::from_secs(10), Duration::from_secs(20)));
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .tls_config(tls.build())
        .proxy(proxy)
        .timeout_connect(Some(connect))
        .timeout_recv_response(Some(read))
        .timeout_recv_body(Some(read))
        .max_redirects(10)
        .save_redirect_history(true)
        .user_agent(ureq::config::AutoHeaderValue::None)
        .build()
        .into()
}

/// ring (not aws-lc-rs): builds for Android without cmake / NASM.
pub fn crypto_provider() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
    static P: Lazy<std::sync::Arc<rustls::crypto::CryptoProvider>> = Lazy::new(|| {
        #[allow(deprecated)]
        let p = rustls::crypto::ring::default_provider();
        std::sync::Arc::new(p)
    });
    P.clone()
}

impl Client {
    pub fn new(opts: ClientOptions) -> Self {
        Client {
            agent: RwLock::new(build_agent(&opts)),
            opts,
        }
    }

    /// Plain client (like a bare `requests.post`): system proxy unless `proxy` says otherwise
    /// (Some("") = direct), no retries.
    pub fn plain(proxy: Option<String>, verify: bool) -> Self {
        Client::new(ClientOptions {
            proxy,
            verify,
            ..Default::default()
        })
    }

    /// Drop the pooled connections (they are dead after a network change); cookies stay.
    pub fn reset_connections(&self) {
        let mut agent = self.agent.write();
        let mut saved = Vec::new();
        let _ = agent.cookie_jar_lock().save_json(&mut saved);
        let fresh = build_agent(&self.opts);
        let _ = fresh.cookie_jar_lock().load_json(std::io::Cursor::new(saved));
        *agent = fresh;
    }

    pub fn send(&self, req: Request) -> Result<Response, HttpError> {
        let started = Instant::now();
        let result = self.send_inner(&req);
        if self.opts.count_stats {
            crate::telemetry::count("net.requests");
            crate::telemetry::timing("net.cx", started.elapsed().as_secs_f64());
            if let Err(e) = &result {
                if e.is_timeout() {
                    crate::telemetry::count("net.timeout");
                }
                crate::telemetry::count("net.fail");
            }
        }
        result
    }

    fn send_inner(&self, req: &Request) -> Result<Response, HttpError> {
        let retry = req.retry.unwrap_or(self.opts.retry);
        let idempotent = req.method == "GET" || req.method == "HEAD";
        let (mut connect_left, mut read_left, mut total_left) = (6, 3, 6);
        let mut errors = 0u32;
        loop {
            let result = self.once(req);
            let again = match &result {
                Ok(r) if retry && idempotent && [502, 503, 504].contains(&r.status) && total_left > 0 => true,
                Err(HttpError::Network(m)) if retry && total_left > 0 => {
                    let connect_phase =
                        m.contains("connection failed") || m.contains("host not found") || m.contains("Connect") || m.contains("refused");
                    if connect_phase && connect_left > 0 {
                        connect_left -= 1;
                        true
                    } else if idempotent && read_left > 0 {
                        read_left -= 1;
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !again {
                return result;
            }
            total_left -= 1;
            errors += 1;
            if errors > 1 {
                let wait = (2f64.powi(errors as i32 - 1)).min(120.0);
                std::thread::sleep(Duration::from_secs_f64(wait));
            }
        }
    }

    fn once(&self, req: &Request) -> Result<Response, HttpError> {
        let agent = self.agent.read().clone();
        let mut builder = http::Request::builder()
            .method(req.method.as_str())
            .uri(test_origin::rewrite(&req.full_url()));
        let mut names: Vec<String> = Vec::new();
        for (k, v) in &req.headers {
            names.push(k.to_lowercase());
            builder = builder.header(k.as_str(), v.as_str());
        }
        for (k, v) in &self.opts.default_headers {
            if !names.contains(&k.to_lowercase()) {
                builder = builder.header(k.as_str(), v.as_str());
            }
        }
        let body = match &req.body {
            Some((ct, data)) => {
                if !names.contains(&"content-type".to_string()) {
                    builder = builder.header("Content-Type", ct.as_str());
                }
                data.clone()
            }
            None => Vec::new(),
        };
        let request = builder.body(body).map_err(|e| HttpError::Other(e.to_string()))?;
        let mut conf = agent.configure_request(request);
        if req.no_redirects {
            conf = conf.max_redirects(0).max_redirects_will_error(false);
        }
        if let Some((c, r)) = req.timeout {
            conf = conf
                .timeout_connect(Some(c))
                .timeout_recv_response(Some(r))
                .timeout_recv_body(Some(r));
        }
        if req.method == "POST" && req.body.is_none() {
            conf = conf.allow_non_standard_methods(false);
        }
        let request = conf.build();
        let mut resp = agent.run(request).map_err(classify)?;
        let status = resp.status().as_u16();
        let url = {
            use ureq::ResponseExt;
            test_origin::restore(&resp.get_uri().to_string())
        };
        let mut headers = BTreeMap::new();
        for (k, v) in resp.headers() {
            let key = k.as_str().to_lowercase();
            let val = v.to_str().unwrap_or("").to_string();
            headers
                .entry(key)
                .and_modify(|e: &mut String| {
                    e.push_str(", ");
                    e.push_str(&val);
                })
                .or_insert(val);
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(classify)?;
        Ok(Response {
            status,
            url,
            headers,
            body,
        })
    }

    // ------------------------------------------------------------- cookies

    pub fn cookie(&self, name: &str) -> Option<String> {
        let agent = self.agent.read();
        let jar = agent.cookie_jar_lock();
        let v = jar.iter().find(|c| c.name() == name).map(|c| c.value().to_string());
        v
    }

    pub fn cookies(&self) -> Vec<(String, String)> {
        let agent = self.agent.read();
        let jar = agent.cookie_jar_lock();
        let mut out: Vec<(String, String)> = Vec::new();
        for c in jar.iter() {
            if let Some(slot) = out.iter_mut().find(|(n, _)| n == c.name()) {
                slot.1 = c.value().to_string();
            } else {
                out.push((c.name().to_string(), c.value().to_string()));
            }
        }
        out
    }

    /// Add cookies valid for every chaoxing.com host (like requests' domain-less cookies).
    pub fn set_cookies(&self, items: &[(String, String)]) {
        let agent = self.agent.read();
        let mut jar = agent.cookie_jar_lock();
        let uri: http::Uri = "https://mooc1.chaoxing.com/".parse().unwrap();
        for (k, v) in items {
            if k.is_empty() {
                continue;
            }
            let raw = format!("{k}={v}; Domain=chaoxing.com; Path=/");
            if let Ok(c) = ureq::Cookie::parse(raw, &uri) {
                let _ = jar.insert(c, &uri);
            }
        }
    }

    pub fn clear_cookies(&self) {
        let agent = self.agent.read();
        agent.cookie_jar_lock().clear();
    }
}

// --------------------------------------------------------------------- the 学习通 session

static SESSION: Lazy<RwLock<std::sync::Arc<Client>>> = Lazy::new(|| RwLock::new(std::sync::Arc::new(new_session())));

fn new_session() -> Client {
    Client::new(ClientOptions {
        proxy: None,
        pinned_pem: None,
        verify: true,
        default_headers: browser_headers(),
        timeout: Some((Duration::from_secs(10), Duration::from_secs(20))),
        retry: true,
        count_stats: true,
    })
}

/// The shared 学习通 session (cookies loaded from cookies.txt by `cookies::load_into_session`).
pub fn session() -> std::sync::Arc<Client> {
    SESSION.read().clone()
}

/// A new session for a new run (tests, the phone's second run in the same process).
pub fn reset_session() {
    *SESSION.write() = std::sync::Arc::new(new_session());
}

pub fn reset_connections() {
    session().reset_connections();
}

/// "https://host/path" with query dropped and long numeric / hex segments masked (for logs).
pub fn safe_url(raw: &str) -> String {
    let Ok(u) = url::Url::parse(raw) else {
        return "(地址无法解析)".into();
    };
    let re = regex::Regex::new(r"^(?:\d{5,}|[0-9a-fA-F]{16,})$").unwrap();
    let path: Vec<String> = u
        .path()
        .split('/')
        .map(|s| if re.is_match(s) { "*".to_string() } else { s.to_string() })
        .collect();
    let host = u.host_str().unwrap_or("");
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    format!("{}://{}{}{}", u.scheme(), host, port, path.join("/"))
}

pub fn timestamp_ms() -> String {
    format!("{}", chrono::Utc::now().timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_url_masks_ids() {
        assert_eq!(
            safe_url("https://mooc1.chaoxing.com/mooc-ans/multimedia/log/a/123456789/0123456789abcdef0123?enc=x"),
            "https://mooc1.chaoxing.com/mooc-ans/multimedia/log/a/*/*"
        );
    }

    #[test]
    fn query_encoding() {
        let r = Request::get("https://a/b").query("x", "1 2").query("y", "中");
        assert_eq!(r.full_url(), "https://a/b?x=1+2&y=%E4%B8%AD");
    }
}

/// Tests only: send every `https://<host>.chaoxing.com/…` / `cldisk.com` request to a local mock
/// server as `http://127.0.0.1:<port>/<host>/…` (and report the response URL the original way).
#[doc(hidden)]
pub mod test_origin {
    use parking_lot::RwLock;

    static ORIGIN: RwLock<Option<String>> = RwLock::new(None);

    /// `Some("http://127.0.0.1:<port>")` or None. Only loopback addresses are accepted.
    pub fn set(origin: Option<&str>) {
        *ORIGIN.write() = origin
            .filter(|o| o.starts_with("http://127.0.0.1:"))
            .map(|o| o.trim_end_matches('/').to_string());
    }

    fn ours(host: &str) -> bool {
        host == "chaoxing.com" || host.ends_with(".chaoxing.com") || host.ends_with(".cldisk.com")
    }

    pub fn rewrite(url: &str) -> String {
        let Some(origin) = ORIGIN.read().clone() else {
            return url.to_string();
        };
        let Some(rest) = url.strip_prefix("https://") else {
            return url.to_string();
        };
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if !ours(host) {
            return url.to_string();
        }
        format!("{origin}/{host}{}", if path.is_empty() { "/" } else { path })
    }

    pub fn restore(url: &str) -> String {
        let Some(origin) = ORIGIN.read().clone() else {
            return url.to_string();
        };
        match url.strip_prefix(&format!("{origin}/")) {
            Some(rest) => format!("https://{rest}"),
            None => url.to_string(),
        }
    }
}
