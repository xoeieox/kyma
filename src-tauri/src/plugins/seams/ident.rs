//! The install's one Seams identity: an Ed25519 keypair minted on this device.
//! The private seed lives in `identity.json` in Kyma's data folder, mode 0600,
//! and is never printed, logged or sent: only signatures and the public half
//! cross the wire. One identity per install; a second install is a second
//! identity. `node_key` is `key:ed25519:<base64 of the 32 public bytes>`, the
//! form node-one checks; the fingerprint is its first eight base64 characters.
//! This is a software key for a loopback test node, not a root key: nothing
//! here is a ceremony, a lease or a hardware token (those stay Erah's).

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ring::rand::SecureRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::canon;

pub const KEY_PREFIX: &str = "key:ed25519:";
const FILE: &str = "identity.json";
const WARNING: &str = "This file is your Seams identity. Anyone who holds it can sign as you, and nobody can take it back. Keep it somewhere private. Kyma never sends it anywhere; a node only ever sees what it signs. If you lose it, the work you deposited stays under a name you can no longer sign as.";

/// What is written to disk (and to a backup file).
#[derive(Serialize, Deserialize)]
struct OnDisk {
    v: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    warning: String,
    node_key: String,
    priv_b64: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    created_at: String,
}

/// The identity. The seed is private; there is no way to print it.
pub struct Identity {
    pub node_key: String,
    pub display_name: String,
    pub created_at: String,
    seed: [u8; 32],
}

/// What the screen may see: everything but the seed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Public {
    pub node_key: String,
    pub fingerprint: String,
    pub display_name: String,
    pub created_at: String,
    /// Where the private key lives on this device (a path, never its content).
    pub key_file: String,
}

pub fn fingerprint(node_key: &str) -> String {
    node_key.strip_prefix(KEY_PREFIX).map(|p| p.chars().take(8).collect()).unwrap_or_default()
}

fn pair(seed: &[u8; 32]) -> Result<Ed25519KeyPair, String> {
    Ed25519KeyPair::from_seed_unchecked(seed).map_err(|e| format!("not a usable Ed25519 seed: {e}"))
}

fn node_key_of(seed: &[u8; 32]) -> Result<String, String> {
    Ok(format!("{KEY_PREFIX}{}", B64.encode(pair(seed)?.public_key().as_ref())))
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().ok();
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

impl Identity {
    fn path(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// The identity in `dir`, if this install has one.
    pub fn load(dir: &Path) -> Result<Option<Identity>, String> {
        let p = Self::path(dir);
        if !p.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&p).map_err(|e| format!("could not read {}: {e}", p.display()))?;
        Self::parse(&text).map(Some)
    }

    fn parse(text: &str) -> Result<Identity, String> {
        let d: OnDisk = serde_json::from_str(text).map_err(|e| format!("not an identity file: {e}"))?;
        if d.v != 1 {
            return Err(format!("identity file version {} is not one this build reads", d.v));
        }
        let raw = B64.decode(d.priv_b64.trim()).map_err(|_| "the private key is not base64".to_string())?;
        let seed: [u8; 32] = raw.try_into().map_err(|_| "the private key is not 32 bytes".to_string())?;
        // The private half must be the pair of the public half the file claims.
        if node_key_of(&seed)? != d.node_key {
            return Err("the private key does not belong to the public key in the file".into());
        }
        Ok(Identity { node_key: d.node_key, display_name: d.display_name, created_at: d.created_at, seed })
    }

    /// Mint a new keypair on this device. One identity per install: this refuses when there is one.
    pub fn mint(dir: &Path, display_name: &str, now: &str) -> Result<Identity, String> {
        if Self::path(dir).exists() {
            return Err("This install already has a Seams identity. One install, one identity.".into());
        }
        let name = clean_name(display_name)?;
        let mut seed = [0u8; 32];
        ring::rand::SystemRandom::new().fill(&mut seed).map_err(|_| "the system could not give random bytes".to_string())?;
        let id = Identity { node_key: node_key_of(&seed)?, display_name: name, created_at: now.to_string(), seed };
        id.save(dir)?;
        Ok(id)
    }

    fn on_disk(&self, backup: bool) -> OnDisk {
        OnDisk {
            v: 1,
            kind: if backup { "kyma-seams-identity-backup".into() } else { String::new() },
            warning: if backup { WARNING.into() } else { String::new() },
            node_key: self.node_key.clone(),
            priv_b64: B64.encode(self.seed),
            display_name: self.display_name.clone(),
            created_at: self.created_at.clone(),
        }
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        write_private(&Self::path(dir), &(serde_json::to_string_pretty(&self.on_disk(false)).map_err(|e| e.to_string())? + "\n"))
    }

    pub fn set_name(&mut self, dir: &Path, name: &str) -> Result<(), String> {
        self.display_name = clean_name(name)?;
        self.save(dir)
    }

    pub fn public(&self, dir: &Path) -> Public {
        Public { node_key: self.node_key.clone(), fingerprint: fingerprint(&self.node_key), display_name: self.display_name.clone(), created_at: self.created_at.clone(), key_file: Self::path(dir).display().to_string() }
    }

    /// Sign a body in place: `sig` is the base64 Ed25519 signature over its canonical bytes.
    pub fn sign(&self, body: &mut Value) -> Result<(), String> {
        canon::check(body)?;
        let sig = pair(&self.seed)?.sign(&canon::signing_bytes(body));
        body.as_object_mut().ok_or("only an object can be signed")?.insert("sig".into(), Value::String(B64.encode(sig.as_ref())));
        Ok(())
    }

    /// A backup file: the same private key with a plain warning on top, mode 0600.
    pub fn backup_to(&self, path: &Path) -> Result<PathBuf, String> {
        write_private(path, &(serde_json::to_string_pretty(&self.on_disk(true)).map_err(|e| e.to_string())? + "\n"))?;
        Ok(path.to_path_buf())
    }

    /// Bring a backup in. With an identity already here this needs `replace`, and the old one is
    /// kept in `retired/` (never deleted), because losing a key cannot be undone.
    pub fn import_from(dir: &Path, file: &Path, replace: bool) -> Result<Identity, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
        let incoming = Self::parse(&text)?;
        if let Some(old) = Self::load(dir)? {
            if old.node_key == incoming.node_key {
                return Ok(old);
            }
            if !replace {
                return Err(format!("This install already has the identity {}. Importing {} would replace it; confirm to do that.", fingerprint(&old.node_key), fingerprint(&incoming.node_key)));
            }
            let keep = dir.join("retired").join(format!("{}.json", fingerprint(&old.node_key).replace(['/', '+'], "_")));
            write_private(&keep, &(serde_json::to_string_pretty(&old.on_disk(true)).map_err(|e| e.to_string())? + "\n"))?;
        }
        incoming.save(dir)?;
        Ok(incoming)
    }
}

fn clean_name(name: &str) -> Result<String, String> {
    let n: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let n: String = n.chars().filter(|c| !c.is_control()).take(40).collect();
    if n.is_empty() {
        Err("Pick a display name.".into())
    } else {
        Ok(n)
    }
}

/// Check a signature against the public half embedded in `node_key`.
pub fn verify(node_key: &str, signed: &[u8], sig_b64: &str) -> bool {
    let Some(p) = node_key.strip_prefix(KEY_PREFIX) else { return false };
    let (Ok(public), Ok(sig)) = (B64.decode(p), B64.decode(sig_b64)) else { return false };
    UnparsedPublicKey::new(&ED25519, public).verify(signed, &sig).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kyma-seams-ident-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_minted_key_has_the_node_key_shape_and_a_private_file() {
        let d = tmp("mint");
        let id = Identity::mint(&d, "  Vesna   of Ambrel ", "2026-11-06T00:00:00Z").unwrap();
        assert_eq!(id.display_name, "Vesna of Ambrel");
        assert_eq!(id.node_key.len(), KEY_PREFIX.len() + 44);
        assert!(id.node_key.ends_with('='));
        assert_eq!(fingerprint(&id.node_key).len(), 8);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(Identity::mint(&d, "Again", "now").is_err(), "one identity per install");
        let back = Identity::load(&d).unwrap().unwrap();
        assert_eq!(back.node_key, id.node_key);
    }

    #[test]
    fn a_signed_body_verifies_and_a_changed_one_does_not() {
        let d = tmp("sign");
        let id = Identity::mint(&d, "Sign", "now").unwrap();
        let mut b = json!({"op": "emit", "kind": "session-log", "node_key": id.node_key, "n": 1});
        id.sign(&mut b).unwrap();
        let sig = b["sig"].as_str().unwrap().to_string();
        assert!(verify(&id.node_key, &canon::signing_bytes(&b), &sig));
        b["n"] = json!(2);
        assert!(!verify(&id.node_key, &canon::signing_bytes(&b), &sig));
    }

    #[test]
    fn two_installs_are_two_identities() {
        let (a, b) = (tmp("a"), tmp("b"));
        let x = Identity::mint(&a, "One", "now").unwrap();
        let y = Identity::mint(&b, "Two", "now").unwrap();
        assert_ne!(x.node_key, y.node_key);
    }

    #[test]
    fn backup_and_import_round_trip_and_replace_keeps_the_old_key() {
        let (a, b) = (tmp("bk-a"), tmp("bk-b"));
        let x = Identity::mint(&a, "Keeper", "now").unwrap();
        let file = a.join("backup.json");
        x.backup_to(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Anyone who holds it can sign as you"));
        // another install brings it in
        let y = Identity::import_from(&b, &file, false).unwrap();
        assert_eq!(y.node_key, x.node_key);
        assert_eq!(y.display_name, "Keeper");
        // an install with a different identity refuses until told to replace, then retires the old one
        let c = tmp("bk-c");
        let z = Identity::mint(&c, "Other", "now").unwrap();
        assert!(Identity::import_from(&c, &file, false).is_err());
        let w = Identity::import_from(&c, &file, true).unwrap();
        assert_eq!(w.node_key, x.node_key);
        assert!(c.join("retired").join(format!("{}.json", fingerprint(&z.node_key).replace(['/', '+'], "_"))).exists());
        // a mismatched pair is refused
        let bad = text.replace("\"display_name\"", "\"x\"").replace(&x.node_key, &z.node_key);
        std::fs::write(a.join("bad.json"), bad).unwrap();
        assert!(Identity::import_from(&tmp("bk-d"), &a.join("bad.json"), false).is_err());
    }
}
