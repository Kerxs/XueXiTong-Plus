//! Tests only: a tiny local HTTP server with a routing closure, shared by the module tests that
//! need 学习通, a model service or the statistics collector to answer (ported Python tests used
//! mocks for the same purpose).
//!
//! `http::test_origin` and a few other switches are process-wide, so tests that point 学习通's
//! addresses at a server hold [`lock`] for their whole run.

use parking_lot::{Mutex, MutexGuard};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;

/// One received request.
// `method` / `body` are for the scenario tests still being ported (POST forms).
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Hit {
    pub method: String,
    /// Path and query as sent (with test_origin: `/<host>/<path>?<query>`).
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Hit {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    #[allow(dead_code)]
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// A response: status, extra headers, body.
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Reply {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self::new(200, body)
    }
    pub fn json(v: &serde_json::Value) -> Self {
        Self::ok(v.to_string()).header("Content-Type", "application/json")
    }
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }
}

type Handler = dyn Fn(&Hit) -> Reply + Send + Sync;

pub struct Server {
    pub origin: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Server {
    /// Start answering on a free loopback port; every request is answered by `handler`.
    pub fn start(handler: impl Fn(&Hit) -> Reply + Send + Sync + 'static) -> Server {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let origin = format!("http://{}", listener.local_addr().expect("addr"));
        let hits = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, handler) = (log.clone(), handler.clone());
                std::thread::spawn(move || serve(stream, &log, &*handler));
            }
        });
        Server { origin, hits }
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.hits.lock().clone()
    }

    /// Requests whose path contains `part`.
    pub fn hits_to(&self, part: &str) -> Vec<Hit> {
        self.hits().into_iter().filter(|h| h.path.contains(part)).collect()
    }
}

fn serve(stream: std::net::TcpStream, log: &Mutex<Vec<Hit>>, handler: &Handler) {
    let mut r = BufReader::new(stream);
    loop {
        let mut first = String::new();
        if r.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = first.split_whitespace();
        let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
            return;
        };
        let (method, path) = (method.to_string(), path.to_string());
        let mut headers = Vec::new();
        let mut len = 0usize;
        let mut close = false;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                let (k, v) = (k.trim().to_string(), v.trim().to_string());
                if k.eq_ignore_ascii_case("content-length") {
                    len = v.parse().unwrap_or(0);
                }
                if k.eq_ignore_ascii_case("connection") && v.eq_ignore_ascii_case("close") {
                    close = true;
                }
                headers.push((k, v));
            }
        }
        let mut body = vec![0; len];
        if r.read_exact(&mut body).is_err() {
            return;
        }
        let hit = Hit {
            method,
            path,
            headers,
            body,
        };
        log.lock().push(hit.clone());
        let reply = handler(&hit);
        let mut out = format!(
            "HTTP/1.1 {} X\r\nContent-Length: {}\r\n{}",
            reply.status,
            reply.body.len(),
            if close { "Connection: close\r\n" } else { "" }
        );
        for (k, v) in &reply.headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str("\r\n");
        let s = r.get_mut();
        if s.write_all(out.as_bytes()).and_then(|_| s.write_all(&reply.body)).is_err() || close {
            return;
        }
    }
}

static LOCK: Mutex<()> = Mutex::new(());

/// Held by tests that change process-wide switches (test_origin, data dir, network check…).
pub fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock()
}

/// Point 学习通's addresses at `server` until the guard is dropped.
pub struct Origin;

impl Origin {
    pub fn set(server: &Server) -> Origin {
        crate::http::test_origin::set(Some(&server.origin));
        crate::http::reset_session();
        Origin
    }
}

impl Drop for Origin {
    fn drop(&mut self) {
        crate::http::test_origin::set(None);
        crate::http::reset_session();
    }
}

/// The query value of `key` in a request path.
pub fn query(path: &str, key: &str) -> Option<String> {
    let q = path.split_once('?')?.1;
    url::form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}
