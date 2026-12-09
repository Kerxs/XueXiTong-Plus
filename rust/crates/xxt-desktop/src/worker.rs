//! The task process (学习通PLUS.exe itself with `--worker`, see xxt_worker; chaoxing-worker.exe
//! before 1.3.6's size work): started with the same arguments and environment as the Qt app
//! used; its output is handed to the UI thread as text, its exit code when it ends.

use parking_lot::Mutex;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;

/// This exe (it is the task process too). `CHAOXING_DESKTOP_FAKE_WORKER` (debug builds only)
/// runs another program instead.
pub fn worker_program() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        if let Some(p) = std::env::var_os("CHAOXING_DESKTOP_FAKE_WORKER")
            .map(PathBuf::from)
            .filter(|p| p.exists())
        {
            return Some(p);
        }
    }
    std::env::current_exe().ok().filter(|p| p.exists())
}

pub struct Worker {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

/// Incremental UTF-8: a character split between two reads waits for the rest.
struct Utf8 {
    pending: Vec<u8>,
}

impl Utf8 {
    fn decode(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => {
                let text = String::from_utf8_lossy(&self.pending).into_owned();
                self.pending.clear();
                return text;
            }
        };
        let text = String::from_utf8_lossy(&self.pending[..valid]).into_owned();
        self.pending.drain(..valid);
        text
    }
}

fn pump(mut r: impl Read + Send + 'static, on_text: Arc<dyn Fn(String) + Send + Sync>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut dec = Utf8 { pending: Vec::new() };
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let text = dec.decode(&buf[..n]);
                    if !text.is_empty() {
                        on_text(text);
                    }
                }
            }
        }
        if !dec.pending.is_empty() {
            on_text(String::from_utf8_lossy(&dec.pending).into_owned());
        }
    })
}

impl Worker {
    /// `on_text` and `on_exit` run on reader threads: hand them to the UI thread yourself.
    pub fn start(
        program: &Path,
        args: &[String],
        envs: &[(String, String)],
        cwd: &Path,
        on_text: impl Fn(String) + Send + Sync + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> std::io::Result<Worker> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let on_text: Arc<dyn Fn(String) + Send + Sync> = Arc::new(on_text);
        let a = pump(out, on_text.clone());
        let b = pump(err, on_text);
        let child = Arc::new(Mutex::new(child));
        let waiter = child.clone();
        std::thread::spawn(move || {
            // the readers end when the process closed its pipes; then collect the exit code
            let _ = a.join();
            let _ = b.join();
            let code = loop {
                if let Ok(Some(status)) = waiter.lock().try_wait() {
                    break status.code().unwrap_or(1);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            on_exit(code);
        });
        Ok(Worker { child, stdin })
    }

    pub fn write_line(&mut self, text: &str) {
        if let Some(s) = self.stdin.as_mut() {
            let _ = s.write_all(format!("{text}\n").as_bytes());
            let _ = s.flush();
        }
    }

    pub fn kill(&self) {
        let _ = self.child.lock().kill();
    }

    /// Ask it to stop: closes its input first (a run waiting for an answer ends), then kills
    /// after `grace` if still running. The Rust worker has no signal handler, so 停止 = end it.
    pub fn stop(&mut self, grace: std::time::Duration) {
        self.stdin = None;
        let child = self.child.clone();
        std::thread::spawn(move || {
            let until = std::time::Instant::now() + grace;
            while std::time::Instant::now() < until {
                if matches!(child.lock().try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let _ = child.lock().kill();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::Utf8;

    #[test]
    fn split_characters_wait() {
        let mut d = Utf8 { pending: Vec::new() };
        let bytes = "学习".as_bytes();
        assert_eq!(d.decode(&bytes[..2]), "");
        assert_eq!(d.decode(&bytes[2..4]), "学");
        assert_eq!(d.decode(&bytes[4..]), "习");
    }
}
