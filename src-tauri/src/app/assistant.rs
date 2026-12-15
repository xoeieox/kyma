//! The built-in Kyma guide: a normal character card that ships with the app
//! and is added to the roster on first use. Its system prompt says how it
//! behaves; what it knows about the app is assembled at runtime from the
//! knowledge files and `changes.yaml` beside it (shipped inside the app, so
//! the notes always match the code). Also the test character, Odile, who
//! sits with the guide at the test table (guide_tests.rs).

use std::sync::OnceLock;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::library;

const CARD_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/kyma-assistant.json"));
/// Marks the row so it is found again however the person later edits it. The
/// canonical constant lives in the engine (it is the source name archive
/// refuses), aliased here so there is one source of truth.
pub const SOURCE_NAME: &str = crate::library::GUIDE_SOURCE_NAME;

const PARTNER_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/kyma-test-partner.json"));
pub const PARTNER_SOURCE: &str = crate::library::PARTNER_SOURCE_NAME;

/// What the guide knows about the app, one file per area. Update the file
/// for an area in the same commit that changes it (ARCHITECTURE.md §8).
const KNOWLEDGE: &[&str] = &[
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/play.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/chatting.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/dice.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/fights.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/bodies.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/trackers.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/powers.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/images.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/create.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/scenes.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/canon.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/backstage.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/settings.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/content.md")),
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/knowledge/testing.md")),
];

const CHANGES_YAML: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/assistant/changes.yaml"));

pub fn knowledge() -> String {
    KNOWLEDGE.iter().map(|k| k.trim()).collect::<Vec<_>>().join("\n\n")
}

/// One test of a change: what to try, and what the trace should show
/// (`expect`) or what to ask the person (`ask`), and the `checks` the
/// engine settles from the table's own record (the scenarios' grammar,
/// `verdicts.rs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSpec {
    #[serde(rename = "try")]
    pub try_: String,
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub ask: Option<String>,
    #[serde(default, skip_serializing)]
    pub checks: Vec<crate::verdicts::Check>,
}

/// One entry in `changes.yaml`, newest first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub date: String,
    pub commit: String,
    pub title: String,
    pub plain: String,
    #[serde(rename = "where")]
    pub where_: String,
    #[serde(default)]
    pub tests: Vec<TestSpec>,
    #[serde(default)]
    pub not_checked: Vec<String>,
}

pub fn changes() -> &'static [Change] {
    static C: OnceLock<Vec<Change>> = OnceLock::new();
    C.get_or_init(|| {
        let (all, problems) = read_changes(CHANGES_YAML);
        for p in problems {
            log::error!("[guide] changes.yaml: {p}");
        }
        all
    })
}

/// Read `changes.yaml`, keeping every entry that reads. An entry that
/// doesn't parse, or a test whose checks can't be read as written
/// (`verdicts::problems`), is left out with the reason, so one bad check
/// costs its own entry, not the guide's whole list. `checks: []` is a test
/// with no checks, the same as leaving the key out: the guide's word stands.
pub fn read_changes(yaml: &str) -> (Vec<Change>, Vec<String>) {
    let entries: Vec<serde_yaml::Value> = match serde_yaml::from_str(yaml) {
        Ok(v) => v,
        Err(e) => return (Vec::new(), vec![format!("doesn't parse: {e}")]),
    };
    let mut all = Vec::new();
    let mut problems = Vec::new();
    for (i, v) in entries.into_iter().enumerate() {
        let id = v.get("id").and_then(|x| x.as_str()).map_or_else(|| format!("entry {}", i + 1), str::to_string);
        let c: Change = match serde_yaml::from_value(v) {
            Ok(c) => c,
            Err(e) => {
                problems.push(format!("{id}: left out, it doesn't read: {e}"));
                continue;
            }
        };
        let bad: Vec<String> = c.tests.iter().enumerate().flat_map(|(n, t)| crate::verdicts::problems(&t.checks).into_iter().map(|p| (n, p)).collect::<Vec<_>>()).map(|(n, p)| format!("{id}#{}: {p}", n + 1)).collect();
        if bad.is_empty() {
            all.push(c);
        } else {
            problems.push(format!("{id}: left out, its checks can't be read: {}", bad.join("; ")));
        }
    }
    (all, problems)
}

/// The build a result or note was recorded on: the newest change's commit.
pub fn build() -> String {
    changes().first().map(|c| c.commit.clone()).unwrap_or_default()
}

/// The guide's character id, added to the roster the first time it's asked for.
pub fn ensure(conn: &Connection) -> Result<String, String> {
    ensure_card(conn, CARD_JSON, SOURCE_NAME)
}

/// The test character's id, added the same way.
pub fn ensure_partner(conn: &Connection) -> Result<String, String> {
    ensure_card(conn, PARTNER_JSON, PARTNER_SOURCE)
}

fn ensure_card(conn: &Connection, card_json: &str, source: &str) -> Result<String, String> {
    let found: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT id, card_json, parent_id FROM character WHERE source_name = ?1 AND status = 'active' ORDER BY created_at DESC LIMIT 1",
            params![source],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    // The guide as shipped is kept current when the app learns something new;
    // a guide the person edited (it has a parent) is theirs and stays as is.
    let shipped: serde_json::Value = serde_json::from_str(card_json).map_err(|e| e.to_string())?;
    match found {
        Some((id, json, parent)) if parent.is_some() || serde_json::from_str::<serde_json::Value>(&json).ok().as_ref() == Some(&shipped) => {
            return Ok(id)
        }
        Some((old, _, _)) => {
            let id = crate::create::insert_version(conn, &shipped, None, source, "active")?;
            crate::create::supersede(conn, &old, &id)?;
            return Ok(id);
        }
        None => {}
    }
    let card = library::parse_card(
        card_json.to_string(),
        "json",
        source.to_string(),
        card_json.as_bytes().to_vec(),
        None,
    )?;
    let out = library::import_parsed(conn, vec![card], None)?;
    out.added
        .first()
        .or(out.unchanged.first())
        .map(|r| r.id.clone())
        .ok_or_else(|| "Kyma's guide couldn't be added to the roster.".to_string())
}

/// At a test table (the guide plus someone else), the guide's id. A chat
/// with the guide alone is an ordinary chat: its lines are ordinary lines.
pub fn table_guide(conn: &Connection, cast: &[library::CardView]) -> Option<String> {
    if cast.len() < 2 {
        return None;
    }
    cast.iter().find(|c| is_guide(conn, &c.id)).map(|c| c.id.clone())
}

/// Whether a roster character is the built-in guide. Card system prompts
/// never enter chat (chat.rs), but the guide's is where its knowledge of the
/// app lives, so the guide's alone is sent.
pub fn is_guide(conn: &Connection, character_id: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM character WHERE id = ?1 AND source_name = ?2",
        params![character_id, SOURCE_NAME],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

/// At a test table, whether a player line is addressed to the guide: Kyma is
/// targeted on the strip, or the line starts with or names "Kyma".
pub fn is_aside(guide: Option<&str>, speaker: Option<&str>, line: &str) -> bool {
    let Some(g) = guide else { return false };
    if speaker == Some(g) {
        return true;
    }
    let first = line.trim_start().trim_start_matches(['(', '*', '"']).to_lowercase();
    first.starts_with("kyma") && !first[4..].starts_with(|c: char| c.is_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn card_parses_and_is_added_once() {
        let conn = db();
        let a = ensure(&conn).unwrap();
        let b = ensure(&conn).unwrap();
        assert_eq!(a, b);
        assert!(is_guide(&conn, &a));
        assert!(!is_guide(&conn, "someone-else"));
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM character WHERE source_name = ?1", params![SOURCE_NAME], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn an_older_shipped_guide_is_replaced_but_an_edited_one_is_kept() {
        let conn = db();
        let a = ensure(&conn).unwrap();
        conn.execute("UPDATE character SET card_json = '{}' WHERE id = ?1", params![a]).unwrap();
        let b = ensure(&conn).unwrap();
        assert_ne!(a, b);
        assert_eq!(ensure(&conn).unwrap(), b, "the replacement is current, so it stays");
        let status: String = conn.query_row("SELECT status FROM character WHERE id = ?1", params![a], |r| r.get(0)).unwrap();
        assert_eq!(status, "superseded");
        conn.execute("UPDATE character SET card_json = '{}', parent_id = ?2 WHERE id = ?1", params![b, a]).unwrap();
        assert_eq!(ensure(&conn).unwrap(), b);
    }

    #[test]
    fn guide_knows_the_roll_toggle_and_what_changed() {
        assert!(knowledge().contains("Roll toggle"));
        assert!(knowledge().contains("{curly braces}"));
        let (all, problems) = read_changes(CHANGES_YAML);
        assert!(problems.is_empty(), "changes.yaml: {problems:#?}");
        let c = all.as_slice();
        assert!(c.len() >= 5, "changes.yaml parses");
        for e in c {
            assert!(!e.title.is_empty() && !e.plain.is_empty(), "{} needs a title and plain words", e.id);
            for t in &e.tests {
                assert!(t.expect.is_some() || t.ask.is_some(), "{}: every test says what to expect or what to ask", e.id);
            }
            assert!(["table", "create", "backstage", "fight", "settings", "play"].contains(&e.where_.as_str()), "{}: where", e.id);
        }
        let mut ids: Vec<&str> = c.iter().map(|e| e.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), c.len(), "change ids are unique");
    }

    #[test]
    fn a_bad_entry_costs_itself_not_the_list() {
        let yaml = r#"
- {id: good, date: x, commit: c, title: T, plain: P, where: table, tests: [{try: a, expect: b, checks: [{id: k, why: w, block_has: "Holds "}]}]}
- {id: empty, date: x, commit: c, title: T, plain: P, where: table, tests: [{try: a, expect: b, checks: []}]}
- {id: hollow, date: x, commit: c, title: T, plain: P, where: table, tests: [{try: a, expect: b, checks: [{id: k, why: w, fight_has: []}]}]}
- {id: twice, date: x, commit: c, title: T, plain: P, where: table, tests: [{try: a, expect: b, checks: [{id: k, why: w, fight_has: [a], fight_lacks: b}]}]}
- {id: no-title, date: x, commit: c, plain: P, where: table}
"#;
        let (all, problems) = read_changes(yaml);
        assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["good", "empty"]);
        assert!(all[1].tests[0].checks.is_empty(), "checks: [] is a test with no checks");
        assert_eq!(problems.len(), 3, "{problems:#?}");
        assert!(problems[0].starts_with("hollow: left out, its checks can't be read: hollow#1: check k: fight_has is an empty list"), "{}", problems[0]);
        assert!(problems[1].starts_with("twice: left out, it doesn't read") && problems[1].contains("needs exactly one test"), "{}", problems[1]);
        assert!(problems[2].starts_with("no-title: left out"), "{}", problems[2]);
        assert_eq!(read_changes("- [not, a, map").1.len(), 1, "a file that doesn't parse says so");
    }

    #[test]
    fn the_test_partner_is_added_once_and_is_not_the_guide() {
        let conn = db();
        let p = ensure_partner(&conn).unwrap();
        assert_eq!(ensure_partner(&conn).unwrap(), p);
        assert!(!is_guide(&conn, &p));
        let g = ensure(&conn).unwrap();
        let cards = vec![crate::chat::card(&conn, &g).unwrap().unwrap(), crate::chat::card(&conn, &p).unwrap().unwrap()];
        assert_eq!(table_guide(&conn, &cards).as_deref(), Some(g.as_str()));
        assert_eq!(table_guide(&conn, &cards[..1]), None);
    }
}
