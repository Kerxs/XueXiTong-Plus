//! Chaoxing's image captcha (api/captcha.py): fetch the PNG, read it with the OCR model, submit.
//! Uses the shared session directly, so cookies the captcha pages set stay in the session (the
//! Python version copied cookies into a separate requests session and back).

use crate::http::{self, Client, Request};

pub const HOST: &str = "https://mooc1.chaoxing.com";
pub const GET: &str = "/processVerifyPng.ac";
pub const SUBMIT: &str = "/html/processVerify.ac";
const ACCEPT: &str = "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8";

fn get_captcha(client: &Client, ua: &str) -> Option<Vec<u8>> {
    let req = Request::get(format!("{HOST}{GET}"))
        .query("t", crate::util::rand_i64(0, 2_147_483_647))
        .header("User-Agent", ua)
        .header("Accept", ACCEPT)
        .timeout(5.0, 15.0)
        .no_retry();
    match client.send(req) {
        Ok(r) => {
            let ct = r
                .header("content-type")
                .unwrap_or("")
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if r.status != 200 {
                warn!("验证码图片请求失败，HTTP 状态码: {}", r.status);
                None
            } else if ct != "image/png" || r.body.is_empty() {
                warn!("验证码图片响应为空或格式不正确");
                None
            } else {
                Some(r.body)
            }
        }
        Err(e) => {
            warn!("获取验证码图片失败: {}", e);
            None
        }
    }
}

fn submit_captcha(client: &Client, ua: &str, token: &str) -> bool {
    // a 302 means accepted, so redirects must not be followed
    let req = Request::get(format!("{HOST}{SUBMIT}"))
        .query("ucode", token)
        .query("app", 0)
        .header("User-Agent", ua)
        .header("Accept", ACCEPT)
        .timeout(5.0, 15.0)
        .no_redirects()
        .no_retry();
    match client.send(req) {
        Ok(r) => r.status == 302,
        Err(e) => {
            warn!("提交验证码失败: {}", e);
            false
        }
    }
}

/// One attempt: fetch, recognize, submit.
pub fn try_pass(client: &Client, ua: &str) -> bool {
    let Some(img) = get_captcha(client, ua) else { return false };
    match crate::ocr::classify(&img) {
        Ok(token) if !token.is_empty() => submit_captcha(client, ua, &token),
        Ok(_) => {
            warn!("验证码识别结果为空");
            false
        }
        Err(e) => {
            error!("验证码自动验证时发生异常: {}", e);
            false
        }
    }
}

/// Up to three attempts two seconds apart, as the video report does.
pub fn solve(ua: &str) -> bool {
    let client = http::session();
    for attempt in 0..3 {
        info!("第 {} 次尝试通关验证码...", attempt + 1);
        if try_pass(&client, ua) {
            success!("验证码通关成功！");
            return true;
        }
        warn!("验证码验证失败，正在重试...");
        if !crate::stop::sleep(2.0) {
            break;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testsrv::{lock, Origin, Reply, Server};

    /// Regression: `solve` broke out after the first failed try (stop::sleep returns true when it
    /// slept the whole time), so a captcha was tried once instead of three times.
    #[test]
    fn three_tries_before_giving_up() {
        let _g = lock();
        crate::stop::reset();
        let srv = Server::start(|_| Reply::new(404, ""));
        let _o = Origin::set(&srv);
        assert!(!solve("UA"));
        assert_eq!(srv.hits_to(GET).len(), 3);
        assert!(srv.hits_to(SUBMIT).is_empty(), "nothing to submit without a picture");
    }

    /// A picture that is not a PNG is not read; a recognised one is submitted and a 302 passes.
    #[test]
    fn png_is_read_and_a_redirect_passes() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let model = root.join("../../../.venv/Lib/site-packages/ddddocr/common_old.onnx");
        if !model.exists() {
            eprintln!("skip: no ddddocr model");
            return;
        }
        crate::ocr::set_model_path(model);
        let dir = root.join("tests/fixtures/ocr");
        let expected: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
        let (name, text) = expected.iter().next().unwrap();
        let (png, text) = (std::fs::read(dir.join(name)).unwrap(), text.as_str().unwrap().to_string());
        let _g = lock();
        crate::stop::reset();
        let want = text.clone();
        let srv = Server::start(move |h| {
            if h.path.contains(GET) {
                Reply::ok(png.clone()).header("Content-Type", "image/png")
            } else if crate::testsrv::query(&h.path, "ucode").as_deref() == Some(want.as_str()) {
                Reply::new(302, "").header("Location", "https://mooc1.chaoxing.com/")
            } else {
                Reply::ok("wrong")
            }
        });
        let _o = Origin::set(&srv);
        assert!(solve("UA"));
        let sub = srv.hits_to(SUBMIT);
        assert_eq!(sub.len(), 1);
        assert_eq!(crate::testsrv::query(&sub[0].path, "ucode"), Some(text));
        assert_eq!(sub[0].header("User-Agent"), Some("UA"));

        let html = Server::start(|_| Reply::ok("<html>").header("Content-Type", "text/html"));
        let _o2 = Origin::set(&html);
        assert!(!try_pass(&http::session(), "UA"));
    }
}
