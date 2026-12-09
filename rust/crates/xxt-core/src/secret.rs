//! Account data at rest (same format as core/secret.py, so 1.3.x configs keep working):
//! secret fields of config.ini and cookies.txt are stored as `enc:v1:<base64>`.
//!
//! * Windows: DPAPI (current user), entropy `XueXiTongPlus/config`.
//! * Android: a 32-byte data key from the Keystore: AES-256-CTR (counter = nonce as a big-endian
//!   integer) + HMAC-SHA256 over nonce||ciphertext.
//! * Neither: values stay plain text.
//!
//! A value that cannot be decrypted (copied from another computer / account) reads as empty.

use crate::config::Ini;
use base64::Engine;
use hmac::{Hmac, Mac};
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const PREFIX: &str = "enc:v1:";
pub const KEY_ENV: &str = "XXTPLUS_DATA_KEY";
#[cfg_attr(not(windows), allow(dead_code))]
const ENTROPY: &[u8] = b"XueXiTongPlus/config";

pub const SECRET_KEYS: [(&str, &[&str]); 3] = [
    ("common", &["username", "password"]),
    ("tiku", &["tokens", "key", "siliconflow_key", "vision_key", "backup_providers"]),
    ("notification", &["url", "tg_chat_id"]),
];

static DATA_KEY: Lazy<RwLock<Option<[u8; 32]>>> = Lazy::new(|| RwLock::new(None));

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SecretError(pub String);

/// Android: the Keystore-wrapped data key (hex). Empty clears it.
pub fn set_data_key(hex_key: &str) {
    *DATA_KEY.write() = parse_key(hex_key);
}

fn parse_key(raw: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(raw.trim()).ok()?;
    bytes.try_into().ok()
}

fn data_key() -> Option<[u8; 32]> {
    if let Some(k) = *DATA_KEY.read() {
        return Some(k);
    }
    std::env::var(KEY_ENV).ok().and_then(|v| parse_key(&v))
}

/// "key", "dpapi" or "" (plain text).
pub fn backend() -> &'static str {
    if data_key().is_some() {
        "key"
    } else if cfg!(windows) {
        "dpapi"
    } else {
        ""
    }
}

pub fn available() -> bool {
    !backend().is_empty()
}

pub fn is_protected(value: &str) -> bool {
    value.starts_with(PREFIX)
}

type Aes256Ctr = ctr::Ctr128BE<aes::Aes256>;

fn ctr_apply(key: &[u8; 32], nonce: &[u8], data: &mut [u8]) {
    use ctr::cipher::{KeyIvInit, StreamCipher};
    let mut c = Aes256Ctr::new(key.into(), nonce.into());
    c.apply_keystream(data);
}

fn sub_keys(key: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let enc: [u8; 32] = Sha256::digest([key.as_slice(), b"enc"].concat()).into();
    let mac: [u8; 32] = Sha256::digest([key.as_slice(), b"mac"].concat()).into();
    (enc, mac)
}

pub fn keyed_protect(key: &[u8; 32], data: &[u8]) -> Vec<u8> {
    let (enc, mac_key) = sub_keys(key);
    let nonce: [u8; 16] = rand::random();
    let mut body = nonce.to_vec();
    let mut ct = data.to_vec();
    ctr_apply(&enc, &nonce, &mut ct);
    body.extend_from_slice(&ct);
    let mut mac = Hmac::<Sha256>::new_from_slice(&mac_key).expect("hmac");
    mac.update(&body);
    body.extend_from_slice(&mac.finalize().into_bytes());
    body
}

pub fn keyed_unprotect(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>, SecretError> {
    let (enc, mac_key) = sub_keys(key);
    if data.len() < 48 {
        return Err(SecretError("too short".into()));
    }
    let (body, tag) = data.split_at(data.len() - 32);
    let mut mac = Hmac::<Sha256>::new_from_slice(&mac_key).expect("hmac");
    mac.update(body);
    mac.verify_slice(tag)
        .map_err(|_| SecretError("wrong key or damaged value".into()))?;
    let mut pt = body[16..].to_vec();
    ctr_apply(&enc, &body[..16], &mut pt);
    Ok(pt)
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, SecretError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let source = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &source,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 {
        return Err(SecretError(format!("DPAPI error {}", std::io::Error::last_os_error())));
    }
    let result = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe {
        LocalFree(out.pbData as _);
    }
    Ok(result)
}

#[cfg(not(windows))]
fn dpapi(_data: &[u8], _protect: bool) -> Result<Vec<u8>, SecretError> {
    Err(SecretError("no DPAPI".into()))
}

pub fn protect(value: &str) -> String {
    if value.is_empty() || is_protected(value) {
        return value.to_string();
    }
    let raw = match backend() {
        "key" => keyed_protect(&data_key().unwrap(), value.as_bytes()),
        "dpapi" => match dpapi(value.as_bytes(), true) {
            Ok(r) => r,
            Err(_) => return value.to_string(),
        },
        _ => return value.to_string(),
    };
    format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(raw))
}

pub fn unprotect(value: &str) -> Result<String, SecretError> {
    if !is_protected(value) {
        return Ok(value.to_string());
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&value[PREFIX.len()..])
        .map_err(|_| SecretError("damaged value".into()))?;
    let data = match backend() {
        "key" => keyed_unprotect(&data_key().unwrap(), &raw)?,
        "dpapi" => dpapi(&raw, false)?,
        _ => return Err(SecretError("no key on this system".into())),
    };
    String::from_utf8(data).map_err(|_| SecretError("damaged value".into()))
}

pub fn reveal(value: &str) -> String {
    unprotect(value).unwrap_or_default()
}

pub fn is_secret(section: &str, key: &str) -> bool {
    let key = key.to_lowercase();
    SECRET_KEYS.iter().any(|(s, keys)| *s == section && keys.contains(&key.as_str()))
}

/// Decrypt secret fields in place; returns "section.key" of the ones that could not be read.
pub fn decrypt_config(ini: &mut Ini) -> Vec<String> {
    let mut unreadable = Vec::new();
    for (section, keys) in SECRET_KEYS {
        for key in keys {
            let Some(value) = ini.get(section, key).map(str::to_string) else {
                continue;
            };
            if !is_protected(&value) {
                continue;
            }
            match unprotect(&value) {
                Ok(v) => ini.set(section, key, &v),
                Err(_) => {
                    ini.set(section, key, "");
                    unreadable.push(format!("{section}.{key}"));
                }
            }
        }
    }
    unreadable
}

pub fn read_config(path: &Path) -> Ini {
    let mut ini = Ini::load_or_default(path);
    decrypt_config(&mut ini);
    ini
}

pub fn encrypted_copy(ini: &Ini) -> Ini {
    let mut out = Ini::new();
    for section in ini.sections().map(str::to_string).collect::<Vec<_>>() {
        out.add_section(&section);
        for (k, v) in ini.items(&section) {
            let v = if is_secret(&section, &k) { protect(&v) } else { v };
            out.set(&section, &k, &v);
        }
    }
    out
}

pub fn write_config(ini: &Ini, path: &Path) -> std::io::Result<()> {
    encrypted_copy(ini).save(path)
}

pub fn needs_migration(path: &Path) -> bool {
    if !available() || !path.exists() {
        return false;
    }
    let raw = Ini::load_or_default(path);
    SECRET_KEYS.iter().any(|(section, keys)| {
        keys.iter().any(|k| {
            let v = raw.get(section, k).unwrap_or("");
            !v.is_empty() && !["xxx", "xxxxxx"].contains(&v.trim().to_lowercase().as_str()) && !is_protected(v)
        })
    })
}

pub fn migrate(path: &Path) -> bool {
    if !needs_migration(path) {
        return false;
    }
    let ini = read_config(path);
    write_config(&ini, path).is_ok()
}

pub fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, if text.is_empty() { String::new() } else { protect(text) })
}

pub fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).map(|c| reveal(c.trim())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyed_round_trip_and_tamper() {
        let key = [7u8; 32];
        let ct = keyed_protect(&key, "密码 abc".as_bytes());
        assert_eq!(keyed_unprotect(&key, &ct).unwrap(), "密码 abc".as_bytes());
        let mut bad = ct.clone();
        bad[20] ^= 1;
        assert!(keyed_unprotect(&key, &bad).is_err());
        assert!(keyed_unprotect(&[8u8; 32], &ct).is_err());
    }

    /// A value written by core/secret.py (pyaes CTR, counter from the nonce) decrypts here.
    #[test]
    fn python_compatible_ctr() {
        // python: key=bytes(range(32)); data=b"hello"; nonce=bytes(16) -> body computed below
        let key: [u8; 32] = core::array::from_fn(|i| i as u8);
        let (enc, mac_key) = sub_keys(&key);
        let nonce = [0u8; 16];
        let mut ct = b"hello".to_vec();
        ctr_apply(&enc, &nonce, &mut ct);
        let mut body = nonce.to_vec();
        body.extend_from_slice(&ct);
        let mut mac = Hmac::<Sha256>::new_from_slice(&mac_key).unwrap();
        mac.update(&body);
        body.extend_from_slice(&mac.finalize().into_bytes());
        assert_eq!(keyed_unprotect(&key, &body).unwrap(), b"hello");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip() {
        let v = protect("13800000000");
        assert!(v.starts_with(PREFIX));
        assert_eq!(unprotect(&v).unwrap(), "13800000000");
    }
}
