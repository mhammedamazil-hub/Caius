//! Files kept on the phone, inside the app's own private folder.
//! Nothing here is sent to a computer or to Caius.
use crate::vault::{Vault, safe_id};
use serde_json::{Value, json};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Store {
    pub root: PathBuf,
    pub vault: Vault,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

impl Store {
    pub fn open(root: PathBuf, key: &[u8; 32]) -> io::Result<Store> {
        for sub in ["vault", "state", "shared", "cowork"] {
            fs::create_dir_all(root.join(sub))?;
        }
        Ok(Store { vault: Vault::new(key), root })
    }

    fn secret_path(&self, kind: &str, id: &str) -> Option<PathBuf> {
        if safe_id(kind) && safe_id(id) {
            Some(self.root.join("vault").join(format!("{kind}__{id}.enc")))
        } else {
            None
        }
    }

    pub fn put_secret(&self, kind: &str, id: &str, plain: &str) -> Result<(), String> {
        let p = self.secret_path(kind, id).ok_or("bad id")?;
        let s = self.vault.seal(kind, id, plain)?;
        write_atomic(&p, s.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn get_secret(&self, kind: &str, id: &str) -> Option<String> {
        let p = self.secret_path(kind, id)?;
        let s = fs::read_to_string(p).ok()?;
        self.vault.unseal(kind, id, &s)
    }

    pub fn del_secret(&self, kind: &str, id: &str) {
        if let Some(p) = self.secret_path(kind, id) {
            let _ = fs::remove_file(p);
        }
    }

    pub fn list_secrets(&self, kind: &str) -> Vec<(String, String)> {
        let mut out = vec![];
        let Ok(rd) = fs::read_dir(self.root.join("vault")) else { return out };
        let prefix = format!("{kind}__");
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_prefix(&prefix).and_then(|n| n.strip_suffix(".enc")) else { continue };
            if let Some(v) = fs::read_to_string(e.path()).ok().and_then(|s| self.vault.unseal(kind, id, &s)) {
                out.push((id.to_string(), v));
            }
        }
        out
    }

    pub fn state_get(&self, id: &str) -> Option<String> {
        if !valid_ws(id) {
            return None;
        }
        fs::read_to_string(self.root.join("state").join(format!("{id}.json"))).ok()
    }

    pub fn state_put(&self, id: &str, raw: &str) -> Result<(), String> {
        if !valid_ws(id) {
            return Err("bad id".into());
        }
        if raw.len() > 4 * 1024 * 1024 {
            return Err("too large".into());
        }
        let clean = raw.replace("\\u0000", "");
        let v: Value = serde_json::from_str(&clean).map_err(|_| "not JSON".to_string())?;
        if !v.get("chats").is_some() {
            return Err("not a state".into());
        }
        write_atomic(&self.root.join("state").join(format!("{id}.json")), clean.as_bytes()).map_err(|e| e.to_string())
    }

    /// The chats this phone keeps. The most recently saved one is reused, so a new local address
    /// after a restart still opens the same chats. A new id is made only when none exists yet.
    pub fn workspace(&self) -> String {
        let newest = fs::read_dir(self.root.join("state"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().to_string_lossy().strip_suffix(".json")?.to_string();
                if !valid_ws(&id) {
                    return None;
                }
                Some((e.metadata().ok()?.modified().ok()?, id))
            })
            .max()
            .map(|(_, id)| id);
        newest.unwrap_or_else(caius_types::new_id)
    }

    pub fn publish(&self, source: &str, name: &str, kind: &str, body: &str) -> Result<Value, String> {
        if body.len() > 2 * 1024 * 1024 {
            return Err("too large".into());
        }
        let id: String = sha_id(source);
        let path = self.root.join("shared").join(format!("{id}.json"));
        if body.is_empty() {
            let _ = fs::remove_file(path);
            return Ok(json!({"id": Value::Null}));
        }
        let row = json!({"id": id, "name": name.chars().take(200).collect::<String>(), "kind": kind.chars().take(20).collect::<String>(), "body": body});
        write_atomic(&path, row.to_string().as_bytes()).map_err(|e| e.to_string())?;
        Ok(row)
    }

    pub fn published(&self, id: &str) -> Option<Value> {
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        fs::read_to_string(self.root.join("shared").join(format!("{id}.json")))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// A relative file inside the working folder on this device. No `..`, no absolute paths.
    pub fn cowork_path(&self, rel: &str) -> Result<PathBuf, String> {
        let rel = rel.trim();
        if rel.starts_with('/') || rel.starts_with('\\') {
            return Err("Only files inside the working folder can be used, by relative path.".into());
        }
        let rel = rel.trim_start_matches("./");
        if rel.is_empty() {
            return Err("Enter a path inside the working folder.".into());
        }
        if rel.split('/').any(|p| p.is_empty() || p == ".." || p.starts_with('.')) || rel.contains('\\') || rel.contains('\0') {
            return Err("Only files inside the working folder can be used.".into());
        }
        Ok(self.root.join("cowork").join(rel))
    }
}

fn sha_id(source: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(source.as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn valid_ws(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_states_and_files_stay_in_their_place() {
        let dir = std::env::temp_dir().join(format!("caius-store-{}", caius_types::new_id()));
        let s = Store::open(dir.clone(), &[9u8; 32]).unwrap();
        s.put_secret("ai", "p1", "my-key").unwrap();
        assert_eq!(s.get_secret("ai", "p1").as_deref(), Some("my-key"));
        assert!(fs::read_to_string(s.root.join("vault").join("ai__p1.enc")).unwrap().contains("v1."));
        let wid = "11111111-2222-4333-8444-555555555555";
        assert_eq!(s.state_get(wid), None);
        assert!(s.state_put(wid, r#"{"chats":[]}"#).is_ok());
        assert_eq!(s.state_get(wid).as_deref(), Some(r#"{"chats":[]}"#));
        assert!(s.state_put(wid, r#"{"a":1}"#).is_err());
        assert!(s.state_put("../x", r#"{"chats":[]}"#).is_err());
        for bad in ["../a", "/etc/passwd", "a/../../b", ".secret"] {
            assert!(s.cowork_path(bad).is_err(), "{bad}");
        }
        assert!(s.cowork_path("notes/today.md").is_ok());
        s.put_secret("ai", "../evil", "x").unwrap_err();
        fs::remove_dir_all(dir).ok();
    }
}
