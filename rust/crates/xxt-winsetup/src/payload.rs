//! The setup program's payload: the release folder, appended to the end of the setup exe
//! (installer/payload.py, same layout):
//!
//! `[header: UTF-8 JSON] [the files: one solid .tar.xz stream] [footer: MAGIC, header length, stream length]`
//!
//! One solid stream (similar files sorted next to each other, executables through the x86 filter,
//! 64 MB dictionary). The Python setup program could also "share" files it carried itself; the
//! Rust one carries nothing of the app, so `shared` is always empty (and refused if present).
//! A release folder can be given instead (`--payload <folder>`, development).
//!
//! Since 1.3.6 the setup exe is a small launcher (xxt-setup's `setup-stub`) and the setup program
//! itself is the stream's first entry, [`LAUNCHER`]: it shares most of its code (Slint, the core)
//! with 学习通PLUS.exe, so in one solid stream it costs almost nothing, where on its own it was
//! 12.5 MB uncompressed. The launcher unpacks only that entry ([`Payload::extract_launcher`]) and
//! runs it with `--payload <the setup exe>`; installing skips the entry. The header's `files` and
//! `size` count only the app's files.

use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 8] = b"XXTPLUS\x01";
/// The setup program inside the stream (never installed).
pub const LAUNCHER: &str = ".setup/xxt-setup.exe";
const FOOTER: u64 = 24;
const DICT: u32 = 64 * 1024 * 1024;

fn skip(rel: &str) -> bool {
    format!("/{rel}").contains("/objects-") || rel.ends_with(".obj")
}

/// A relative path with nothing odd in it (no root, drive, `..` or empty parts).
pub fn safe(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    !rel.is_empty()
        && !rel.starts_with('/')
        && !parts[0].contains(':')
        && !parts.iter().any(|p| p.is_empty() || *p == ".." || *p == ".")
        && !rel.contains('\\')
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

fn walk(root: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                if !skip(&rel) {
                    out.push((rel, p));
                }
            }
        }
    }
    Ok(out)
}

fn ext(rel: &str) -> String {
    Path::new(rel)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn name(rel: &str) -> String {
    Path::new(rel)
        .file_name()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Write the payload for `release` to `out` (which may already hold the setup exe: appended),
/// with `setup` (the setup program) first in the stream when given. Returns (files, bytes) of the app.
pub fn build(release: &Path, setup: Option<&Path>, out: &mut File) -> io::Result<(usize, u64)> {
    let mut files = walk(release)?;
    // similar files next to each other compress better: by extension, then by name
    files.sort_by(|a, b| (ext(&a.0), name(&a.0), &a.0).cmp(&(ext(&b.0), name(&b.0), &b.0)));
    let mut total = 0;
    for (_, p) in &files {
        total += std::fs::metadata(p)?.len();
    }
    let count = files.len();
    if let Some(s) = setup {
        files.insert(0, (LAUNCHER.to_string(), s.to_path_buf()));
    }
    let head = serde_json::to_vec(&json!({"format": 1, "files": count, "size": total, "shared": [], "launcher": setup.is_some()}))?;
    out.seek(SeekFrom::End(0))?;
    out.write_all(&head)?;
    let start = out.stream_position()?;
    {
        let mut opts = liblzma::stream::LzmaOptions::new_preset(9 | liblzma::stream::PRESET_EXTREME).map_err(io::Error::other)?;
        opts.dict_size(DICT);
        let mut filters = liblzma::stream::Filters::new();
        filters.x86();
        filters.lzma2(&opts);
        let stream = liblzma::stream::Stream::new_stream_encoder(&filters, liblzma::stream::Check::Crc64).map_err(io::Error::other)?;
        let xz = liblzma::write::XzEncoder::new_stream(&mut *out, stream);
        let mut tar = tar::Builder::new(xz);
        tar.mode(tar::HeaderMode::Deterministic);
        for (rel, p) in &files {
            let mut h = tar::Header::new_gnu();
            h.set_size(std::fs::metadata(p)?.len());
            h.set_mode(0o644);
            h.set_entry_type(tar::EntryType::Regular);
            tar.append_data(&mut h, rel, File::open(p)?)?;
        }
        tar.into_inner()?.finish()?;
    }
    let end = out.stream_position()?;
    out.write_all(MAGIC)?;
    out.write_all(&(head.len() as u64).to_le_bytes())?;
    out.write_all(&(end - start).to_le_bytes())?;
    Ok((count, total))
}

enum Kind {
    Solid { start: u64, length: u64 },
    Folder,
}

/// What is appended to the setup exe (or a release folder given with --payload).
pub struct Payload {
    path: PathBuf,
    kind: Option<Kind>,
    /// bytes once installed
    pub size: u64,
    pub files: usize,
}

impl Payload {
    pub fn open(path: &Path) -> Payload {
        let mut p = Payload {
            path: path.to_path_buf(),
            kind: None,
            size: 0,
            files: 0,
        };
        if path.is_dir() {
            if let Ok(list) = walk(path) {
                p.files = list.len();
                p.size = list.iter().filter_map(|(_, f)| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
                p.kind = (p.files > 0).then_some(Kind::Folder);
            }
            return p;
        }
        let _ = p.read_footer();
        p
    }

    fn read_footer(&mut self) -> io::Result<()> {
        let mut f = File::open(&self.path)?;
        let end = f.seek(SeekFrom::End(0))?;
        if end < FOOTER {
            return Ok(());
        }
        f.seek(SeekFrom::Start(end - FOOTER))?;
        let mut foot = [0u8; 24];
        f.read_exact(&mut foot)?;
        let head_len = u64::from_le_bytes(foot[8..16].try_into().unwrap());
        let length = u64::from_le_bytes(foot[16..24].try_into().unwrap());
        if &foot[..8] != MAGIC || head_len == 0 || head_len > 64 << 20 || head_len + length + FOOTER > end {
            return Ok(());
        }
        f.seek(SeekFrom::Start(end - FOOTER - length - head_len))?;
        let mut head = vec![0u8; head_len as usize];
        f.read_exact(&mut head)?;
        let h: serde_json::Value = serde_json::from_slice(&head).map_err(io::Error::other)?;
        let shared = h["shared"].as_array().is_some_and(|a| !a.is_empty());
        self.files = h["files"].as_u64().unwrap_or(0) as usize;
        self.size = h["size"].as_u64().unwrap_or(0);
        if h["format"] == 1 && self.files > 0 && !shared {
            self.kind = Some(Kind::Solid {
                start: end - FOOTER - length,
                length,
            });
        }
        Ok(())
    }

    pub fn ok(&self) -> bool {
        self.kind.is_some()
    }

    fn stream(&self) -> Result<tar::Archive<liblzma::read::XzDecoder<BufReader<io::Take<File>>>>, String> {
        let Some(Kind::Solid { start, length }) = &self.kind else {
            return Err("安装包内容为空或已损坏。".into());
        };
        let mut f = File::open(&self.path).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(*start)).map_err(|e| e.to_string())?;
        let window = BufReader::with_capacity(1 << 20, f.take(*length));
        Ok(tar::Archive::new(liblzma::read::XzDecoder::new(window)))
    }

    /// Unpack the setup program (the stream's first entry, [`LAUNCHER`]) to `dest`.
    pub fn extract_launcher(&self, dest: &Path) -> Result<(), String> {
        let mut tar = self.stream()?;
        let mut entries = tar.entries().map_err(|e| format!("安装包已损坏：{e}"))?;
        let mut entry = entries
            .next()
            .ok_or("安装包已损坏：没有内容")?
            .map_err(|e| format!("安装包已损坏：{e}"))?;
        let rel = entry.path().map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        if rel != LAUNCHER || entry.header().entry_type() != tar::EntryType::Regular {
            return Err("安装包里没有安装程序。".into());
        }
        let mut out = File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        io::copy(&mut entry, &mut out).map_err(|e| format!("{}: {e}", dest.display()))?;
        out.sync_all().map_err(|e| e.to_string())
    }

    /// Write every file below `target`; `progress(fraction, file)`. Errors on anything that is off.
    pub fn extract(&self, target: &Path, progress: &mut dyn FnMut(f32, &str)) -> Result<(), String> {
        let total = self.size.max(1) as f32;
        let mut done = 0u64;
        let mut write = |rel: &str, src: &mut dyn Read, size: u64| -> Result<(), String> {
            if !safe(rel) {
                return Err(format!("安装包里有不正常的文件名：{rel}"));
            }
            let dest = target.join(rel.replace('/', "\\"));
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
            }
            let mut out = File::create(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            io::copy(src, &mut out).map_err(|e| format!("{rel}: {e}"))?;
            done += size;
            progress((done as f32 / total).min(1.0), rel);
            Ok(())
        };
        match &self.kind {
            None => Err("安装包内容为空或已损坏。".into()),
            Some(Kind::Folder) => {
                for (rel, p) in walk(&self.path).map_err(|e| e.to_string())? {
                    let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    write(&rel, &mut File::open(&p).map_err(|e| e.to_string())?, size)?;
                }
                Ok(())
            }
            Some(Kind::Solid { .. }) => {
                let mut tar = self.stream()?;
                for entry in tar.entries().map_err(|e| format!("安装包已损坏：{e}"))? {
                    let mut entry = entry.map_err(|e| format!("安装包已损坏：{e}"))?;
                    let rel = entry.path().map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                    if entry.header().entry_type() != tar::EntryType::Regular {
                        return Err(format!("安装包里有不正常的内容：{rel}"));
                    }
                    if rel == LAUNCHER {
                        // the setup program itself, not part of the app
                        io::copy(&mut entry, &mut io::sink()).map_err(|e| format!("安装包已损坏：{e}"))?;
                        continue;
                    }
                    let size = entry.size();
                    write(&rel, &mut entry, size)?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_then_extract_round_trip() {
        let src = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(src.path().join("assets")).unwrap();
        std::fs::write(src.path().join("学习通PLUS.exe"), b"MZ app".repeat(1000)).unwrap();
        std::fs::write(src.path().join("assets/icon.png"), b"png").unwrap();
        std::fs::write(src.path().join("x.obj"), b"skip").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let setup = dir.path().join("setup.exe");
        std::fs::write(&setup, b"MZ setup program").unwrap();
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&setup).unwrap();
        let (n, size) = build(src.path(), None, &mut f).unwrap();
        drop(f);
        assert_eq!(n, 2);
        let p = Payload::open(&setup);
        assert!(p.ok());
        assert_eq!((p.files, p.size), (2, size));
        let out = dir.path().join("out");
        let mut seen = vec![];
        p.extract(&out, &mut |_, r| seen.push(r.to_string())).unwrap();
        assert_eq!(std::fs::read(out.join("学习通PLUS.exe")).unwrap(), b"MZ app".repeat(1000));
        assert_eq!(std::fs::read(out.join("assets").join("icon.png")).unwrap(), b"png");
        assert!(!out.join("x.obj").exists());
        // the setup program without a payload / a damaged one
        std::fs::write(dir.path().join("plain.exe"), b"MZ").unwrap();
        assert!(!Payload::open(&dir.path().join("plain.exe")).ok());
        // a folder works for development
        assert!(Payload::open(src.path()).ok());
    }

    #[test]
    fn launcher_entry_comes_first_and_is_not_installed() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("学习通PLUS.exe"), b"MZ app".repeat(1000)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let setup_ui = dir.path().join("ui.exe");
        std::fs::write(&setup_ui, b"MZ setup ui".repeat(500)).unwrap();
        let setup = dir.path().join("setup.exe");
        std::fs::write(&setup, b"MZ stub").unwrap();
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&setup).unwrap();
        let (n, size) = build(src.path(), Some(&setup_ui), &mut f).unwrap();
        drop(f);
        assert_eq!((n, size), (1, 6000));
        let p = Payload::open(&setup);
        assert!(p.ok());
        assert_eq!((p.files, p.size), (1, 6000));
        let ui = dir.path().join("unpacked-ui.exe");
        p.extract_launcher(&ui).unwrap();
        assert_eq!(std::fs::read(&ui).unwrap(), b"MZ setup ui".repeat(500));
        let out = dir.path().join("out");
        let mut seen = vec![];
        p.extract(&out, &mut |_, r| seen.push(r.to_string())).unwrap();
        assert_eq!(seen, ["学习通PLUS.exe"]);
        assert!(!out.join(".setup").exists());
        // a payload without the setup program: the launcher refuses it
        let plain = dir.path().join("plain.exe");
        std::fs::write(&plain, b"MZ").unwrap();
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&plain).unwrap();
        build(src.path(), None, &mut f).unwrap();
        drop(f);
        assert!(Payload::open(&plain).extract_launcher(&dir.path().join("x.exe")).is_err());
    }

    #[test]
    fn odd_names_are_refused() {
        for bad in ["", "/abs", "C:/x", "a/../b", "a//b", "a\\b", "./a"] {
            assert!(!safe(bad), "{bad}");
        }
        assert!(safe("_internal/x.dll") && safe("学习通PLUS.exe"));
    }
}
