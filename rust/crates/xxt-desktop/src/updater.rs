//! 联网更新 (ui/updater.py): the latest GitHub Release → its setup exe → SHA-256 from GitHub's
//! `digest` → start it and quit. Only this project's release downloads are accepted; without a
//! digest nothing is installed.

use crate::app::{ui, App, APP_VERSION};
use crate::Ctl;
use serde_json::Value;
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, SharedString};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

pub const REPO: &str = "Kerxs/XueXiTong-Plus";
const TIMEOUT: u64 = 15;

pub fn parse_version(text: &str) -> Vec<u64> {
    let re = regex::Regex::new(r"\d+").unwrap();
    let mut n: Vec<u64> = re.find_iter(text).take(3).filter_map(|m| m.as_str().parse().ok()).collect();
    if n.is_empty() {
        return vec![0];
    }
    n.resize(3, 0);
    n
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    parse_version(remote) > parse_version(local)
}

pub fn trusted_download(url: &str) -> bool {
    url.starts_with(&format!("https://github.com/{REPO}/releases/download/"))
}

fn asset_ok(name: &str) -> bool {
    let re = regex::Regex::new(r"(?i)^[\w.\-]*setup[\w.\-]*\.exe$").unwrap();
    re.is_match(name)
}

pub fn pick_asset(release: &Value) -> Option<Value> {
    release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str).is_some_and(asset_ok))
        .cloned()
}

fn agent() -> ureq::Agent {
    xxt_core::http::build_agent(&xxt_core::http::ClientOptions {
        verify: true,
        timeout: Some((Duration::from_secs(TIMEOUT), Duration::from_secs(TIMEOUT))),
        ..Default::default()
    })
}

fn describe(e: impl std::fmt::Display) -> String {
    let t = e.to_string();
    if t.contains("404") {
        "还没有发布任何版本".into()
    } else if t.to_lowercase().contains("timed out") || t.contains("connect") || t.contains("dns") {
        "无法连接到 GitHub，请检查网络后重试".into()
    } else {
        t
    }
}

fn fetch_latest() -> Result<Value, String> {
    let mut resp = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "XueXiTong-Plus-Updater")
        .call()
        .map_err(describe)?;
    if resp.status().as_u16() == 404 {
        return Err("还没有发布任何版本".into());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub 返回 HTTP {}", resp.status().as_u16()));
    }
    resp.body_mut().read_json::<Value>().map_err(describe)
}

static ASSET: parking_lot::Mutex<Option<Value>> = parking_lot::Mutex::new(None);
static FILE: parking_lot::Mutex<Option<PathBuf>> = parking_lot::Mutex::new(None);

fn set_state(a: &App, state: &str, text: &str) {
    let c = a.w.global::<Ctl>();
    c.set_update_state(SharedString::from(state));
    c.set_update_text(SharedString::from(text));
}

/// Check now (`by_user`: from 检查更新; otherwise silent at start-up).
pub fn check(a: &mut App, by_user: bool) {
    let state = a.w.global::<Ctl>().get_update_state();
    if state == "checking" || state == "downloading" {
        return;
    }
    set_state(a, "checking", "正在检查更新…");
    std::thread::spawn(move || {
        let result = fetch_latest();
        ui(move |a| match result {
            Err(e) => set_state(a, if by_user { "error" } else { "idle" }, if by_user { &e } else { "" }),
            Ok(release) => {
                let tag = release
                    .get("tag_name")
                    .or_else(|| release.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches(['v', 'V'])
                    .to_string();
                let notes = release.get("body").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let asset = pick_asset(&release);
                if !is_newer(&tag, APP_VERSION) {
                    set_state(
                        a,
                        if by_user { "latest" } else { "idle" },
                        if by_user { "已经是最新版本" } else { "" },
                    );
                    return;
                }
                if asset.is_none() {
                    set_state(
                        a,
                        if by_user { "error" } else { "idle" },
                        &format!("新版本 {tag} 没有可下载的安装程序"),
                    );
                    return;
                }
                *ASSET.lock() = asset;
                let c = a.w.global::<Ctl>();
                c.set_update_version(SharedString::from(tag.as_str()));
                c.set_update_notes(SharedString::from(notes.as_str()));
                set_state(a, "available", &format!("发现新版本 {tag}"));
                c.set_update_open(true);
            }
        });
    });
}

/// At start-up: installed builds only (XXTPLUS_UPDATE_CHECK=1 forces it), when 自动检查更新 is on.
pub fn check_on_startup(a: &mut App) {
    let forced = std::env::var("XXTPLUS_UPDATE_CHECK").as_deref() == Ok("1");
    if (crate::installed() && a.w.global::<Ctl>().get_update_auto()) || forced {
        slint::Timer::single_shot(Duration::from_secs(4), || crate::app::with_app(|a| check(a, false)));
    }
}

fn download(url: &str, name: &str, size: u64, digest: &str, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    if !trusted_download(url) || !asset_ok(name) || name.contains(['/', '\\']) {
        return Err("更新地址不是本项目的发布下载地址，已取消".into());
    }
    let Some(want) = digest.strip_prefix("sha256:") else {
        return Err("发布信息里没有校验值，不自动安装。请到发布页手动下载".into());
    };
    let dir = std::env::temp_dir().join("xxtplus-update");
    std::fs::create_dir_all(&dir).map_err(describe)?;
    let target = dir.join(name);
    let partial = target.with_extension("part");
    let run = || -> Result<(), String> {
        let resp = agent()
            .get(url)
            .header("Accept", "application/octet-stream")
            .header("User-Agent", "XueXiTong-Plus-Updater")
            .config()
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .build()
            .call()
            .map_err(describe)?;
        if !resp.status().is_success() {
            return Err(format!("下载失败（HTTP {}）", resp.status().as_u16()));
        }
        let total = if size > 0 {
            size
        } else {
            resp.headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        };
        let mut body = resp.into_body();
        let mut reader = body.as_reader();
        let mut out = std::fs::File::create(&partial).map_err(describe)?;
        let mut sha = Sha256::new();
        let mut got = 0u64;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = reader.read(&mut buf).map_err(describe)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(describe)?;
            sha.update(&buf[..n]);
            got += n as u64;
            if total > 0 {
                progress((got as f32 / total as f32).min(1.0));
            }
        }
        if size > 0 && got != size {
            return Err(format!("下载不完整（{got} / {size} 字节）"));
        }
        if hex::encode(sha.finalize()) != want.to_lowercase() {
            return Err("文件校验失败（SHA-256 不一致），已丢弃下载".into());
        }
        drop(out);
        std::fs::rename(&partial, &target).map_err(describe)
    };
    match run() {
        Ok(()) => Ok(target),
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

/// 下载并安装: download (if not yet), then start the setup program and quit.
pub fn install(a: &mut App) {
    if let Some(file) = FILE.lock().clone().filter(|f| f.exists()) {
        crate::winsys::open_path(&file);
        crate::quit(a);
        return;
    }
    let Some(asset) = ASSET.lock().clone() else { return };
    if a.w.global::<Ctl>().get_update_state() == "downloading" {
        return;
    }
    let s = |k: &str| asset.get(k).map(xxt_core::util::py_str).unwrap_or_default();
    let (url, name, digest) = (s("browser_download_url"), s("name"), s("digest"));
    let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
    a.w.global::<Ctl>().set_update_progress(0.0);
    set_state(a, "downloading", "正在下载…");
    std::thread::spawn(move || {
        let last = std::sync::atomic::AtomicU32::new(0);
        let result = download(&url, &name, size, &digest, |p| {
            let pct = (p * 100.0) as u32;
            if last.swap(pct, std::sync::atomic::Ordering::Relaxed) != pct {
                ui(move |a| a.w.global::<Ctl>().set_update_progress(p));
            }
        });
        ui(move |a| match result {
            Ok(path) => {
                *FILE.lock() = Some(path.clone());
                set_state(a, "ready", "下载完成，正在启动安装程序…");
                crate::winsys::open_path(&path);
                crate::quit(a);
            }
            Err(e) => set_state(a, "error", &e),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_and_assets() {
        assert!(is_newer("v1.3.6", "1.3.5"));
        assert!(!is_newer("1.3.6", "1.3.6"));
        assert!(is_newer("1.4", "1.3.9"));
        assert_eq!(parse_version("x"), vec![0]);
        let r = json!({"assets": [{"name": "XueXiTong-Plus-Windows-1.3.6.zip"}, {"name": "XueXiTong-Plus-Setup-1.3.6.exe"}]});
        assert_eq!(pick_asset(&r).unwrap()["name"], "XueXiTong-Plus-Setup-1.3.6.exe");
        assert!(trusted_download(
            "https://github.com/Kerxs/XueXiTong-Plus/releases/download/v1.3.6/a.exe"
        ));
        assert!(!trusted_download(
            "https://example.com/Kerxs/XueXiTong-Plus/releases/download/a.exe"
        ));
    }
}
