//! cookies.txt: `k=v;k=v`, stored encrypted (secret::write_text); plain files a user put there are
//! read and re-saved encrypted.

use crate::{http, paths, secret};
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;

static LOCK: Lazy<ReentrantMutex<()>> = Lazy::new(|| ReentrantMutex::new(()));

pub fn save(client: &http::Client) {
    let _g = LOCK.lock();
    let text = client
        .cookies()
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(";");
    let _ = secret::write_text(&paths::cookies_path(), &text);
}

pub fn parse(buffer: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for item in buffer.split(';') {
        let item = item.trim();
        if let Some((k, v)) = item.split_once('=') {
            if let Some(slot) = out.iter_mut().find(|(n, _)| n == k) {
                slot.1 = v.to_string();
            } else {
                out.push((k.to_string(), v.to_string()));
            }
        }
    }
    out
}

pub fn load() -> Vec<(String, String)> {
    let _g = LOCK.lock();
    let path = paths::cookies_path();
    let Ok(stored) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let stored = stored.trim().to_string();
    let buffer = secret::read_text(&path);
    if buffer.is_empty() {
        return Vec::new();
    }
    if !stored.is_empty() && !secret::is_protected(&stored) && secret::available() {
        let _ = secret::write_text(&path, &buffer);
    }
    parse(&buffer)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parse_cookie_text() {
        let c = super::parse("a=1; b=x=y;;c");
        assert_eq!(c, vec![("a".into(), "1".into()), ("b".into(), "x=y".into())]);
    }
}
