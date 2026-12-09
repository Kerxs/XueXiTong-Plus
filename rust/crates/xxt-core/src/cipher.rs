//! AES-128-CBC login encryption (api/cipher.py): key = IV = "u2oh6Vu^HWe4_AES", PKCS7, base64.

use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use base64::Engine;

pub const AES_KEY: &str = "u2oh6Vu^HWe4_AES";

pub fn encrypt(plaintext: &str) -> String {
    let key = AES_KEY.as_bytes();
    let enc = cbc::Encryptor::<aes::Aes128>::new(key.into(), key.into());
    let out = enc.encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_vector() {
        // python: AESCipher().encrypt(...)
        assert_eq!(super::encrypt("13800000000"), "ZBjZ8C7FsVyCJ12TKWWRSQ==");
        assert_eq!(super::encrypt("密码abc%"), "cxsZIsYqO24FY+oc8sX/RQ==");
    }
}
