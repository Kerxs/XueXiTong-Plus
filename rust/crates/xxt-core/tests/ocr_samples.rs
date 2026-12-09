//! The 12 captcha samples must read exactly as ddddocr reads them (expected.json from make_ocr_samples.py).
use std::path::PathBuf;

#[test]
fn samples_read_like_ddddocr() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let model = root.join("../../../.venv/Lib/site-packages/ddddocr/common_old.onnx");
    if !model.exists() {
        eprintln!("skip: no ddddocr model at {}", model.display());
        return;
    }
    xxt_core::ocr::set_model_path(model);
    let dir = root.join("tests/fixtures/ocr");
    let expected: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
    assert!(expected.len() >= 10);
    for (name, text) in &expected {
        let png = std::fs::read(dir.join(name)).unwrap();
        assert_eq!(xxt_core::ocr::classify(&png).unwrap(), text.as_str().unwrap(), "{name}");
    }
}

/// The interpreter's raw output is ONNX Runtime's, bit for bit (fixtures/ocr_ort/make_fixtures.py), on
/// images where tract, used before, was off by up to 1.2.
#[test]
fn model_output_is_onnx_runtimes() {
    use sha2::Digest;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let model = root.join("../../../.venv/Lib/site-packages/ddddocr/common_old.onnx");
    if !model.exists() {
        eprintln!("skip: no ddddocr model at {}", model.display());
        return;
    }
    xxt_core::ocr::set_model_path(model);
    let dir = root.join("tests/fixtures/ocr_ort");
    let ort: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ort.json")).unwrap()).unwrap();
    let texts: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
    assert!(ort.len() >= 20);
    for (name, want) in &ort {
        let png = std::fs::read(dir.join(name)).unwrap();
        let (px, palette, alpha) = xxt_core::ocr::decode_png(&png).unwrap();
        let gray = xxt_core::ocr::preprocess(&px, palette, alpha);
        let (logits, shape) = xxt_core::ocr::native::logits(&gray).unwrap();
        assert_eq!(shape[0] as u64, want["steps"].as_u64().unwrap(), "{name}");
        let bytes: Vec<u8> = logits.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(
            hex::encode(sha2::Sha256::digest(&bytes)),
            want["sha256"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(xxt_core::ocr::classify(&png).unwrap(), texts[name].as_str().unwrap(), "{name}");
    }
}

#[test]
fn preprocessing_is_pillows() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(root.join("tests/fixtures/ocr_pre.json")).unwrap()).unwrap();
    for c in &cases {
        let png = b64.decode(c["png"].as_str().unwrap()).unwrap();
        let (px, palette, alpha) = xxt_core::ocr::decode_png(&png).unwrap();
        let got: Vec<u8> = xxt_core::ocr::preprocess(&px, palette, alpha).concat();
        let want = b64.decode(c["gray"].as_str().unwrap()).unwrap();
        assert_eq!(got, want, "{}", c["mode"]);
    }
}

/// The desktop ships the model as common_old.onnx.xz (xxt-pack); reading it gives the plain bytes.
#[cfg(windows)]
#[test]
fn xz_model_reads_like_the_plain_file() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let xz = dir.path().join("m.onnx.xz");
    let mut enc = liblzma::write::XzEncoder::new(std::fs::File::create(&xz).unwrap(), 6);
    enc.write_all(&data).unwrap();
    enc.finish().unwrap();
    assert_eq!(xxt_core::ocr::read_model(&xz).unwrap(), data);
    let plain = dir.path().join("m.onnx");
    std::fs::write(&plain, &data).unwrap();
    assert_eq!(xxt_core::ocr::read_model(&plain).unwrap(), data);
    let bad = dir.path().join("bad.onnx.xz");
    std::fs::write(&bad, b"not xz").unwrap();
    assert!(xxt_core::ocr::read_model(&bad).is_err());
}
