//! Unsent text from every box the person types into (the composer, Ask Kyma,
//! Create fields, notes, wishes). Kept in `drafts.json` in the app-data
//! folder so a crash or a quit does not lose it; the webview's own storage
//! flushes lazily and can drop the last seconds of typing.
//!
//! Each write replaces the file whole: written to a temp file, synced, then
//! renamed over the old one, so a crash mid-write leaves the previous copy.
//! A draft is removed when its box is sent, saved or emptied.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Drafts untouched this long are dropped at startup.
const KEEP_DAYS: i64 = 90;
/// Longest draft kept, in bytes; longer text is cut at a char boundary.
const MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    /// What the box held when the person started typing (a saved field's
    /// value). A draft is only put back while the box still starts from
    /// this, so an edit saved elsewhere since is never overwritten.
    #[serde(default)]
    pub base: String,
    /// RFC 3339, last write.
    pub at: String,
}

/// One change from the screen: `text: None` removes the draft.
#[derive(Debug, Clone, Deserialize)]
pub struct DraftChange {
    pub key: String,
    pub text: Option<String>,
    #[serde(default)]
    pub base: String,
}

#[derive(Default, Serialize, Deserialize)]
struct DraftFile {
    version: u32,
    drafts: BTreeMap<String, Draft>,
}

pub struct DraftsState {
    /// None: kept in memory only (a `KYMA_GUI_SCENARIO` boot).
    path: Option<PathBuf>,
    drafts: Mutex<BTreeMap<String, Draft>>,
}

impl DraftsState {
    /// Read `drafts.json` from `dir`, dropping drafts older than KEEP_DAYS.
    /// A missing or unreadable file starts empty (an unreadable one is kept
    /// aside as `drafts.json.bad` rather than overwritten).
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("drafts.json");
        let mut drafts = BTreeMap::new();
        if let Ok(raw) = fs::read_to_string(&path) {
            match serde_json::from_str::<DraftFile>(&raw) {
                Ok(f) => drafts = f.drafts,
                Err(e) => {
                    log::warn!("[drafts] drafts.json unreadable ({e}); kept as drafts.json.bad");
                    let _ = fs::rename(&path, dir.join("drafts.json.bad"));
                }
            }
        }
        let cutoff = chrono::Utc::now() - chrono::Duration::days(KEEP_DAYS);
        drafts.retain(|_, d: &mut Draft| {
            chrono::DateTime::parse_from_rfc3339(&d.at).map(|t| t >= cutoff).unwrap_or(false)
        });
        Self { path: Some(path), drafts: Mutex::new(drafts) }
    }

    /// No drafts read and none written: a scripted GUI run neither starts
    /// from the person's unsent text nor leaves its own behind.
    pub fn in_memory() -> Self {
        Self { path: None, drafts: Mutex::new(BTreeMap::new()) }
    }

    pub fn all(&self) -> Result<BTreeMap<String, Draft>, String> {
        Ok(self.drafts.lock().map_err(|e| e.to_string())?.clone())
    }

    /// Apply the changes, then write the file once.
    pub fn apply(&self, changes: Vec<DraftChange>) -> Result<(), String> {
        let mut drafts = self.drafts.lock().map_err(|e| e.to_string())?;
        let at = chrono::Utc::now().to_rfc3339();
        for c in changes {
            match c.text {
                Some(text) if !text.is_empty() && text != c.base => {
                    drafts.insert(c.key, Draft { text: clip(text), base: c.base, at: at.clone() });
                }
                _ => {
                    drafts.remove(&c.key);
                }
            }
        }
        match &self.path {
            Some(path) => write_atomic(path, &DraftFile { version: 1, drafts: drafts.clone() }),
            None => Ok(()),
        }
    }
}

fn clip(mut text: String) -> String {
    if text.len() > MAX_BYTES {
        let mut end = MAX_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

fn write_atomic(path: &Path, file: &DraftFile) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_vec(file).map_err(|e| e.to_string())?;
    let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    f.write_all(&body).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kyma-drafts-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(key: &str, text: &str, base: &str) -> DraftChange {
        DraftChange { key: key.into(), text: Some(text.into()), base: base.into() }
    }

    #[test]
    fn in_memory_drafts_never_touch_disk() {
        let s = DraftsState::in_memory();
        s.apply(vec![put("composer:s1", "half a line", "")]).unwrap();
        assert_eq!(s.all().unwrap()["composer:s1"].text, "half a line");
        assert!(s.path.is_none());
    }

    #[test]
    fn survives_reopen() {
        let d = dir("reopen");
        let s = DraftsState::open(&d);
        s.apply(vec![put("composer:s1", "half a line", ""), put("ask:x", "who is she", "")]).unwrap();
        let again = DraftsState::open(&d);
        let all = again.all().unwrap();
        assert_eq!(all["composer:s1"].text, "half a line");
        assert_eq!(all.len(), 2);
        assert!(!d.join("drafts.json.tmp").exists());
    }

    #[test]
    fn empty_or_unchanged_removes() {
        let d = dir("remove");
        let s = DraftsState::open(&d);
        s.apply(vec![put("a", "x", ""), put("b", "edited", "saved")]).unwrap();
        s.apply(vec![put("a", "", ""), put("b", "saved", "saved")]).unwrap();
        assert!(s.all().unwrap().is_empty());
        s.apply(vec![put("c", "x", "")]).unwrap();
        s.apply(vec![DraftChange { key: "c".into(), text: None, base: String::new() }]).unwrap();
        assert!(DraftsState::open(&d).all().unwrap().is_empty());
    }

    #[test]
    fn old_drafts_dropped_and_bad_file_kept_aside() {
        let d = dir("old");
        let old = (chrono::Utc::now() - chrono::Duration::days(KEEP_DAYS + 1)).to_rfc3339();
        let mut drafts = BTreeMap::new();
        drafts.insert("old".to_string(), Draft { text: "x".into(), base: String::new(), at: old });
        write_atomic(&d.join("drafts.json"), &DraftFile { version: 1, drafts }).unwrap();
        assert!(DraftsState::open(&d).all().unwrap().is_empty());

        fs::write(d.join("drafts.json"), "{not json").unwrap();
        assert!(DraftsState::open(&d).all().unwrap().is_empty());
        assert!(d.join("drafts.json.bad").exists());
    }

    #[test]
    fn long_text_clipped_on_char_boundary() {
        let t = "é".repeat(MAX_BYTES);
        let c = clip(t);
        assert!(c.len() <= MAX_BYTES);
        assert!(c.is_char_boundary(c.len()));
    }
}
