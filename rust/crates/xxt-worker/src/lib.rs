//! The task process the desktop app starts (worker.py). Since 1.3.6 it is 学习通PLUS.exe itself:
//! the window starts its own exe with these arguments and `main` hands them to [`dispatch`] before
//! anything else. One exe instead of 学习通PLUS.exe + chaoxing-worker.exe: the two shared most of
//! their code (network, TLS, HTML, JSON, the core), which the portable zip carried twice. The
//! `chaoxing-worker` binary (src/main.rs) is the same thing for development.
//!
//!   --worker <config.ini> <data-directory>        one run; events on stdout, answers on stdin
//!   --list-courses <config.ini> <data-directory>  one line __CX_COURSES__{json}
//!   --selftest                                    load and use every heavy part once
//!
//! stdout is the protocol the window reads (ui/output_parser.py, `xxt_core::protocol`): loguru
//! style log lines, tqdm style progress bars, `__CX_VIDEO_PREVIEW__` / `__CX_WORK_PREVIEW__` /
//! `__CX_MANUAL_TASK__` lines, the course list and the two input prompts. Exit codes: 0 done,
//! 1 crashed, 2 stopped on purpose (login failed, chapter given up), 3 account missing.

use parking_lot::Mutex;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use xxt_core::event::{self, Event, Input, Sink};
use xxt_core::protocol;

/// Writes events as protocol lines. A closed pipe (window gone) never ends the run.
struct Stdout(Mutex<()>);

impl Sink for Stdout {
    fn emit(&self, e: &Event) {
        let Some(text) = protocol::to_line(e) else { return };
        let _g = self.0.lock();
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes());
        let _ = out.flush();
    }
}

/// Answers typed into the window, one line on stdin each.
struct Stdin;

impl Input for Stdin {
    fn read_line(&self, prompt: &str) -> String {
        {
            let mut out = std::io::stdout().lock();
            // the course prompt ends its line; the Y/n question waits on the same line (input())
            let _ = if prompt.ends_with(": ") || prompt.ends_with(':') {
                write!(out, "{prompt}")
            } else {
                writeln!(out, "{prompt}")
            };
            let _ = out.flush();
        }
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        line.trim_end_matches(['\r', '\n']).to_string()
    }
}

fn setup(data_dir: &Path) {
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::env::set_current_dir(data_dir);
    xxt_core::paths::set_data_dir(data_dir);
    xxt_core::log::init_file(data_dir);
    xxt_core::log::expire_logs(data_dir);
    let preview = std::env::var("CHAOXING_DESKTOP_PREVIEW").is_ok_and(|v| v == "1");
    event::install(Arc::new(Stdout(Mutex::new(()))), Some(Arc::new(Stdin)), preview);
    if let Some(f) = std::env::var_os("CHAOXING_PREVIEW_REFRESH_FILE").filter(|v| !v.is_empty()) {
        xxt_core::chaoxing::set_preview_refresh_file(Some(PathBuf::from(f)));
    }
    // debug builds only: talk to the mock 学习通 (examples/mock_server.rs) instead of the real one
    #[cfg(debug_assertions)]
    if let Ok(origin) = std::env::var("XXTPLUS_TEST_ORIGIN") {
        xxt_core::http::test_origin::set(Some(&origin));
    }
}

fn worker(config: PathBuf, data_dir: PathBuf) -> i32 {
    setup(&data_dir);
    xxt_core::telemetry::install_panic_hook("worker.crash");
    let ini = xxt_core::run::load_config(&config);
    xxt_core::rules::activate(&data_dir, Some(&ini), xxt_core::rules::should_fetch(), true);
    let code = xxt_core::run::run(&config);
    if code == xxt_core::run::EXIT_STOPPED {
        xxt_core::rules::not_its_fault();
    }
    code
}

fn list_courses(config: PathBuf, data_dir: PathBuf) -> i32 {
    setup(&data_dir);
    let ini = xxt_core::run::load_config(&config);
    xxt_core::rules::activate(&data_dir, Some(&ini), xxt_core::rules::should_fetch(), false);
    let mut payload = xxt_core::courses::list_courses(&config);
    let ok = payload["ok"].as_bool().unwrap_or(false);
    let code = if ok {
        0
    } else {
        payload
            .as_object_mut()
            .and_then(|o| o.remove("code"))
            .and_then(|c| c.as_i64())
            .unwrap_or(1) as i32
    };
    println!("{}{}", protocol::COURSES_PREFIX, payload);
    code
}

fn selftest() -> i32 {
    let mut results = serde_json::Map::new();
    let mut check = |name: &str, f: &dyn Fn() -> Result<String, String>| {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("panic".into()));
        results.insert(
            name.into(),
            serde_json::json!(match r {
                Ok(s) => format!("ok ({s})"),
                Err(e) => format!("FAILED {e}"),
            }),
        );
    };
    check("ocr", &|| {
        let png = include_bytes!("../../xxt-core/tests/fixtures/ocr/sample07.png");
        let text = xxt_core::ocr::classify(png)?;
        if text == "d7ph" {
            Ok(text)
        } else {
            Err(format!("read {text:?}"))
        }
    });
    check("ai_client", &|| {
        xxt_core::aichat::ChatClient::new("https://example.invalid/v1", "x", "", 1.0)
            .map(|_| "rust".to_string())
            .map_err(|e| e.message)
    });
    check("html", &|| {
        let list = xxt_core::decode::decode_course_point(
            r#"<div class="chapter_unit"><ul><li><div id="cur1"><a class="clicktitle">x</a></div></li></ul></div>"#,
        );
        if list.points.len() == 1 {
            Ok("scraper".into())
        } else {
            Err("wrong".into())
        }
    });
    check("fonts", &|| Ok(format!("{} glyphs", xxt_core::font::table_size())));
    check("crypto", &|| {
        let v = xxt_core::secret::protect("秘密");
        if xxt_core::secret::reveal(&v) != "秘密" {
            return Err("secret".into());
        }
        let enc = xxt_core::cipher::encrypt("13800000000");
        if enc.is_empty() {
            return Err("cipher".into());
        }
        Ok(xxt_core::secret::backend().to_string())
    });
    check("tls", &|| {
        let _ = xxt_core::http::crypto_provider();
        Ok("rustls/ring".into())
    });
    check("task", &|| {
        let n = xxt_core::schema::fields().len();
        let p = xxt_core::cloudmodels::providers().len();
        Ok(format!(
            "{n} settings, {p} providers, rules {}",
            xxt_core::rules::value("captcha.cooldown")
        ))
    });
    let ok = results.values().all(|v| v.as_str().is_some_and(|s| s.starts_with("ok")));
    println!("__CX_SELFTEST__{}", serde_json::Value::Object(results));
    if ok {
        0
    } else {
        1
    }
}

/// Arguments that make this process the task process (args[0] is the program).
pub fn is_worker_call(args: &[String]) -> bool {
    matches!(args.get(1).map(String::as_str), Some("--worker" | "--list-courses" | "--selftest"))
}

/// Run as the task process; None when `args` are not a task-process call (see [`is_worker_call`]).
pub fn dispatch(args: &[String]) -> Option<i32> {
    Some(match args.get(1).map(String::as_str) {
        Some("--selftest") if args.len() == 2 => selftest(),
        Some("--list-courses") if args.len() == 4 => list_courses(abs(&args[2]), abs(&args[3])),
        Some("--worker") if args.len() == 4 => worker(abs(&args[2]), abs(&args[3])),
        _ if is_worker_call(args) => {
            println!("用法: 学习通PLUS.exe --worker <config.ini> <data-directory>");
            2
        }
        _ => return None,
    })
}

fn abs(p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    std::path::absolute(&p).unwrap_or(p)
}
