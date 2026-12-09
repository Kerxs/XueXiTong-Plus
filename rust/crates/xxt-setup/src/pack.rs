//! Release packer (build_windows.ps1 calls it after `cargo build --release`):
//!
//! `xxt-pack --release <target\release> --repo <repo root> --out <dist> --version <x.y.z> [--ocr-model <common_old.onnx>]`
//!
//! * `dist\学习通PLUS\` — 学习通PLUS.exe (the window and, with `--worker`, the task process),
//!   卸载学习通PLUS.exe (the small xxt-uninstall launcher), ocr\common_old.onnx, LICENSE.txt,
//!   README.txt, THIRD_PARTY_NOTICES.md, PRIVACY.md
//!   (ocr\common_old.onnx.xz: the captcha model xz-compressed, unpacked in memory by xxt_core::ocr)
//! * `dist\XueXiTong-Plus-Windows-<ver>.zip` — that folder (portable copy, Deflate)
//! * `dist\XueXiTong-Plus-Setup-<ver>.exe` — the launcher (xxt-setup-stub) with the payload appended:
//!   the setup program (xxt-setup.exe) first, then the folder, in one solid stream (see payload.rs)
//!
//! File names stay ASCII (GitHub drops other characters from release asset names).

use std::io::Write;
use std::path::{Path, PathBuf};
use xxt_winsetup as ws;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn fail(msg: &str) -> ! {
    eprintln!("xxt-pack: {msg}");
    std::process::exit(1);
}

fn copy(from: &Path, to: &Path) {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display())));
    }
    std::fs::copy(from, to).unwrap_or_else(|e| fail(&format!("{} -> {}: {e}", from.display(), to.display())));
}

/// Zopfli: still plain Deflate (every unzip tool, Explorer included, opens it), about 5% smaller than
/// zlib's level 9 and much slower to write. Levels above 9 are zopfli iterations.
const ZOPFLI_ITERATIONS: i64 = 15;

/// `to` = `from` as one .xz stream (preset 9e), the way ocr::read_model reads it.
fn xz_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    let data = std::fs::read(from)?;
    let mut enc = liblzma::write::XzEncoder::new(
        std::io::BufWriter::new(std::fs::File::create(to)?),
        9 | liblzma::stream::PRESET_EXTREME,
    );
    enc.write_all(&data)?;
    enc.finish()?.flush()
}

fn zip_folder(folder: &Path, root: &str, out: &Path) -> std::io::Result<()> {
    let f = std::fs::File::create(out)?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(ZOPFLI_ITERATIONS))
        .large_file(false);
    let mut files = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                stack.push(e.path());
            } else {
                files.push(e.path());
            }
        }
    }
    files.sort();
    for p in files {
        let rel = p.strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/");
        // already compressed: stored (Deflate would only make it bigger and take minutes)
        let opts = if rel.ends_with(".xz") {
            opts.compression_method(zip::CompressionMethod::Stored).compression_level(None)
        } else {
            opts
        };
        z.start_file(format!("{root}/{rel}"), opts)?;
        z.write_all(&std::fs::read(&p)?)?;
    }
    z.finish()?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let release = PathBuf::from(arg(&args, "--release").unwrap_or_else(|| fail("--release missing")));
    let repo = PathBuf::from(arg(&args, "--repo").unwrap_or_else(|| fail("--repo missing")));
    let out = PathBuf::from(arg(&args, "--out").unwrap_or_else(|| fail("--out missing")));
    let version = arg(&args, "--version").unwrap_or_else(|| fail("--version missing"));
    let model = arg(&args, "--ocr-model")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo.join(r".venv\Lib\site-packages\ddddocr\common_old.onnx"));
    if !model.exists() {
        fail(&format!("captcha model not found: {} (pass --ocr-model)", model.display()));
    }

    let folder = out.join(ws::APP_NAME);
    if folder.exists() {
        // only a folder this tool made before (it has the app exe and no install marker)
        if !folder.join(ws::APP_EXE).exists() || folder.join(ws::MARKER).exists() {
            fail(&format!(
                "{} exists and does not look like an earlier build; move it away first",
                folder.display()
            ));
        }
        std::fs::remove_dir_all(&folder).unwrap_or_else(|e| fail(&format!("{}: {e}", folder.display())));
    }
    copy(&release.join("xxt-desktop.exe"), &folder.join(ws::APP_EXE));
    copy(&release.join("xxt-uninstall.exe"), &folder.join(ws::UNINSTALL_EXE));
    xz_file(&model, &folder.join("ocr").join("common_old.onnx.xz")).unwrap_or_else(|e| fail(&format!("captcha model: {e}")));
    for (from, to) in [
        ("LICENSE", "LICENSE.txt"),
        ("README_DESKTOP.md", "README.txt"),
        ("THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md"),
        ("PRIVACY.md", "PRIVACY.md"),
    ] {
        copy(&repo.join(from), &folder.join(to));
    }
    println!("release folder: {}", folder.display());

    let zip_path = out.join(format!("XueXiTong-Plus-Windows-{version}.zip"));
    zip_folder(&folder, ws::APP_NAME, &zip_path).unwrap_or_else(|e| fail(&format!("zip: {e}")));
    println!("zip: {} ({:.1} MB)", zip_path.display(), mb(&zip_path));

    let setup = out.join(format!("XueXiTong-Plus-Setup-{version}.exe"));
    copy(&release.join("xxt-setup-stub.exe"), &setup);
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&setup)
        .unwrap_or_else(|e| fail(&e.to_string()));
    let (n, size) =
        ws::payload::build(&folder, Some(&release.join("xxt-setup.exe")), &mut f).unwrap_or_else(|e| fail(&format!("payload: {e}")));
    drop(f);
    println!(
        "setup: {} ({:.1} MB; {n} files, {:.1} MB installed)",
        setup.display(),
        mb(&setup),
        size as f64 / 1048576.0
    );
}

fn mb(p: &Path) -> f64 {
    std::fs::metadata(p).map(|m| m.len() as f64 / 1048576.0).unwrap_or(0.0)
}
