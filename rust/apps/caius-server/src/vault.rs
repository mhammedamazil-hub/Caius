//! Secrets at rest. Each browser holds a random session secret in a cookie that scripts cannot
//! read. The key that opens a person's secrets is made from it, and the database only knows its
//! hash, so a copy of the database opens nothing.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use caius_composio::byoa::{b64url, unb64url};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};

pub struct Vault {
    /// Names the person in the database.
    pub owner: String,
    key: [u8; 32],
}

impl Vault {
    /// `session`: the 32 random bytes of the cookie. `pepper`: an optional secret of the server.
    pub fn open(session: &[u8], pepper: &str) -> Vault {
        let mut h = Sha256::new();
        h.update(b"caius owner");
        h.update(session);
        let mut key = [0; 32];
        // 32 bytes is always a valid length for this function.
        let _ = Hkdf::<Sha256>::new(Some(pepper.as_bytes()), session).expand(b"caius vault v1", &mut key);
        Vault { owner: b64url(&h.finalize()), key }
    }
    /// A sealed value belongs to its place: moved to another row, it does not open.
    fn place(&self, kind: &str, id: &str) -> String {
        format!("{}|{kind}|{id}", self.owner)
    }
    pub fn seal(&self, kind: &str, id: &str, nonce: [u8; 12], plain: &str) -> Option<String> {
        let aad = self.place(kind, id);
        let c = Aes256Gcm::new(&self.key.into());
        let sealed =
            c.encrypt(Nonce::from_slice(&nonce), Payload { msg: plain.as_bytes(), aad: aad.as_bytes() }).ok()?;
        Some(format!("v1.{}.{}", b64url(&nonce), b64url(&sealed)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_person_and_place_opens_a_secret() {
        let me = Vault::open(&[7; 32], "");
        let s = me.seal("ai", "1", [1; 12], "sk-secret").unwrap();
        assert!(!s.contains("secret"));
        assert_eq!(me.unseal("ai", "1", &s).as_deref(), Some("sk-secret"));
        assert_eq!(me.unseal("ai", "2", &s), None, "moved to another row");
        assert_eq!(Vault::open(&[8; 32], "").unseal("ai", "1", &s), None, "another person");
        assert_eq!(Vault::open(&[7; 32], "pepper").unseal("ai", "1", &s), None, "another server");
        assert_eq!(me.unseal("ai", "1", &format!("{}A", &s[..s.len() - 1])), None, "changed");
        assert_ne!(me.owner, Vault::open(&[8; 32], "").owner);
    }
}
