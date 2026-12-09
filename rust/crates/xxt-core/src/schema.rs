//! Settings form shared by the desktop and the phone (ui/advanced.py): groups of fields, each one
//! `[section] key` of config.ini with a control type, label, hint, default and `show` condition.
//! The data is `resource/schema.json` (rust/tools/gen_schema.py); values travel as strings.

use crate::config::Ini;
use once_cell::sync::Lazy;
use serde_json::Value;
use std::collections::BTreeMap;

pub static SCHEMA: Lazy<Value> = Lazy::new(|| serde_json::from_str(include_str!("../resource/schema.json")).expect("schema.json"));

const PLACEHOLDERS: [&str; 2] = ["xxx", "xxxxxx"];

pub type Values = BTreeMap<String, String>;

#[derive(Debug, Clone)]
pub struct Field {
    pub id: String,
    pub section: String,
    pub key: String,
    pub kind: String,
    pub label: String,
    pub hint: String,
    pub default: String,
    pub raw: Value,
}

pub fn groups() -> &'static [Value] {
    SCHEMA["groups"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn display_only(kind: &str) -> bool {
    SCHEMA["display_only"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(kind)))
}

fn field(v: &Value) -> Field {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Field {
        id: s("id"),
        section: s("section"),
        key: s("key"),
        kind: s("type"),
        label: s("label"),
        hint: s("hint"),
        default: s("default"),
        raw: v.clone(),
    }
}

/// Every field that stores a value (display-only rows left out).
pub fn fields() -> Vec<Field> {
    groups()
        .iter()
        .flat_map(|g| g["fields"].as_array().cloned().unwrap_or_default())
        .map(|f| field(&f))
        .filter(|f| !display_only(&f.kind))
        .collect()
}

pub fn read_values(ini: &Ini) -> Values {
    fields()
        .into_iter()
        .map(|f| {
            let raw = ini
                .get(&f.section, &f.key)
                .map(|v| v.trim().to_string())
                .unwrap_or_else(|| f.default.clone());
            let v = if PLACEHOLDERS.contains(&raw.to_lowercase().as_str()) {
                String::new()
            } else {
                raw
            };
            (f.id, v)
        })
        .collect()
}

/// Store values; keys missing from the file are only added when they differ from the default.
pub fn write_values(ini: &mut Ini, values: &Values) {
    for f in fields() {
        let value = values.get(&f.id).map(|v| v.trim().to_string()).unwrap_or_else(|| f.default.clone());
        if !ini.has_section(&f.section) {
            ini.add_section(&f.section);
        }
        if ini.has_option(&f.section, &f.key) || value != f.default {
            ini.set(&f.section, &f.key, &value);
        }
    }
}

/// The UI hands over bools / numbers / lists: store them the way config.ini spells them.
pub fn normalize(value: &Value) -> String {
    match value {
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Array(a) => a
            .iter()
            .map(crate::util::py_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(","),
        Value::Number(n) if n.is_f64() => fmt_g(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Python's "{:g}" for the values a settings control produces.
fn fmt_g(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{f:.0}")
    } else {
        let s = format!("{f:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// ------------------------------------------------------------------ show conditions

fn split(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

fn truthy(v: &str) -> bool {
    matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

/// Whether a field's `show` condition holds for these values.
pub fn shown(show: &Value, values: &Values) -> bool {
    match show {
        Value::Array(all) => all.iter().all(|c| shown(c, values)),
        Value::Object(c) => {
            let key = c.get("key").and_then(Value::as_str).unwrap_or("");
            let v = values.get(key).cloned().unwrap_or_default();
            if let Some(has) = c.get("has") {
                let picked = split(&v);
                let want: Vec<String> = match has {
                    Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                    other => vec![crate::util::py_str(other)],
                };
                return want.iter().any(|w| picked.contains(w));
            }
            if let Some(eq) = c.get("eq") {
                return v == crate::util::py_str(eq);
            }
            if let Some(ne) = c.get("ne") {
                return v != crate::util::py_str(ne);
            }
            if let Some(on) = c.get("on") {
                return truthy(&v) == on.as_bool().unwrap_or(true);
            }
            if c.contains_key("unlisted") {
                let custom = values.get(crate::cloudmodels::CUSTOM_KEY).map(String::as_str).unwrap_or("");
                return !crate::cloudmodels::is_listed(&v, custom);
            }
            true
        }
        _ => true,
    }
}

// ------------------------------------------------------------------ answer modes

fn kind_of(p: &str) -> &'static str {
    let options = groups()
        .iter()
        .flat_map(|g| g["fields"].as_array().cloned().unwrap_or_default())
        .find(|f| f["id"] == "tiku.provider")
        .and_then(|f| f["options"].as_array().cloned())
        .unwrap_or_default();
    match options.iter().find(|o| o["value"] == p).and_then(|o| o["kind"].as_str()) {
        Some("ai") => "ai",
        _ => "tiku",
    }
}

pub fn answer_mode(provider: &str) -> &'static str {
    let kinds: Vec<&str> = split(provider).iter().map(|p| kind_of(p)).collect();
    match (kinds.contains(&"tiku"), kinds.contains(&"ai")) {
        (false, false) => "none",
        (true, false) => "tiku",
        (false, true) => "ai",
        (true, true) => "both",
    }
}

pub fn apply_answer_mode(provider: &str, mode: &str) -> String {
    let current = split(provider);
    let tiku: Vec<String> = current.iter().filter(|p| kind_of(p) == "tiku").cloned().collect();
    let ai: Vec<String> = current.iter().filter(|p| kind_of(p) == "ai").cloned().collect();
    let mut parts = Vec::new();
    if mode == "tiku" || mode == "both" {
        parts.extend(if tiku.is_empty() { vec!["TikuYanxi".to_string()] } else { tiku });
    }
    if mode == "ai" || mode == "both" {
        parts.extend(if ai.is_empty() { vec!["AI".to_string()] } else { ai });
    }
    parts.join(",")
}

/// 题库 first, then AI, each keeping the order the user picked them in.
pub fn order_providers(values: &[String]) -> String {
    let mut out: Vec<&String> = values.iter().filter(|v| kind_of(v) == "tiku").collect();
    out.extend(values.iter().filter(|v| kind_of(v) == "ai"));
    out.into_iter().cloned().collect::<Vec<_>>().join(",")
}

// ------------------------------------------------------------------ checks

/// Why an AI-based answer mode cannot work with these settings ("" = looks usable).
pub fn ai_config_problem(values: &Values) -> String {
    let g = |k: &str| values.get(k).cloned().unwrap_or_default();
    let picked = split(&g("tiku.provider"));
    if picked.iter().any(|p| p == "AI") {
        let endpoint = g("tiku.endpoint").trim().to_string();
        let lower = endpoint.to_lowercase();
        if endpoint.is_empty() {
            return "答题方式用到了 AI，但还没填写接口地址".into();
        }
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return "AI 接口地址要以 http:// 或 https:// 开头".into();
        }
        if lower.trim_end_matches('/').ends_with("/chat/completions") {
            return "AI 接口地址不要带 /chat/completions，填到 /v1 即可".into();
        }
        if g("tiku.model").trim().is_empty() {
            return "答题方式用到了 AI，但还没填写模型名称".into();
        }
        if g("tiku.key").trim().is_empty() && !crate::aichat::is_local(&endpoint) && !crate::aichat::is_lan(&endpoint) {
            return "答题方式用到了 AI，但还没填写 API Key".into();
        }
        let backup = crate::aiproviders::list_problem(&g("tiku.backup_providers"), false);
        if !backup.is_empty() {
            return backup;
        }
    }
    if picked.iter().any(|p| p == "SiliconFlow") && g("tiku.siliconflow_key").trim().is_empty() {
        return "答题方式用到了硅基流动，但还没填写 API Key".into();
    }
    String::new()
}

/// Like `ai_config_problem`, plus 题库 that need a token / address to do anything.
pub fn answer_setup_problem(values: &Values) -> String {
    let p = ai_config_problem(values);
    if !p.is_empty() {
        return p;
    }
    let g = |k: &str| values.get(k).cloned().unwrap_or_default();
    let picked = split(&g("tiku.provider"));
    let has = |n: &str| picked.iter().any(|p| p == n);
    if (has("TikuYanxi") || has("TikuLike")) && g("tiku.tokens").trim().is_empty() {
        return "选择了言溪 / LIKE 知识库，但还没填写 TOKEN".into();
    }
    if has("TikuGo") && g("tiku.go_authorization").trim().is_empty() {
        return "选择了 GO 题，但还没填写授权码".into();
    }
    if has("TikuAdapter") && g("tiku.url").trim().is_empty() {
        return "选择了 TikuAdapter，但还没填写服务地址".into();
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_loads_and_round_trips() {
        assert!(fields().len() > 40);
        let hot = fields().into_iter().find(|f| f.id == "common.hot_update").unwrap();
        assert_eq!(hot.label, "自动更新任务规则");
        let ini = Ini::parse("[tiku]\ntokens = xxx\ndelay = 3\n");
        let v = read_values(&ini);
        assert_eq!(v["tiku.tokens"], "");
        assert_eq!(v["tiku.delay"], "3");
        assert_eq!(v["common.auto_documents"], "true");
        let mut out = Ini::new();
        write_values(&mut out, &v);
        assert_eq!(out.get("tiku", "delay"), Some("3"));
        assert!(!out.has_option("common", "auto_documents"), "defaults are not written");
    }

    #[test]
    fn modes_and_conditions() {
        assert_eq!(answer_mode(""), "none");
        assert_eq!(answer_mode("TikuYanxi,AI"), "both");
        assert_eq!(apply_answer_mode("TikuGo", "both"), "TikuGo,AI");
        assert_eq!(apply_answer_mode("TikuGo,AI", "ai"), "AI");
        assert_eq!(order_providers(&["AI".into(), "TikuGo".into()]), "TikuGo,AI");
        let mut v = Values::new();
        v.insert("tiku.provider".into(), "AI".into());
        assert!(shown(&json!({"key": "tiku.provider", "has": ["AI"]}), &v));
        assert!(!shown(
            &json!([{"key": "tiku.provider", "has": ["AI"]}, {"key": "tiku.submit", "on": true}]),
            &v
        ));
        assert_eq!(ai_config_problem(&v), "答题方式用到了 AI，但还没填写接口地址");
        v.insert("tiku.endpoint".into(), "http://192.168.1.5:8080/v1".into());
        v.insert("tiku.model".into(), "m".into());
        assert_eq!(ai_config_problem(&v), "");
        assert_eq!(normalize(&json!(true)), "true");
        assert_eq!(normalize(&json!(0.5)), "0.5");
        assert_eq!(normalize(&json!(3.0)), "3");
        assert_eq!(normalize(&json!(["a", " b ", ""])), "a,b");
    }
}
