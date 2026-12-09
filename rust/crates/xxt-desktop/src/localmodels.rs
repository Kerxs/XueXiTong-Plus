//! 自动检测本机模型 (ui/localmodels.py): ask 127.0.0.1:<port>/v1/models on the usual ports, the
//! port of the current address and every listening port (netstat + Get-NetTCPConnection).

use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub const KNOWN_PORTS: [u16; 6] = [8080, 11434, 1234, 8000, 5000, 5001];
const MAX_PORTS: usize = 200;

fn run(exe: &str, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new(crate::winsys::system_exe(exe));
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn listening_ports() -> Vec<u16> {
    let re = regex::Regex::new(r"(?m)^\s*TCP\s+(?:127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):(\d+)\s+(?:0\.0\.0\.0:0|\[::\]:0)\s").unwrap();
    let mut ports: Vec<u16> = Vec::new();
    for proto in ["TCP", "TCPv6"] {
        for c in re.captures_iter(&run("netstat.exe", &["-ano", "-p", proto])) {
            if let Ok(p) = c[1].parse() {
                ports.push(p);
            }
        }
    }
    let ps = "Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.RemotePort -eq 0 -and @('127.0.0.1','0.0.0.0','::','::1') -contains $_.LocalAddress } | Select-Object -ExpandProperty LocalPort -Unique";
    for w in run(
        r"WindowsPowerShell\v1.0\powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", ps],
    )
    .split_whitespace()
    {
        if let Ok(p) = w.parse() {
            ports.push(p);
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

pub fn display_model(name: &str) -> String {
    if (name.contains('\\') || name.contains('/')) && name.to_lowercase().ends_with(".gguf") {
        let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
        return file[..file.len() - 5].to_string();
    }
    name.to_string()
}

pub fn model_ids(payload: &Value) -> Vec<String> {
    let items = payload
        .get("data")
        .filter(|v| v.as_array().is_some_and(|a| !a.is_empty()))
        .or_else(|| payload.get("models"));
    let mut names: Vec<String> = Vec::new();
    for item in items.and_then(Value::as_array).into_iter().flatten() {
        let name = ["id", "name", "model"]
            .iter()
            .find_map(|k| item.get(*k).and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
            .unwrap_or("")
            .trim()
            .to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub fn probe(port: u16, timeout: Duration) -> Option<Vec<String>> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, timeout).ok()?;
    s.set_read_timeout(Some(timeout)).ok()?;
    s.set_write_timeout(Some(timeout)).ok()?;
    s.write_all(
        format!("GET /v1/models HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .ok()?;
    let mut buf = Vec::new();
    let _ = s.take(512 * 1024).read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.") || !head.split_whitespace().nth(1).is_some_and(|c| c == "200") {
        return None;
    }
    let data: Value = serde_json::from_str(body.trim()).ok()?;
    let names: Vec<String> = model_ids(&data).iter().map(|n| display_model(n)).collect();
    (!names.is_empty()).then_some(names)
}

pub fn port_of(url: &str) -> Option<u16> {
    let re = regex::Regex::new(r"(?i)^\s*https?://(?:127\.0\.0\.1|localhost|\[::1\]):(\d+)").unwrap();
    re.captures(url).and_then(|c| c[1].parse().ok())
}

/// [(endpoint, first model)] of every local server that lists models.
pub fn detect(current: &str) -> Vec<(String, String)> {
    let mut ports: Vec<u16> = Vec::new();
    for p in port_of(current).into_iter().chain(KNOWN_PORTS).chain(listening_ports()) {
        if p > 0 && !ports.contains(&p) {
            ports.push(p);
        }
    }
    ports.truncate(MAX_PORTS);
    let results: Vec<(u16, Option<Vec<String>>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = ports
            .chunks(8)
            .map(|chunk| scope.spawn(move || chunk.iter().map(|&p| (p, probe(p, Duration::from_millis(800)))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    results
        .into_iter()
        .filter_map(|(p, m)| m.map(|m| (format!("http://127.0.0.1:{p}/v1"), m.first().cloned().unwrap_or_default())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names() {
        assert_eq!(display_model(r"D:\models\Qwen3-8B-Q4_K_M.gguf"), "Qwen3-8B-Q4_K_M");
        assert_eq!(model_ids(&json!({"data": [{"id": "a"}, {"id": "a"}, {"id": "b"}]})), vec!["a", "b"]);
        assert_eq!(model_ids(&json!({"models": [{"name": "llama3"}]})), vec!["llama3"]);
        assert_eq!(port_of("http://127.0.0.1:8080/v1"), Some(8080));
        assert_eq!(port_of("https://api.example.com/v1"), None);
    }

    #[test]
    fn probe_finds_a_fake_server() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut b = [0u8; 1024];
            let _ = c.read(&mut b);
            let body = r#"{"data":[{"id":"D:/m/x.gguf"}]}"#;
            let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).as_bytes());
        });
        assert_eq!(probe(port, Duration::from_secs(2)), Some(vec!["x".to_string()]));
    }
}
