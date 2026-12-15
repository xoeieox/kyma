//! Character lineage (D-093, D-098): every edit of a card is a new
//! `character` row whose `parent_id` is the row it came from, so a character
//! is a chain of versions. Its root names the character; its head is the
//! version in the roster now. Sessions group and filter by character across
//! its versions (D-185).
//!
//! An import kept beside a same-named card ("keep both", D-101 twins) also
//! has a `parent_id`, but both rows stay active: that link is not a version,
//! so the walk stops there.

use std::collections::HashMap;

use rusqlite::{params, Connection};

struct Row {
    parent: Option<String>,
    active: bool,
    created_at: String,
}

/// Every character row's place in its lineage, read once.
pub struct Lineage {
    rows: HashMap<String, Row>,
}

impl Lineage {
    pub fn load(conn: &Connection) -> Result<Self, String> {
        let mut stmt = conn.prepare("SELECT id, parent_id, status, created_at FROM character").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![], |r| Ok((r.get::<_, String>(0)?, Row { parent: r.get(1)?, active: r.get::<_, String>(2)? == "active", created_at: r.get(3)? })))
            .map_err(|e| e.to_string())?
            .collect::<Result<HashMap<_, _>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(Self { rows })
    }

    /// The parent this row is a version of; `None` at the root or at a twin's link.
    fn up(&self, id: &str) -> Option<&str> {
        let row = self.rows.get(id)?;
        let parent = row.parent.as_deref()?;
        let twin = row.active && self.rows.get(parent).is_some_and(|p| p.active);
        (!twin).then_some(parent)
    }

    /// The character a version belongs to: its first version's id. An id
    /// that isn't a character row is its own root.
    pub fn root(&self, id: &str) -> String {
        let mut at = id;
        for _ in 0..self.rows.len() {
            match self.up(at) {
                Some(p) => at = p,
                None => break,
            }
        }
        at.to_string()
    }

    /// This version and the ones it came from, newest first, up to the root.
    pub fn chain(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut at = id;
        while let Some(p) = self.up(at) {
            if out.iter().any(|x| x == p) {
                break;
            }
            out.push(p.to_string());
            at = p;
        }
        out
    }

    /// Which version this is: 1 for the first.
    pub fn version(&self, id: &str) -> u32 {
        let mut n = 1;
        let mut at = id;
        while let Some(p) = self.up(at) {
            n += 1;
            at = p;
            if n as usize > self.rows.len() {
                break;
            }
        }
        n
    }

    /// Each character's version in the roster now, by root: its newest
    /// active row. A character with none active has no entry.
    pub fn heads(&self) -> HashMap<String, String> {
        let mut out: HashMap<String, (&str, &str)> = HashMap::new();
        for (id, r) in self.rows.iter().filter(|(_, r)| r.active) {
            let e = out.entry(self.root(id)).or_insert((id, &r.created_at));
            if r.created_at.as_str() > e.1 {
                *e = (id, &r.created_at);
            }
        }
        out.into_iter().map(|(root, (id, _))| (root, id.to_string())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lineage(rows: &[(&str, Option<&str>, &str, &str)]) -> Lineage {
        Lineage { rows: rows.iter().map(|(id, p, s, t)| (id.to_string(), Row { parent: p.map(str::to_string), active: *s == "active", created_at: t.to_string() })).collect() }
    }

    #[test]
    fn versions_share_a_root_and_the_head_is_the_active_one() {
        let l = lineage(&[("a1", None, "superseded", "1"), ("a2", Some("a1"), "superseded", "2"), ("a3", Some("a2"), "active", "3"), ("b", None, "active", "1")]);
        assert_eq!((l.root("a3"), l.root("a2"), l.root("b")), ("a1".into(), "a1".into(), "b".into()));
        assert_eq!((l.version("a1"), l.version("a3")), (1, 3));
        assert_eq!(l.heads().get("a1").map(String::as_str), Some("a3"));
        assert_eq!(l.root("gone"), "gone", "a missing row is its own character");
    }

    #[test]
    fn a_twin_kept_beside_its_namesake_is_its_own_character() {
        let l = lineage(&[("mara", None, "active", "1"), ("mara2", Some("mara"), "active", "2")]);
        assert_eq!(l.root("mara2"), "mara2");
        assert_eq!(l.heads().get("mara").map(String::as_str), Some("mara"));
        // An undo puts the original back: the newer version is still its version.
        let l = lineage(&[("o", None, "active", "1"), ("o2", Some("o"), "superseded", "2")]);
        assert_eq!(l.root("o2"), "o");
    }
}
