//! 看图答题 (api/images.py): images in a question for AI models that can see images. They are
//! downloaded through the 学习通 session (the image server wants its Referer) and attached in the
//! OpenAI multimodal format. Not shrunk (the phone never could; the desktop used Pillow): large
//! images over 4 MB are skipped.

use crate::http::{self, Request};
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;

static IMG_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)<img\s+src="([^"]+)"\s*/?>"#).unwrap());
pub const MAX_IMAGES: usize = 4;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const REFERER: &str = "https://mooc1.chaoxing.com/";

pub fn image_urls(title: &str, options: &str) -> Vec<String> {
    let text = format!("{title}\n{options}");
    let mut urls: Vec<String> = Vec::new();
    for c in IMG_TAG.captures_iter(&text) {
        let mut u = c[1].trim().to_string();
        if u.starts_with("//") {
            u = format!("https:{u}");
        } else if u.starts_with('/') {
            u = url::Url::parse(REFERER)
                .and_then(|b| b.join(&u))
                .map(|x| x.to_string())
                .unwrap_or(u);
        }
        if (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("data:image/")) && !urls.contains(&u) {
            urls.push(u);
        }
    }
    urls.truncate(MAX_IMAGES);
    urls
}

pub fn text_only(text: &str, marker: &str) -> String {
    IMG_TAG.replace_all(text, regex::NoExpand(marker)).into_owned()
}

fn guess_type(data: &[u8], header: &str) -> String {
    if header.starts_with("image/") {
        return header.split(';').next().unwrap_or("").to_string();
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png".into()
    } else if data.starts_with(b"\xff\xd8\xff") {
        "image/jpeg".into()
    } else if data.starts_with(b"GIF8") {
        "image/gif".into()
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp".into()
    } else {
        String::new()
    }
}

pub fn data_url(url: &str) -> Option<String> {
    if url.starts_with("data:image/") {
        return Some(url.to_string());
    }
    let resp = match http::session().send(Request::get(url).header("Referer", REFERER).timeout(8.0, 15.0)) {
        Ok(r) => r,
        Err(e) => {
            debug!("题目图片下载失败: {}", e);
            return None;
        }
    };
    if resp.status != 200 {
        debug!(
            "题目图片下载失败 HTTP {}: {}",
            resp.status,
            url.chars().take(80).collect::<String>()
        );
        return None;
    }
    if resp.body.len() > MAX_BYTES {
        debug!("题目图片太大，已跳过: {}", url.chars().take(80).collect::<String>());
        return None;
    }
    let mime = guess_type(&resp.body, resp.header("content-type").unwrap_or(""));
    if mime.is_empty() {
        return None;
    }
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&resp.body)
    ))
}

pub const TRANSCRIBE_PROMPT: &str = "请把这张图片里的内容完整转写成文字，供另一个只能读文字的模型答题使用：\n\
1. 文字逐字照抄，不要总结、不要作答；\n\
2. 数学公式、化学式用 LaTeX，行内写成 $...$；\n\
3. 表格用 Markdown 表格；\n\
4. 图表、示意图、电路图、几何图形等，用简洁的文字说明其中的关键元素、数值、标注和关系；\n\
5. 只输出转写结果，不要任何前后说明。";

static TRANSCRIBED: Lazy<Mutex<HashMap<String, String>>> = Lazy::new(|| Mutex::new(HashMap::new()));

pub fn reset() {
    TRANSCRIBED.lock().clear();
}

pub fn transcribe(url: &str, ask: &mut dyn FnMut(Value) -> Result<String, String>) -> String {
    if let Some(t) = TRANSCRIBED.lock().get(url) {
        return t.clone();
    }
    let Some(image) = data_url(url) else { return String::new() };
    let content = json!([{"type": "text", "text": TRANSCRIBE_PROMPT}, {"type": "image_url", "image_url": {"url": image}}]);
    match ask(content) {
        Ok(t) => {
            let t = t.trim().to_string();
            if !t.is_empty() {
                TRANSCRIBED.lock().insert(url.to_string(), t.clone());
            }
            t
        }
        Err(e) => {
            warn!("图片转文字失败: {}", e);
            String::new()
        }
    }
}

pub fn with_transcriptions(text: &str, ask: &mut dyn FnMut(Value) -> Result<String, String>) -> (String, usize) {
    let mut done = 0;
    let mut out = String::new();
    let mut last = 0;
    for c in IMG_TAG.captures_iter(text) {
        let m = c.get(0).unwrap();
        out.push_str(&text[last..m.start()]);
        let content = transcribe(&c[1], ask);
        if content.is_empty() {
            out.push_str("[图片]");
        } else {
            done += 1;
            out.push_str(&format!("【图片内容：{content}】"));
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    (out, done)
}

/// Plain text, or [text, image…] parts when the question has downloadable images.
pub fn user_content(text: &str, title: &str, options: &str) -> (Value, usize) {
    let urls = image_urls(title, options);
    if urls.is_empty() {
        return (json!(text), 0);
    }
    let images: Vec<String> = urls.iter().filter_map(|u| data_url(u)).collect();
    if images.is_empty() {
        return (json!(text_only(text, "[图片]")), 0);
    }
    let mut parts = vec![
        json!({"type": "text", "text": format!("{}\n（题目中有 {} 张图片，已按出现顺序附在后面，请结合图片作答）", text_only(text, "[见图]"), images.len())}),
    ];
    for d in &images {
        parts.push(json!({"type": "image_url", "image_url": {"url": d}}));
    }
    (Value::Array(parts), images.len())
}

#[cfg(test)]
mod tests {
    //! Ported from tests/test_v134_fixes.py (ImageAddressTest) and test_images.py (urls).
    use super::*;

    #[test]
    fn relative_address_is_completed() {
        assert_eq!(
            image_urls(r#"题目<img src="/ananas/ueditor/img/a.png">"#, ""),
            ["https://mooc1.chaoxing.com/ananas/ueditor/img/a.png"]
        );
    }

    #[test]
    fn other_addresses_unchanged_deduplicated_and_capped() {
        assert_eq!(
            image_urls(
                r#"<img src="//p.ananas.chaoxing.com/b.png"><img src="https://x.chaoxing.com/c.png">"#,
                ""
            ),
            ["https://p.ananas.chaoxing.com/b.png", "https://x.chaoxing.com/c.png"]
        );
        // title and options both count; the same image once; at most MAX_IMAGES
        let opts: String = (0..6).map(|i| format!(r#"<img src="https://x.chaoxing.com/{i}.png">"#)).collect();
        let urls = image_urls(r#"<img src="https://x.chaoxing.com/0.png">"#, &opts);
        assert_eq!(urls.len(), MAX_IMAGES);
        assert_eq!(urls[0], "https://x.chaoxing.com/0.png");
        assert_eq!(urls[1], "https://x.chaoxing.com/1.png");
        // not an image address
        assert!(image_urls(r#"<img src="javascript:x">"#, "").is_empty());
    }
}
