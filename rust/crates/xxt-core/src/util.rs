//! Small helpers for code ported from Python (truthiness, str(), dict access on JSON objects).

use serde_json::{Map, Value};

/// Python truthiness of a JSON value.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python `str(value)` for JSON values (None -> "None", True -> "True", 1.0 -> "1.0").
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let f = n.as_f64().unwrap_or(0.0);
                if f.fract() == 0.0 && f.abs() < 1e16 {
                    format!("{f:.1}")
                } else {
                    format!("{f}")
                }
            }
        }
        other => other.to_string(),
    }
}

/// `d.get(key, "")` as a string ("" when missing or null).
pub fn get_str(o: &Map<String, Value>, key: &str) -> String {
    match o.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(v) => py_str(v),
    }
}

pub fn get_f64(o: &Map<String, Value>, key: &str) -> Option<f64> {
    match o.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

pub fn get_i64(o: &Map<String, Value>, key: &str) -> Option<i64> {
    get_f64(o, key).map(|f| f as i64)
}

pub fn get_bool(o: &Map<String, Value>, key: &str) -> bool {
    o.get(key).map(truthy).unwrap_or(false)
}

/// Mask a person's name for logs: 张三 -> 张*, 欧阳娜娜 -> 欧***.
pub fn mask_name(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let rest = chars.count();
            format!("{first}{}", "*".repeat(rest.max(1)))
        }
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn rand_f64(lo: f64, hi: f64) -> f64 {
    use rand::Rng;
    if hi <= lo {
        return lo;
    }
    rand::rng().random_range(lo..hi)
}

pub fn rand_i64(lo: i64, hi_inclusive: i64) -> i64 {
    use rand::Rng;
    if hi_inclusive <= lo {
        return lo;
    }
    rand::rng().random_range(lo..=hi_inclusive)
}
