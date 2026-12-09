//! Captcha text recognition: ddddocr's `common_old.onnx` run by the `xxt-onnx` crate (pure Rust, the same on
//! the desktop and the phone, bit-identical to ONNX Runtime). Preprocessing is a port of android/tools/ocr_reference.py, which is
//! checked against Pillow pixel for pixel (tests/test_ocr_reference.py): resize to height 64 with
//! Pillow's LANCZOS fixed-point coefficients (palette images NEAREST, RGBA premultiplied), RGB -> L
//! with Pillow's formula, /255, CTC decode.

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::path::PathBuf;

const PRECISION_BITS: u32 = 32 - 8 - 2;
pub const TARGET_HEIGHT: usize = 64;

static CHARSET: Lazy<Vec<String>> = Lazy::new(|| {
    let v: serde_json::Value = serde_json::from_str(include_str!("../resource/ocr_charset.json")).unwrap_or_default();
    v["charset"]
        .as_array()
        .map(|a| a.iter().map(|c| c.as_str().unwrap_or("").to_string()).collect())
        .unwrap_or_default()
});

pub fn model_sha256() -> String {
    let v: serde_json::Value = serde_json::from_str(include_str!("../resource/ocr_charset.json")).unwrap_or_default();
    v["model_sha256"].as_str().unwrap_or("").to_string()
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * std::f64::consts::PI;
    x.sin() / x
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

fn coeffs(in_size: usize, out_size: usize) -> Vec<(usize, Vec<i64>)> {
    let scale = in_size as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = 3.0 * filterscale;
    let ss = 1.0 / filterscale;
    (0..out_size)
        .map(|xx| {
            let center = (xx as f64 + 0.5) * scale;
            let xmin = ((center - support + 0.5) as i64).max(0) as usize;
            let xmax = ((center + support + 0.5) as i64).min(in_size as i64) as usize - xmin;
            let mut w: Vec<f64> = (0..xmax).map(|x| lanczos((x as f64 + xmin as f64 - center + 0.5) * ss)).collect();
            let total: f64 = w.iter().sum();
            if total != 0.0 {
                w.iter_mut().for_each(|v| *v /= total);
            }
            let one = (1i64 << PRECISION_BITS) as f64;
            let ints = w
                .iter()
                .map(|&v| if v < 0.0 { (-0.5 + v * one) as i64 } else { (0.5 + v * one) as i64 })
                .collect();
            (xmin, ints)
        })
        .collect()
}

fn clip8(v: i64) -> i64 {
    (v >> PRECISION_BITS).clamp(0, 255)
}

type Plane = Vec<Vec<i64>>;

fn resample(channels: Vec<Plane>, width: usize, height: usize, out_w: usize, out_h: usize) -> Vec<Plane> {
    let mut channels = channels;
    if out_w != width {
        let cx = coeffs(width, out_w);
        channels = channels
            .into_iter()
            .map(|ch| {
                ch.iter()
                    .map(|row| {
                        cx.iter()
                            .map(|(xmin, k)| {
                                clip8(
                                    k.iter()
                                        .enumerate()
                                        .fold(1i64 << (PRECISION_BITS - 1), |acc, (i, w)| acc + row[xmin + i] * w),
                                )
                            })
                            .collect()
                    })
                    .collect()
            })
            .collect();
    }
    if out_h != height {
        let cy = coeffs(height, out_h);
        channels = channels
            .into_iter()
            .map(|ch| {
                cy.iter()
                    .map(|(ymin, k)| {
                        (0..out_w)
                            .map(|x| {
                                clip8(
                                    k.iter()
                                        .enumerate()
                                        .fold(1i64 << (PRECISION_BITS - 1), |acc, (i, w)| acc + ch[ymin + i][x] * w),
                                )
                            })
                            .collect()
                    })
                    .collect()
            })
            .collect();
    }
    channels
}

fn steps(in_size: usize, out_size: usize) -> Vec<usize> {
    let scale = in_size as f64 / out_size as f64;
    let mut pos = scale * 0.5;
    (0..out_size)
        .map(|_| {
            let v = (pos as i64).clamp(0, in_size as i64 - 1) as usize;
            pos += scale;
            v
        })
        .collect()
}

fn mul255(v: i64, a: i64) -> i64 {
    let t = v * a + 128;
    ((t >> 8) + t) >> 8
}

/// The grayscale 64-high image ddddocr feeds the model (0..255), `pixels` as RGBA rows.
pub fn preprocess(pixels: &[Vec<[u8; 4]>], palette: bool, has_alpha: bool) -> Vec<Vec<u8>> {
    let height = pixels.len();
    let width = pixels.first().map_or(0, Vec::len);
    if width == 0 {
        return Vec::new();
    }
    let out_w = (width as f64 * (TARGET_HEIGHT as f64 / height as f64)) as usize;
    let out_h = TARGET_HEIGHT;
    let plane = |c: usize| -> Plane { pixels.iter().map(|row| row.iter().map(|p| p[c] as i64).collect()).collect() };
    let (r, g, b) = (plane(0), plane(1), plane(2));
    let (r, g, b) = if (out_w, out_h) == (width, height) {
        (r, g, b)
    } else if palette {
        let (xs, ys) = (steps(width, out_w), steps(height, out_h));
        let near = |ch: &Plane| -> Plane { ys.iter().map(|&y| xs.iter().map(|&x| ch[y][x]).collect()).collect() };
        (near(&r), near(&g), near(&b))
    } else if has_alpha {
        let a = plane(3);
        let pre = |c: &Plane| -> Plane {
            (0..height)
                .map(|y| (0..width).map(|x| mul255(c[y][x], a[y][x])).collect())
                .collect()
        };
        let mut out = resample(vec![pre(&r), pre(&g), pre(&b), a.clone()], width, height, out_w, out_h);
        let a = out.pop().unwrap();
        let unmul = |c: &Plane| -> Plane {
            (0..out_h)
                .map(|y| {
                    (0..out_w)
                        .map(|x| {
                            if a[y][x] == 0 || a[y][x] == 255 {
                                c[y][x]
                            } else {
                                (255 * c[y][x] / a[y][x]).min(255)
                            }
                        })
                        .collect()
                })
                .collect()
        };
        (unmul(&out[0]), unmul(&out[1]), unmul(&out[2]))
    } else {
        let mut out = resample(vec![r, g, b], width, height, out_w, out_h);
        let b = out.pop().unwrap();
        let g = out.pop().unwrap();
        let r = out.pop().unwrap();
        (r, g, b)
    };
    (0..out_h)
        .map(|y| {
            (0..out_w)
                .map(|x| ((r[y][x] * 19595 + g[y][x] * 38470 + b[y][x] * 7471 + 0x8000) >> 16) as u8)
                .collect()
        })
        .collect()
}

pub fn ctc_decode(indices: &[usize]) -> String {
    let charset = &*CHARSET;
    let mut out = String::new();
    let mut prev = None;
    for &i in indices {
        if Some(i) != prev && i != 0 && i < charset.len() {
            out.push_str(&charset[i]);
        }
        prev = Some(i);
    }
    out
}

/// Decoded PNG as RGBA rows, plus (palette image, has alpha) as Pillow would see the mode.
pub fn decode_png(data: &[u8]) -> Result<(Vec<Vec<[u8; 4]>>, bool, bool), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let source = reader.info().color_type;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("验证码图片太大")?];
    let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (ct, _) = reader.output_color_type();
    let n = ct.samples();
    let rows = (0..h)
        .map(|y| {
            let line = &buf[y * frame.line_size..];
            (0..w)
                .map(|x| {
                    let p = &line[x * n..x * n + n];
                    match ct {
                        png::ColorType::Grayscale => [p[0], p[0], p[0], 255],
                        png::ColorType::GrayscaleAlpha => [p[0], p[0], p[0], p[1]],
                        png::ColorType::Rgb => [p[0], p[1], p[2], 255],
                        _ => [p[0], p[1], p[2], p[3]],
                    }
                })
                .collect()
        })
        .collect();
    let palette = source == png::ColorType::Indexed;
    let alpha = matches!(source, png::ColorType::Rgba | png::ColorType::GrayscaleAlpha);
    Ok((rows, palette, alpha))
}

static MODEL_PATH: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

/// Where common_old.onnx is. Both apps ship it xz-compressed, `ocr/common_old.onnx.xz` (6.1 MB
/// instead of 13, and less than Deflate's 6.5 in the zip and the APK): the desktop next to the exe,
/// the phone copies it out of the APK (TaskBridge.kt) and passes the path.
pub fn set_model_path(p: PathBuf) {
    *MODEL_PATH.lock() = Some(p);
}

pub fn model_path() -> Option<PathBuf> {
    if let Some(p) = MODEL_PATH.lock().clone() {
        return Some(p);
    }
    if let Some(p) = std::env::var_os("XXTPLUS_OCR_MODEL") {
        return Some(PathBuf::from(p));
    }
    let dir = std::env::current_exe().ok()?.parent()?.join("ocr");
    ["common_old.onnx.xz", "common_old.onnx"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.exists())
}

/// The model file's bytes; `.xz` files are unpacked in memory.
pub fn read_model(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| format!("读取验证码识别模型失败：{e}"))?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xz")) {
        #[cfg(any(windows, target_os = "android"))]
        {
            use std::io::Read;
            let mut out = Vec::with_capacity(16 << 20);
            liblzma::read::XzDecoder::new(&data[..])
                .read_to_end(&mut out)
                .map_err(|e| format!("验证码识别模型已损坏：{e}"))?;
            return Ok(out);
        }
        #[cfg(not(any(windows, target_os = "android")))]
        return Err("这个版本不能读取压缩的验证码识别模型".into());
    }
    Ok(data)
}

#[cfg(feature = "ocr")]
pub mod native {
    use super::*;
    use std::sync::Arc;
    use xxt_onnx::{Model, Tensor};

    static MODEL: Lazy<Mutex<Option<Arc<Model>>>> = Lazy::new(|| Mutex::new(None));

    fn model() -> Result<Arc<Model>, String> {
        let mut guard = MODEL.lock();
        if let Some(m) = guard.as_ref() {
            return Ok(m.clone());
        }
        let path = model_path().ok_or("找不到验证码识别模型")?;
        let bytes = read_model(&path)?;
        let m = Arc::new(Model::parse(&bytes)?);
        *guard = Some(m.clone());
        Ok(m)
    }

    /// The model's raw output for a preprocessed image (gray rows, 64 high): (values, shape).
    pub fn logits(gray: &[Vec<u8>]) -> Result<(Vec<f32>, Vec<usize>), String> {
        let w = gray.first().map_or(0, Vec::len);
        if w == 0 {
            return Err("验证码图片为空".into());
        }
        let input: Vec<f32> = gray.iter().flat_map(|row| row.iter().map(|&p| p as f32 / 255.0)).collect();
        let out = model()?.run(Tensor::f32(vec![1, 1, gray.len(), w], input))?;
        let shape = out.shape.clone();
        Ok((out.floats()?.to_vec(), shape))
    }

    pub fn classify(png: &[u8]) -> Result<String, String> {
        let (px, palette, alpha) = decode_png(png)?;
        let gray = preprocess(&px, palette, alpha);
        let (v, shape) = logits(&gray)?;
        if shape.len() != 3 {
            return Err(format!("模型输出形状不对：{shape:?}"));
        }
        // [T, 1, C] or [1, T, C]: either way rows of C classes in time order
        let classes = shape[2];
        let idx: Vec<usize> = v
            .chunks(classes.max(1))
            .map(|row| {
                let mut best = (0usize, f32::NEG_INFINITY);
                for (c, &x) in row.iter().enumerate() {
                    if x > best.1 {
                        best = (c, x);
                    }
                }
                best.0
            })
            .collect();
        Ok(ctc_decode(&idx))
    }

    pub fn available() -> bool {
        MODEL.lock().is_some() || model_path().is_some_and(|p| p.exists())
    }
}

#[cfg(feature = "ocr")]
pub use native::{available, classify};

#[cfg(not(feature = "ocr"))]
pub fn classify(_png: &[u8]) -> Result<String, String> {
    Err("这个版本没有验证码识别".into())
}

#[cfg(not(feature = "ocr"))]
pub fn available() -> bool {
    false
}
