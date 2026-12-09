//! Checks before 开始运行 and in the first-run guide (core/settings.py), same wording on both apps.
//! `values` uses the schema ids plus common.username / common.password / common.use_cookies.

use crate::schema::{self, Values};
use std::path::Path;

pub const ACCOUNT_MISSING: &str = "还没有填写账号和密码";
pub const ACCOUNT_HINT: &str = "请在设置中填写账号和密码，或开启 cookies 登录";
pub const COOKIES_MISSING: &str = "开启了 cookies 登录，但还没有 cookies.txt";
pub const CLOUD_PROVIDER_MISSING: &str = "答题方式用到了 AI，请先选择模型服务商";
pub const AI_KEY_MISSING: &str = "答题方式用到了 AI，但还没填写 API Key";

fn on(v: &str) -> bool {
    matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

fn g(values: &Values, k: &str) -> String {
    values.get(k).cloned().unwrap_or_default()
}

/// "" when the account (or cookies login) is usable.
pub fn account_problem(values: &Values, data_dir: Option<&Path>) -> String {
    if on(&g(values, "common.use_cookies")) {
        if data_dir.is_some_and(|d| !d.join("cookies.txt").exists()) {
            return COOKIES_MISSING.into();
        }
        return String::new();
    }
    if g(values, "common.username").trim().is_empty() || g(values, "common.password").is_empty() {
        return format!("{ACCOUNT_MISSING}。{ACCOUNT_HINT}");
    }
    String::new()
}

/// The phone: a built-in company, a saved 自定义服务商, or a LAN model service.
fn phone_ai_problem(values: &Values) -> String {
    if !g(values, "tiku.provider").split(',').any(|p| p.trim() == "AI") {
        return String::new();
    }
    let endpoint = g(values, "tiku.endpoint");
    let lan = crate::aichat::is_lan(&endpoint);
    let listed = crate::cloudmodels::is_listed(&endpoint, &g(values, crate::cloudmodels::CUSTOM_KEY));
    if (!listed && !lan) || crate::cloudmodels::is_local(&endpoint) {
        return CLOUD_PROVIDER_MISSING.into();
    }
    if g(values, "tiku.key").trim().is_empty() && !lan {
        return AI_KEY_MISSING.into();
    }
    crate::aiproviders::list_problem(&g(values, "tiku.backup_providers"), true)
}

/// Why 开始运行 cannot start yet ("" = can start). `phone`: the Android app.
pub fn start_problem(values: &Values, data_dir: Option<&Path>, phone: bool) -> String {
    let p = account_problem(values, data_dir);
    if !p.is_empty() {
        return p;
    }
    if phone {
        let p = phone_ai_problem(values);
        if !p.is_empty() {
            return p;
        }
    }
    schema::ai_config_problem(values)
}

/// The guide's 答题来源 step: also requires the 题库 token / address.
pub fn guide_problem(values: &Values, phone: bool) -> String {
    if phone {
        let p = phone_ai_problem(values);
        if !p.is_empty() {
            return p;
        }
    }
    schema::answer_setup_problem(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[(&str, &str)]) -> Values {
        items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn checks() {
        assert!(start_problem(&v(&[]), None, false).starts_with(ACCOUNT_MISSING));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            start_problem(&v(&[("common.use_cookies", "true")]), Some(dir.path()), false),
            COOKIES_MISSING
        );
        let mut x = v(&[("common.username", "u"), ("common.password", "p"), ("tiku.provider", "AI")]);
        x.insert("tiku.endpoint".into(), "https://unknown.example.com/v1".into());
        assert_eq!(start_problem(&x, None, true), CLOUD_PROVIDER_MISSING);
        x.insert("tiku.endpoint".into(), "https://api.deepseek.com/v1".into());
        assert_eq!(start_problem(&x, None, true), AI_KEY_MISSING);
        x.insert("tiku.endpoint".into(), "http://192.168.1.5:8080/v1".into());
        x.insert("tiku.model".into(), "qwen".into());
        assert_eq!(start_problem(&x, None, true), "");
        assert_eq!(
            guide_problem(&v(&[("tiku.provider", "TikuGo")]), false),
            "选择了 GO 题，但还没填写授权码"
        );
    }
}
