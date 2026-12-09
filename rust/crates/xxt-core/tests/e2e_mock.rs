//! A whole run against a local mock of 学习通 (127.0.0.1): cookies login, course list, chapter
//! list, task cards, video status, progress reports until 学习通 confirms, completion report.
//! Every https://*.chaoxing.com request goes to the mock (`http::test_origin`).

mod common;

use parking_lot::Mutex;
use std::sync::Arc;
use xxt_core::event::{self, Event, Sink};

struct Collect(Mutex<Vec<Event>>);
impl Sink for Collect {
    fn emit(&self, e: &Event) {
        self.0.lock().push(e.clone());
    }
}

#[test]
fn whole_run_against_mock() {
    std::env::set_var("XXTPLUS_TELEMETRY_URL", "off");
    std::env::set_var("XXTPLUS_HOTFIX", "off");
    let (mock, port) = common::mock::start();
    xxt_core::http::test_origin::set(Some(&format!("http://127.0.0.1:{port}")));

    let dir = tempfile::tempdir().unwrap();
    xxt_core::paths::set_data_dir(dir.path());
    std::fs::write(dir.path().join("cookies.txt"), "_uid=42;fid=1024;UID=42").unwrap();
    let config = dir.path().join("config.ini");
    std::fs::write(
        &config,
        "[common]\nuse_cookies = true\ncourse_list = 100\njobs = 2\nauto_homework = false\nwatch_activities = false\ntelemetry = false\n",
    )
    .unwrap();

    let sink = Arc::new(Collect(Mutex::new(Vec::new())));
    event::install(sink.clone(), None, false);
    let code = xxt_core::run::run(&config);

    let logs: Vec<String> = sink
        .0
        .lock()
        .iter()
        .filter_map(|e| match e {
            Event::Log { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect();
    let all = logs.join("\n");
    assert_eq!(code, 0, "exit code; log:\n{all}");
    assert!(all.contains("任务完成: 第一课.mp4"), "{all}");
    assert!(all.contains("完成情况：测试课程 2/2 章（共 100%）"), "{all}");
    assert!(all.contains("所有课程学习任务已完成"), "{all}");
    assert!(!all.contains("张三"), "the name is masked in logs");

    let reports = mock.reports.lock();
    assert!(reports.len() >= 2, "start + end reports");
    assert_eq!(reports[0]["isdrag"], "3");
    assert_eq!(reports.last().unwrap()["isdrag"], "4");
    assert_eq!(reports[0]["rt"], "0.9");
    assert_eq!(reports[0]["userid"], "42");
    // the enc of the first report (md5 with the 学习通 salt)
    let r = &reports[0];
    let want = md5_hex(&format!(
        "[200][42][j1][o1][{}][d_yHJ!$pdA~5][3000][0_3]",
        r["playingTime"].parse::<i64>().unwrap() * 1000
    ));
    assert_eq!(r["enc"], want);
    let hits = mock.hits.lock();
    assert!(
        !hits.iter().any(|h| h.contains("fanyalogin")),
        "cookies login did not post the password form"
    );
}

fn md5_hex(s: &str) -> String {
    use md5::{Digest, Md5};
    hex::encode(Md5::digest(s.as_bytes()))
}
