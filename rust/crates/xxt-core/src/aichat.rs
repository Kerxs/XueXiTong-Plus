//! A small OpenAI-compatible chat client (what the Python code used the `openai` package for):
//! POST {endpoint}/chat/completions, 120 s timeout, 2 retries with backoff on connection errors,
//! 408 / 409 / 429 / 5xx — the same policy as the official SDK.

use crate::http::{Client, ClientOptions, Request};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum AiErrorKind {
    NoKey,
    Auth,
    Permission,
    NotFound,
    RateLimit,
    BadRequest,
    Status(u16),
    Timeout,
    Connection,
    Parse,
}

#[derive(Debug, Clone)]
pub struct AiError {
    pub kind: AiErrorKind,
    pub message: String,
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl AiError {
    pub fn status(&self) -> Option<u16> {
        Some(match self.kind {
            AiErrorKind::Auth => 401,
            AiErrorKind::Permission => 403,
            AiErrorKind::NotFound => 404,
            AiErrorKind::RateLimit => 429,
            AiErrorKind::BadRequest => 400,
            AiErrorKind::Status(s) => s,
            _ => return None,
        })
    }
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            AiErrorKind::NoKey => "ValueError",
            AiErrorKind::Auth => "AuthenticationError",
            AiErrorKind::Permission => "PermissionDeniedError",
            AiErrorKind::NotFound => "NotFoundError",
            AiErrorKind::RateLimit => "RateLimitError",
            AiErrorKind::BadRequest => "BadRequestError",
            AiErrorKind::Status(s) if s >= 500 => "InternalServerError",
            AiErrorKind::Status(_) => "APIStatusError",
            AiErrorKind::Timeout => "APITimeoutError",
            AiErrorKind::Connection => "APIConnectionError",
            AiErrorKind::Parse => "ValueError",
        }
    }
}

pub fn is_local(endpoint: &str) -> bool {
    let host = url::Url::parse(endpoint.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// 192.168.x / 10.x / 172.16–31.x (models on another computer of the home network).
pub fn is_lan(endpoint: &str) -> bool {
    let Some(host) = url::Url::parse(endpoint.trim()).ok().and_then(|u| u.host_str().map(str::to_string)) else {
        return false;
    };
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else { return false };
    let o = ip.octets();
    o[0] == 10 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..=31).contains(&o[1]))
}

pub struct ChatClient {
    pub endpoint: String,
    key: String,
    client: Client,
    pub max_retries: u32,
}

pub struct Completion {
    pub content: String,
    pub reasoning: String,
    pub raw: Value,
}

impl ChatClient {
    /// Like `_make_client`: a model server on this machine needs no key and is reached directly.
    pub fn new(endpoint: &str, key: &str, proxy: &str, timeout: f64) -> Result<Self, AiError> {
        let local = is_local(endpoint) || is_lan(endpoint);
        let mut key = key.trim().to_string();
        if key.is_empty() {
            if !local {
                return Err(AiError {
                    kind: AiErrorKind::NoKey,
                    message: "未填写 API Key（设置 → 高级选项 → 答题来源）".into(),
                });
            }
            key = "no-key".into();
        }
        let proxy = if local || proxy.trim().is_empty() {
            Some(String::new())
        } else {
            Some(proxy.trim().to_string())
        };
        let client = Client::new(ClientOptions {
            proxy,
            verify: true,
            timeout: Some((Duration::from_secs_f64(timeout.min(30.0)), Duration::from_secs_f64(timeout))),
            ..Default::default()
        });
        Ok(ChatClient {
            endpoint: endpoint.trim().trim_end_matches('/').to_string(),
            key,
            client,
            max_retries: 2,
        })
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, AiError> {
        let url = format!("{}{}", self.endpoint, path);
        let mut attempt = 0;
        loop {
            let req = Request::post(&url)
                .header("Authorization", format!("Bearer {}", self.key))
                .header("Accept", "application/json")
                .json(body)
                .no_retry();
            let result = self.client.send(req);
            let err = match result {
                Ok(r) if r.status < 300 => {
                    return r.json().ok_or_else(|| AiError {
                        kind: AiErrorKind::Parse,
                        message: format!("返回的不是 JSON: {}", short(&r.text())),
                    });
                }
                Ok(r) => {
                    let msg = error_message(r.status, &r.text());
                    let kind = match r.status {
                        400 => AiErrorKind::BadRequest,
                        401 => AiErrorKind::Auth,
                        403 => AiErrorKind::Permission,
                        404 => AiErrorKind::NotFound,
                        429 => AiErrorKind::RateLimit,
                        s => AiErrorKind::Status(s),
                    };
                    let retry_after = r.header("retry-after").and_then(|v| v.trim().parse::<f64>().ok());
                    (AiError { kind, message: msg }, retry_after)
                }
                Err(e) if e.is_timeout() => (
                    AiError {
                        kind: AiErrorKind::Timeout,
                        message: "Request timed out.".into(),
                    },
                    None,
                ),
                Err(e) => (
                    AiError {
                        kind: AiErrorKind::Connection,
                        message: format!("Connection error. ({e})"),
                    },
                    None,
                ),
            };
            let (e, retry_after) = err;
            let retryable = matches!(e.kind, AiErrorKind::Timeout | AiErrorKind::Connection | AiErrorKind::RateLimit)
                || matches!(e.kind, AiErrorKind::Status(s) if s >= 500 || s == 408 || s == 409);
            if !retryable || attempt >= self.max_retries {
                return Err(e);
            }
            let backoff = (0.5 * 2f64.powi(attempt as i32)).min(8.0) * (1.0 - 0.25 * crate::util::rand_f64(0.0, 1.0));
            let wait = retry_after.filter(|s| (0.0..=60.0).contains(s)).unwrap_or(backoff);
            if !crate::stop::sleep(wait) {
                return Err(e);
            }
            attempt += 1;
        }
    }

    pub fn chat(&self, model: &str, messages: Value, extra: Option<Value>) -> Result<Completion, AiError> {
        let mut body = json!({"model": model, "messages": messages});
        if let Some(Value::Object(extra)) = extra {
            for (k, v) in extra {
                body[k] = v;
            }
        }
        let raw = self.post("/chat/completions", &body)?;
        let msg = &raw["choices"][0]["message"];
        let content = content_text(&msg["content"]);
        let reasoning = msg["reasoning_content"].as_str().unwrap_or("").to_string();
        Ok(Completion { content, reasoning, raw })
    }

    pub fn models(&self) -> Result<Vec<String>, AiError> {
        let url = format!("{}/models", self.endpoint);
        let req = Request::get(url).header("Authorization", format!("Bearer {}", self.key)).no_retry();
        match self.client.send(req) {
            Ok(r) if r.status < 300 => {
                let v = r.json().unwrap_or(Value::Null);
                let list = v["data"].as_array().or_else(|| v["models"].as_array()).cloned().unwrap_or_default();
                Ok(list
                    .iter()
                    .filter_map(|m| {
                        m["id"]
                            .as_str()
                            .or_else(|| m["name"].as_str())
                            .or_else(|| m.as_str())
                            .map(str::to_string)
                    })
                    .collect())
            }
            Ok(r) => Err(AiError {
                kind: match r.status {
                    401 => AiErrorKind::Auth,
                    403 => AiErrorKind::Permission,
                    404 => AiErrorKind::NotFound,
                    429 => AiErrorKind::RateLimit,
                    s => AiErrorKind::Status(s),
                },
                message: error_message(r.status, &r.text()),
            }),
            Err(e) if e.is_timeout() => Err(AiError {
                kind: AiErrorKind::Timeout,
                message: "Request timed out.".into(),
            }),
            Err(e) => Err(AiError {
                kind: AiErrorKind::Connection,
                message: format!("Connection error. ({e})"),
            }),
        }
    }
}

fn content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(""),
        _ => String::new(),
    }
}

fn short(s: &str) -> String {
    s.chars().take(300).collect()
}

/// "Error code: 401 - {...}" like the SDK's message, so the existing log wording stays.
fn error_message(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .map(|v| v.to_string())
        .unwrap_or_else(|| short(body));
    format!("Error code: {status} - {detail}")
}
