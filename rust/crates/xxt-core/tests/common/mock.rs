//! A local mock of 学习通 on 127.0.0.1 (shared by tests/e2e_mock.rs and examples/mock_server.rs).
#![allow(dead_code)]

use parking_lot::Mutex;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct Mock {
    pub video_passed: AtomicBool,
    pub reports: Mutex<Vec<BTreeMap<String, String>>>,
    pub hits: Mutex<Vec<String>>,
    pub captcha_left: AtomicUsize,
}

fn query(path: &str) -> BTreeMap<String, String> {
    path.split_once('?')
        .map(|(_, q)| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default()
}

const COURSES: &str = r#"<div class="course" id="c1" info="i" roleid="3">
<input class="clazzId" value="200"/><input class="courseId" value="100"/>
<a href="https://mooc1.chaoxing.com/visit/stucoursemiddle?courseid=100&clazzid=200&cpi=300&ismooc2=1">x</a>
<span class="course-name" title="测试课程">测试课程</span><p class="margint10" title="d"></p><p class="color3" title="老师"></p></div>"#;

impl Mock {
    fn chapters(&self) -> String {
        let done = if self.video_passed.load(Ordering::SeqCst) {
            r#"<span class="bntHoverTips">已完成</span>"#
        } else {
            ""
        };
        format!(
            r#"<div class="chapter_unit"><ul>
<li><div id="cur11"><a class="clicktitle">1.1 视频</a><input class="knowledgeJobCount" value="1"/>{done}</div></li>
<li><div id="cur12"><a class="clicktitle">1.2 已学完</a><span class="bntHoverTips">已完成</span></div></li>
</ul></div>"#
        )
    }

    fn cards(&self, q: &BTreeMap<String, String>) -> String {
        if q.get("knowledgeid").map(String::as_str) != Some("11") || q.get("num").map(String::as_str) != Some("0") {
            return "<html><body>空</body></html>".into();
        }
        let passed = self.video_passed.load(Ordering::SeqCst);
        let marg = json!({
            "defaults": {"knowledgeid": 11, "cpi": 300, "ktoken": "k", "cardid": 1, "reportTimeInterval": 60},
            "attachments": [{
                "type": "video", "jobid": "j1", "objectId": "o1", "mid": "m1", "aid": 1,
                "otherInfo": "nodeId_11-cpi_300&x=1", "playTime": 0, "isPassed": passed, "job": true,
                "property": {"name": "第一课.mp4", "jobid": "j1", "objectid": "o1", "rt": "0.9", "module": "insertvideo"}
            }]
        });
        format!("<html><script>mArg={marg};</script></html>")
    }

    pub fn handle(&self, method: &str, path: &str) -> (u16, &'static str, String) {
        self.hits.lock().push(format!("{method} {}", path.split('?').next().unwrap_or("")));
        let q = query(path);
        let p = path.split('?').next().unwrap_or("");
        let json_ct = "application/json";
        let html = "text/html; charset=utf-8";
        match p {
            "/mooc2-ans.chaoxing.com/mooc2-ans/visit/courselistdata" => (200, html, COURSES.into()),
            "/mooc2-ans.chaoxing.com/mooc2-ans/visit/interaction" => (200, html, "<ul class=\"file-list\"></ul>".into()),
            "/mooc2-ans.chaoxing.com/mooc2-ans/mycourse/studentcourse" => (200, html, self.chapters()),
            "/mooc1.chaoxing.com/mooc-ans/knowledge/cards" => (200, html, self.cards(&q)),
            "/passport2.chaoxing.com/mooc/accountManage" => (200, html, r#"<input id="messageName" value="张三"/>"#.into()),
            "/mooc1.chaoxing.com/ananas/status/o1" => (
                200,
                json_ct,
                json!({"status": "success", "dtoken": "dt", "duration": 3, "objectid": "o1", "http": "https://s1.cldisk.com/v.mp4"})
                    .to_string(),
            ),
            "/mobilelearn.chaoxing.com/v2/apis/active/student/activelist" => {
                (200, json_ct, json!({"result": 1, "data": {"activeList": []}}).to_string())
            }
            _ if p.starts_with("/mooc1.chaoxing.com/mooc-ans/multimedia/log/a/300/dt") => {
                if self.captcha_left.load(Ordering::SeqCst) > 0 {
                    self.captcha_left.fetch_sub(1, Ordering::SeqCst);
                    return (403, html, "验证码".into());
                }
                let playing: i64 = q.get("playingTime").and_then(|v| v.parse().ok()).unwrap_or(0);
                let end = q.get("isdrag").map(String::as_str) == Some("4") && playing >= 3;
                if end {
                    self.video_passed.store(true, Ordering::SeqCst);
                }
                self.reports.lock().push(q);
                (200, json_ct, json!({"isPassed": end}).to_string())
            }
            _ => (200, html, "ok".into()),
        }
    }
}

fn serve(mock: Arc<Mock>, stream: TcpStream) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.is_empty() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; len];
    let _ = reader.read_exact(&mut body);
    let (status, ct, text) = mock.handle(&method, &path);
    let mut out = stream;
    let _ = write!(
        out,
        "HTTP/1.1 {status} X\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
}

/// Start the mock; returns it and its port.
pub fn start() -> (Arc<Mock>, u16) {
    let mock = Arc::new(Mock::default());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let m = mock.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let m = m.clone();
            std::thread::spawn(move || serve(m, s));
        }
    });
    (mock, port)
}
