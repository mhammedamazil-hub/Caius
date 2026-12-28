//! Encryption at rest on the phone. The 32-byte key is generated once on the device and kept
//! encrypted by Android Keystore. Values are sealed with AES-256-GCM and bound to the row they
//! belong to, so a value copied from one row will not open in another.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use caius_composio::byoa::{b64url, unb64url};
use rand::{RngCore, rngs::OsRng};

pub struct Vault {
    key: [u8; 32],
}

impl Vault {
    pub fn new(key: &[u8; 32]) -> Vault {
        Vault { key: *key }
    }

    fn place(&self, kind: &str, id: &str) -> String {
        format!("caius-local-device|{kind}|{id}")
    }

    pub fn seal(&self, kind: &str, id: &str, plain: &str) -> Result<String, String> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let aad = self.place(kind, id);
        let c = Aes256Gcm::new(&self.key.into());
        let data = c
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: plain.as_bytes(), aad: aad.as_bytes() })
            .map_err(|_| "could not encrypt".to_string())?;
        Ok(format!("v1.{}.{}", b64url(&nonce), b64url(&data)))
    }

    pub fn unseal(&self, kind: &str, id: &str, sealed: &str) -> Option<String> {
        let (nonce, data) = sealed.strip_prefix("v1.")?.split_once('.')?;
        let (nonce, data) = (unb64url(nonce).filter(|n| n.len() == 12)?, unb64url(data)?);
        let aad = self.place(kind, id);
        let c = Aes256Gcm::new(&self.key.into());
        let plain = c.decrypt(Nonce::from_slice(&nonce), Payload { msg: &data, aad: aad.as_bytes() }).ok()?;
        String::from_utf8(plain).ok()
    }
}

/// Ids and kinds that are safe to use in a file name on the device.
pub fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 160 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_only_open_in_their_own_place_with_the_right_key() {
        let v = Vault::new(&[5u8; 32]);
        let s = v.seal("ai", "1", "sk-ant-secret-key").unwrap();
        assert!(!s.contains("secret"));
        assert_eq!(v.unseal("ai", "1", &s).as_deref(), Some("sk-ant-secret-key"));
        assert_eq!(v.unseal("ai", "2", &s), None);
        assert_eq!(v.unseal("composio", "1", &s), None);
        assert_eq!(Vault::new(&[6u8; 32]).unseal("ai", "1", &s), None);
        let mut cut = s[..s.len() - 2].to_string();
        cut.push_str("AA");
        assert_eq!(v.unseal("ai", "1", &cut), None);
        assert!(safe_id("abc-123_") && !safe_id("../etc/passwd") && !safe_id(""));
    }
}
