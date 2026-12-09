//! AI service providers (ui/cloudmodels.py): built-in companies, the user's 自定义服务商,
//! model lists and the 测试一下 check. Data in `resource/providers.json`.

use crate::http::{Client, Request};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

pub static DATA: Lazy<Value> = Lazy::new(|| serde_json::from_str(include_str!("../resource/providers.json")).expect("providers.json"));

pub const CUSTOM_KEY: &str = "tiku.custom_providers";
pub const MAX_CUSTOM: usize = 20;
pub const MAX_NAME: usize = 24;
pub const LOCAL_NAME: &str = "本机模型服务";
pub const LAN_NAME: &str = "局域网模型服务";

pub fn providers() -> &'static [Value] {
    DATA["providers"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub fn regions() -> &'static [Value] {
    DATA["regions"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// What the UIs need (no host lists).
pub fn public_providers() -> Vec<Value> {
    providers()
        .iter()
        .map(|p| json!({"id": p["id"], "name": p["name"], "region": p["region"], "endpoint": p["endpoint"], "console": p["console"]}))
        .collect()
}

pub fn normalize_endpoint(e: &str) -> String {
    e.trim().trim_end_matches('/').to_string()
}

fn host(endpoint: &str) -> String {
    url::Url::parse(endpoint.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default()
}

fn is_http(e: &str) -> bool {
    let l = e.to_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

pub fn is_local(endpoint: &str) -> bool {
    crate::aichat::is_local(endpoint)
}

/// No API key needed and no proxy: this computer or the home network.
fn nearby(endpoint: &str) -> bool {
    is_local(endpoint) || crate::aichat::is_lan(endpoint)
}

fn known(endpoint: &str) -> Option<&'static Value> {
    let h = host(endpoint);
    if h.is_empty() {
        return None;
    }
    providers().iter().find(|p| {
        p["hosts"]
            .as_array()
            .is_some_and(|hs| hs.iter().filter_map(Value::as_str).any(|x| h == x || h.ends_with(&format!(".{x}"))))
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Custom {
    pub name: String,
    pub endpoint: String,
}

/// The saved custom providers; anything malformed is dropped.
pub fn parse_custom(text: &str) -> Vec<Custom> {
    let items: Vec<Value> = if text.trim().is_empty() {
        vec![]
    } else {
        serde_json::from_str(text).unwrap_or_default()
    };
    let mut out: Vec<Custom> = Vec::new();
    for it in items {
        let name: String = it["name"].as_str().unwrap_or("").trim().chars().take(MAX_NAME).collect();
        let endpoint = normalize_endpoint(it["endpoint"].as_str().unwrap_or(""));
        if name.is_empty() || !is_http(&endpoint) || out.iter().any(|c| c.endpoint == endpoint) {
            continue;
        }
        out.push(Custom { name, endpoint });
    }
    out.truncate(MAX_CUSTOM);
    out
}

pub fn dump_custom(items: &[Custom]) -> String {
    if items.is_empty() {
        return String::new();
    }
    Value::Array(items.iter().map(|c| json!({"name": c.name, "endpoint": c.endpoint})).collect()).to_string()
}

/// Why this custom provider cannot be saved ("" = fine). `phone`: https, or http on the LAN only.
pub fn custom_problem(name: &str, endpoint: &str, existing: &str, phone: bool) -> String {
    let (name, endpoint) = (name.trim(), normalize_endpoint(endpoint));
    let saved = parse_custom(existing);
    let lower = endpoint.to_lowercase();
    if name.is_empty() {
        return "请填写名称".into();
    }
    if name.chars().count() > MAX_NAME {
        return format!("名称最多 {MAX_NAME} 个字");
    }
    if endpoint.is_empty() {
        return "请填写接口地址".into();
    }
    if !is_http(&endpoint) || host(&endpoint).is_empty() {
        return "接口地址要以 http:// 或 https:// 开头".into();
    }
    if lower.ends_with("/chat/completions") {
        return "接口地址不要带 /chat/completions，填到 /v1 即可".into();
    }
    if phone && is_local(&endpoint) {
        return "手机上的 127.0.0.1 是手机自己，请填写运行模型的电脑的局域网地址（例如 192.168.1.5）".into();
    }
    if phone && lower.starts_with("http://") && !crate::aichat::is_lan(&endpoint) {
        return "请使用 https:// 地址，API Key 不能明文传输（局域网地址除外）".into();
    }
    for c in &saved {
        if c.endpoint == endpoint {
            return format!("这个地址已经保存为“{}”", c.name);
        }
        if c.name == name {
            return "已有同名的自定义服务".into();
        }
    }
    if saved.len() >= MAX_CUSTOM {
        return format!("最多保存 {MAX_CUSTOM} 个自定义服务");
    }
    String::new()
}

pub fn add_custom(existing: &str, name: &str, endpoint: &str) -> Vec<Custom> {
    let mut v: Vec<Value> = parse_custom(existing)
        .iter()
        .map(|c| json!({"name": c.name, "endpoint": c.endpoint}))
        .collect();
    v.push(json!({"name": name, "endpoint": endpoint}));
    parse_custom(&Value::Array(v).to_string())
}

pub fn remove_custom(existing: &str, endpoint: &str) -> Vec<Custom> {
    let e = normalize_endpoint(endpoint);
    parse_custom(existing).into_iter().filter(|c| c.endpoint != e).collect()
}

/// A built-in provider's address, or one of the user's saved custom providers.
pub fn is_listed(endpoint: &str, custom: &str) -> bool {
    let e = normalize_endpoint(endpoint);
    providers().iter().any(|p| p["endpoint"].as_str() == Some(e.as_str())) || parse_custom(custom).iter().any(|c| c.endpoint == e)
}

/// Provider name for an address: a saved custom name, a known company, 本机 / 局域网, or "".
pub fn identify(endpoint: &str, custom: &str) -> String {
    let e = normalize_endpoint(endpoint);
    if host(&e).is_empty() {
        return String::new();
    }
    if let Some(c) = parse_custom(custom).into_iter().find(|c| c.endpoint == e) {
        return c.name;
    }
    if is_local(&e) {
        return LOCAL_NAME.into();
    }
    if crate::aichat::is_lan(&e) {
        return LAN_NAME.into();
    }
    known(&e).and_then(|p| p["name"].as_str()).unwrap_or("").to_string()
}

pub fn console_url(endpoint: &str) -> String {
    known(endpoint).and_then(|p| p["console"].as_str()).unwrap_or("").to_string()
}

fn client_for(base: &str, proxy: &str) -> Client {
    let direct = nearby(base) || proxy.trim().is_empty();
    Client::plain(if direct { None } else { Some(proxy.trim().to_string()) }, true)
}

/// Model ids the key can use: GET <endpoint>/models. Err(sentence) on failure.
pub fn list_models(endpoint: &str, key: &str, proxy: &str, timeout: f64) -> Result<Vec<String>, String> {
    #[cfg(feature = "promo")]
    if crate::promo::active() {
        return Ok(crate::promo::models());
    }
    let base = normalize_endpoint(endpoint);
    if !is_http(&base) {
        return Err("请先填写以 http:// 或 https:// 开头的接口地址".into());
    }
    if key.trim().is_empty() && !nearby(&base) {
        return Err("请先填写 API Key".into());
    }
    let mut req = Request::get(format!("{base}/models"))
        .header("Accept", "application/json")
        .header("User-Agent", "XueXiTong-Plus")
        .timeout_all(timeout)
        .no_retry();
    if !key.trim().is_empty() {
        req = req.header("Authorization", format!("Bearer {}", key.trim()));
        if host(&base) == "api.anthropic.com" {
            req = req.header("x-api-key", key.trim()).header("anthropic-version", "2023-06-01");
        }
    }
    let r = client_for(&base, proxy).send(req).map_err(|e| format!("连不上 {base}：{e}"))?;
    match r.status {
        200..=299 => {}
        401 | 403 => return Err(format!("API Key 不正确或没有权限（{}）", r.status)),
        404 => return Err("这个服务不提供模型列表，请手动填写模型名称（地址通常以 /v1 结尾）".into()),
        s => return Err(format!("获取模型列表失败（HTTP {s}）")),
    }
    let data: Value = serde_json::from_slice(&r.body).map_err(|_| "返回内容不是模型列表，请检查接口地址".to_string())?;
    let items = data["data"]
        .as_array()
        .or_else(|| data["models"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for it in items {
        let mut name = it["id"].as_str().or_else(|| it["name"].as_str()).unwrap_or("").trim().to_string();
        if let Some(rest) = name.strip_prefix("models/") {
            name = rest.to_string();
        }
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() {
        return Err("服务没有返回任何模型，请手动填写模型名称".into());
    }
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names)
}

static NOT_CHAT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"(?i)(embed|rerank|tts|asr|whisper|speech|audio|voice|transcri|moderation|dall-?e|image-gen|",
        r"text-to-image|t2i|i2v|t2v|wanx|cogview|cogvideo|flux|stable-diffusion|sdxl|kolors|video-gen|",
        r"^gpt-image|^sora|^veo|imagen|paraformer|cosyvoice|sambert|bge-|m3e|gte-)"
    ))
    .unwrap()
});

/// (the models that can answer questions, how many were left out).
pub fn chat_models(models: &[String]) -> (Vec<String>, usize) {
    let keep: Vec<String> = models.iter().filter(|m| !NOT_CHAT.is_match(m)).cloned().collect();
    let left = models.len() - keep.len();
    (keep, left)
}

/// Ask the model one tiny question. "" when it answered, else why not (one sentence).
pub fn test_chat(endpoint: &str, key: &str, model: &str, proxy: &str, timeout: f64) -> String {
    #[cfg(feature = "promo")]
    if crate::promo::active() {
        crate::stop::sleep(1.1);
        return String::new();
    }
    let base = normalize_endpoint(endpoint);
    if !is_http(&base) {
        return "请先选择服务商".into();
    }
    if model.trim().is_empty() {
        return "请先选择或填写模型".into();
    }
    if key.trim().is_empty() && !nearby(&base) {
        return "请先填写 API Key".into();
    }
    let body = json!({"model": model.trim(), "max_tokens": 16, "messages": [{"role": "user", "content": "1+1=? 只回答数字"}]});
    let k = if key.trim().is_empty() { "no-key" } else { key.trim() };
    let req = Request::post(format!("{base}/chat/completions"))
        .json(&body)
        .header("Accept", "application/json")
        .header("User-Agent", "XueXiTong-Plus")
        .header("Authorization", format!("Bearer {k}"))
        .timeout_all(timeout)
        .no_retry();
    let r = match client_for(&base, proxy).send(req) {
        Ok(r) => r,
        Err(e) => return format!("连不上 {base}：{e}"),
    };
    if r.status >= 300 {
        let detail = serde_json::from_slice::<Value>(&r.body)
            .ok()
            .and_then(|p| {
                let e = &p["error"];
                e["message"]
                    .as_str()
                    .or_else(|| e.as_str())
                    .or_else(|| p["message"].as_str())
                    .map(str::to_string)
            })
            .map(|m| m.chars().take(120).collect::<String>())
            .unwrap_or_default();
        let reason = match r.status {
            400 => "请求被拒绝（400），模型名称可能不对".to_string(),
            401 => "API Key 不正确或已失效（401）".into(),
            402 => "账户余额不足（402）".into(),
            403 => "没有权限使用这个模型（403）".into(),
            404 => "找不到这个模型或接口（404），检查模型名称".into(),
            429 => "请求太频繁或额度用完了（429）".into(),
            s => format!("服务出错（HTTP {s}）"),
        };
        return if detail.is_empty() {
            reason
        } else {
            format!("{reason}：{detail}")
        };
    }
    match serde_json::from_slice::<Value>(&r.body) {
        Ok(v) if v["choices"].as_array().is_some_and(|a| !a.is_empty()) => String::new(),
        Ok(_) => "服务没有返回回答，检查模型名称".into(),
        Err(_) => "返回内容看不懂，检查服务商是否选对".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_have_console_and_identify() {
        assert!(providers().len() >= 18);
        assert!(providers()
            .iter()
            .all(|p| p["console"].as_str().is_some_and(|c| c.starts_with("https://"))));
        assert_eq!(identify("https://api.deepseek.com/v1/", ""), "DeepSeek");
        assert_eq!(identify("http://127.0.0.1:8080/v1", ""), LOCAL_NAME);
        assert_eq!(identify("http://192.168.1.9:11434/v1", ""), LAN_NAME);
        assert!(is_listed("https://api.deepseek.com/v1", ""));
    }

    #[test]
    fn custom_rules() {
        let saved = dump_custom(&add_custom("", "中转", "https://relay.example.com/v1/"));
        assert_eq!(
            parse_custom(&saved),
            vec![Custom {
                name: "中转".into(),
                endpoint: "https://relay.example.com/v1".into()
            }]
        );
        assert!(custom_problem("中转", "https://x.example.com/v1", &saved, false).contains("同名"));
        assert!(custom_problem("a", "https://relay.example.com/v1", &saved, false).contains("已经保存"));
        assert!(custom_problem("lan", "http://192.168.1.5:8080/v1", "", true).is_empty());
        assert!(!custom_problem("pub", "http://example.com/v1", "", true).is_empty());
        assert!(!custom_problem("me", "http://127.0.0.1:8080/v1", "", true).is_empty());
        assert!(remove_custom(&saved, "https://relay.example.com/v1").is_empty());
    }

    #[test]
    fn chat_filter() {
        let (keep, left) = chat_models(&["qwen3-text-embedding".into(), "deepseek-chat".into(), "cosyvoice-v2".into()]);
        assert_eq!(keep, vec!["deepseek-chat"]);
        assert_eq!(left, 2);
    }
}
