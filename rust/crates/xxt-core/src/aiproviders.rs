//! AI 答题的服务商列表 (core/aiproviders.py): the primary (`[tiku] endpoint / key / model`) plus
//! the backups in their order (`[tiku] backup_providers`, a JSON list, stored encrypted).

use serde_json::{json, Value};

pub const FIELD: &str = "tiku.backup_providers";
pub const CONFIG_KEY: &str = "backup_providers";
pub const MAX_BACKUPS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub endpoint: String,
    pub key: String,
    pub model: String,
}

impl Profile {
    pub fn to_json(&self) -> Value {
        json!({"endpoint": self.endpoint, "key": self.key, "model": self.model})
    }
    pub fn mark(&self) -> (String, String) {
        (self.endpoint.trim_end_matches('/').to_lowercase(), self.model.clone())
    }
}

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::Null => String::new(),
        Value::String(x) => x.trim().to_string(),
        other => crate::util::py_str(other).trim().to_string(),
    }
}

fn clean(entry: &Value) -> Option<Profile> {
    if !entry.is_object() {
        return None;
    }
    let endpoint = s(entry, "endpoint").trim_end_matches('/').to_string();
    if endpoint.is_empty() {
        return None;
    }
    Some(Profile {
        endpoint,
        key: s(entry, "key"),
        model: s(entry, "model"),
    })
}

pub fn parse(text: &str) -> Vec<Profile> {
    let t = text.trim();
    let raw: Value = serde_json::from_str(if t.is_empty() { "[]" } else { t }).unwrap_or(Value::Null);
    raw.as_array()
        .map(|a| a.iter().filter_map(clean).take(MAX_BACKUPS).collect())
        .unwrap_or_default()
}

pub fn dump(entries: &[Profile]) -> String {
    let clean: Vec<Value> = entries
        .iter()
        .filter_map(|p| clean(&p.to_json()))
        .take(MAX_BACKUPS)
        .map(|p| p.to_json())
        .collect();
    if clean.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&clean).unwrap_or_default()
    }
}

pub fn is_local(endpoint: &str) -> bool {
    crate::aichat::is_local(endpoint)
}

/// Why one service entry cannot work ("" when it looks usable). `cloud_only` was the phone's
/// restriction before 1.3.6; the phone now also accepts LAN http models.
pub fn problem(endpoint: &str, key: &str, model: &str, cloud_only: bool) -> String {
    let e = endpoint.trim();
    let lower = e.to_lowercase();
    if e.is_empty() {
        return "还没选择服务商（接口地址）".into();
    }
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return "接口地址要以 http:// 或 https:// 开头".into();
    }
    if lower.trim_end_matches('/').ends_with("/chat/completions") {
        return "接口地址不要带 /chat/completions，填到 /v1 即可".into();
    }
    if cloud_only && (!lower.starts_with("https://") || is_local(e)) && !crate::aichat::is_lan(e) {
        return "手机上只能使用 https 开头的云端服务，或局域网里电脑上的模型".into();
    }
    if model.trim().is_empty() {
        return "还没填写模型名称".into();
    }
    if key.trim().is_empty() && !is_local(e) && !crate::aichat::is_lan(e) {
        return "还没填写 API Key".into();
    }
    String::new()
}

pub fn list_problem(text: &str, cloud_only: bool) -> String {
    for (n, p) in parse(text).iter().enumerate() {
        let r = problem(&p.endpoint, &p.key, &p.model, cloud_only);
        if !r.is_empty() {
            return format!("备用服务商 {}：{}", n + 1, r);
        }
    }
    String::new()
}

/// Every service in the order it is tried: the primary first, then the backups (no duplicates).
pub fn profiles(get: impl Fn(&str) -> String) -> Vec<Profile> {
    let primary = Profile {
        endpoint: get("endpoint").trim().to_string(),
        key: get("key").trim().to_string(),
        model: get("model").trim().to_string(),
    };
    let mut found: Vec<Profile> = Vec::new();
    for p in std::iter::once(primary.clone()).chain(parse(&get(CONFIG_KEY))) {
        if p.endpoint.is_empty() || found.iter().any(|f| f.mark() == p.mark()) {
            continue;
        }
        found.push(p);
    }
    if found.is_empty() {
        vec![primary]
    } else {
        found
    }
}

pub fn save(text: &str, index: i64, endpoint: &str, key: &str, model: &str) -> Vec<Profile> {
    let mut entries = parse(text);
    let item = Profile {
        endpoint: endpoint.trim().trim_end_matches('/').to_string(),
        key: key.trim().into(),
        model: model.trim().into(),
    };
    if index >= 0 && (index as usize) < entries.len() {
        entries[index as usize] = item;
    } else if entries.len() < MAX_BACKUPS {
        entries.push(item);
    }
    entries
}

pub fn remove(text: &str, index: i64) -> Vec<Profile> {
    let mut entries = parse(text);
    if index >= 0 && (index as usize) < entries.len() {
        entries.remove(index as usize);
    }
    entries
}

pub fn move_entry(text: &str, index: i64, delta: i64) -> Vec<Profile> {
    let mut entries = parse(text);
    let target = index + delta;
    let n = entries.len() as i64;
    if (0..n).contains(&index) && (0..n).contains(&target) {
        entries.swap(index as usize, target as usize);
    }
    entries
}

pub fn promote(text: &str, index: i64, primary: &Profile) -> (Profile, Vec<Profile>) {
    let mut entries = parse(text);
    if !(index >= 0 && (index as usize) < entries.len()) {
        return (primary.clone(), entries);
    }
    let i = index as usize;
    let chosen = entries[i].clone();
    match clean(&primary.to_json()) {
        Some(old) => entries[i] = old,
        None => {
            entries.remove(i);
        }
    }
    (chosen, entries)
}

#[cfg(test)]
mod tests {
    //! Ported from tests/test_ai_failover.py (CoreTest).
    use super::*;

    fn p(e: &str, k: &str, m: &str) -> Profile {
        Profile {
            endpoint: e.into(),
            key: k.into(),
            model: m.into(),
        }
    }

    fn primary() -> Profile {
        p("https://a.example/v1", "ka", "m-a")
    }
    fn b1() -> Profile {
        p("https://b.example/v1", "kb", "m-b")
    }
    fn b2() -> Profile {
        p("https://c.example/v1", "kc", "m-c")
    }

    fn conf(backups: &str) -> impl Fn(&str) -> String + '_ {
        move |k| match k {
            "endpoint" => "https://a.example/v1".into(),
            "key" => "ka".into(),
            "model" => "m-a".into(),
            CONFIG_KEY => backups.into(),
            _ => String::new(),
        }
    }

    fn models(v: &[Profile]) -> Vec<&str> {
        v.iter().map(|p| p.model.as_str()).collect()
    }

    #[test]
    fn primary_then_backups_without_duplicates() {
        let list = dump(&[b1(), primary(), b2()]);
        assert_eq!(models(&profiles(conf(&list))), ["m-a", "m-b", "m-c"]);
    }

    #[test]
    fn old_config_without_backups() {
        assert_eq!(profiles(conf("")), [primary()]);
        assert_eq!(profiles(conf("not json")), [primary()]);
    }

    #[test]
    fn editing() {
        let text = dump(&save("", -1, "https://b.example/v1/", " kb ", "m-b"));
        assert_eq!(parse(&text), [b1()]);
        let text = dump(&save(&text, -1, "https://c.example/v1", "kc", "m-c"));
        let text = dump(&move_entry(&text, 1, -1));
        assert_eq!(models(&parse(&text)), ["m-c", "m-b"]);
        let (new_primary, rest) = promote(&text, 1, &primary());
        assert_eq!(new_primary, b1());
        assert_eq!(models(&rest), ["m-c", "m-a"]);
        assert_eq!(parse(&dump(&remove(&text, 0))), [b1()]);
        // out of range changes nothing; never more than MAX_BACKUPS
        assert_eq!(models(&move_entry(&text, 0, -1)), ["m-c", "m-b"]);
        let mut t = String::new();
        for i in 0..MAX_BACKUPS + 2 {
            t = dump(&save(&t, -1, &format!("https://{i}.example/v1"), "k", "m"));
        }
        assert_eq!(parse(&t).len(), MAX_BACKUPS);
    }

    #[test]
    fn problems() {
        assert_eq!(problem("https://b.example/v1", "kb", "m-b", false), "");
        assert!(problem("https://b/v1", "k", "", false).contains("模型"));
        assert!(problem("https://b/v1", "", "m", false).contains("API Key"));
        assert_eq!(problem("http://127.0.0.1:8080/v1", "", "m", false), "");
        assert!(problem("http://127.0.0.1:8080/v1", "", "m", true).contains("https"));
        let list = serde_json::to_string(&json!([b1().to_json(), {"endpoint": "https://x/v1", "key": "k"}])).unwrap();
        assert!(list_problem(&list, false).contains("备用服务商 2"));
    }

    #[test]
    fn backups_are_encrypted_with_the_other_secrets() {
        assert!(crate::secret::is_secret("tiku", CONFIG_KEY));
    }
}
