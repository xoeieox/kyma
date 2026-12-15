//! Session digests (R2, D-314, D-315): the session's record as one stable,
//! versioned JSON document an outside agent can read. Kyma never sends it;
//! it is pulled (an export, or a file in a folder the user picked).
//!
//! Two shapes from one record:
//! - **full**: every visible line, the mods' events, lore that fired, canon.
//! - **witnessed**: what one character could perceive, exactly the view its
//!   speaker gets (`chat::heard_line`, private thoughts left out), with the
//!   events, lore and canon tied to those lines.
//!
//! The body is canonical JSON (`agent::canonical`) and carries no time of
//! export, so the same session gives the same sha256 every time (R2.3).
//! Other characters appear as references (version id, name, card hash),
//! never their card text (D-315).

use rusqlite::{params, Connection};
use serde_json::{json, Value};

use crate::chat::{ChatMessage, Hears};
use crate::gate::Mod;

pub const DIGEST_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Full,
    Witnessed,
}

/// What to build.
pub struct Ask<'a> {
    pub shape: Shape,
    /// The character whose view a witnessed digest takes (a cast member's id).
    pub witness: Option<&'a str>,
    /// The person asked for gated content to go out with it (D-315).
    pub include_gated: bool,
}

/// A built digest: its canonical text and that text's sha256.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Digest {
    pub json: String,
    pub sha256: String,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn char_ref(conn: &Connection, c: &crate::library::CardView) -> Result<Value, String> {
    let sha: String = conn
        .query_row("SELECT source_sha256 FROM character WHERE id = ?1", params![c.id], |r| r.get(0))
        .map_err(err)?;
    let lin = crate::lineage::Lineage::load(conn)?;
    let mut v = json!({ "id": c.id, "character": lin.root(&c.id), "name": c.name, "card_sha256": sha });
    if let Some(s) = &c.agent_source {
        v["agent"] = serde_json::to_value(s).map_err(err)?;
        // A marked divergence travels as drift (D-313): which fields differ from the source.
        let card: Value = conn
            .query_row("SELECT card_json FROM character WHERE id = ?1", params![c.id], |r| r.get::<_, String>(0))
            .map_err(err)
            .and_then(|j| serde_json::from_str(&j).map_err(err))?;
        let d = crate::agent::diverged(conn, &c.id, &card);
        if !d.is_empty() {
            v["diverged"] = json!(d);
        }
    }
    if let Some(h) = crate::agent::held(conn, &c.id)? {
        v["held"] = json!({ "text": h.text, "since": h.set_at, "session": h.session_id, "source": h.source });
    }
    Ok(v)
}

fn lore_rows(conn: &Connection, session_id: &str) -> Result<Vec<(i64, String, Value)>, String> {
    let mut st = conn
        .prepare("SELECT after_seq, speaker_id, fired FROM lore_fired WHERE session_id = ?1 ORDER BY id")
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .map_err(err)?;
    rows.map(|r| r.map(|(a, s, f)| (a, s, serde_json::from_str(&f).unwrap_or(Value::Null)))).collect::<Result<_, _>>().map_err(err)
}

fn canon_rows(conn: &Connection, session_id: &str) -> Result<Vec<(Option<String>, Value)>, String> {
    let mut st = conn
        .prepare(
            "SELECT id, subject, kind, text, state, scope, established_by, source_message_id FROM canon_fact
             WHERE session_id = ?1 ORDER BY created_at, id",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            let src: Option<String> = r.get(7)?;
            Ok((
                src.clone(),
                json!({
                    "id": r.get::<_, String>(0)?, "subject": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?,
                    "text": r.get::<_, String>(3)?, "state": r.get::<_, String>(4)?, "scope": r.get::<_, String>(5)?,
                    "established_by": r.get::<_, String>(6)?, "line": src,
                }),
            ))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Is there anything gated about this session that must not go out unasked?
/// Kyma records gated play per install, not per session, so with gated
/// content on, every digest needs the ask (D-315: no assist for egress).
pub fn needs_gated_ask(conn: &Connection) -> bool {
    crate::engine::settings::adult_on(conn)
}

/// Build one digest of a session.
pub fn build(conn: &Connection, mods: &[&dyn Mod], session_id: &str, ask: &Ask) -> Result<Digest, String> {
    if needs_gated_ask(conn) && !ask.include_gated {
        return Err("Gated content is on in Kyma, so this session may hold some. Ask for it explicitly to export.".into());
    }
    let s = crate::chat::get_session(conn, session_id)?;
    let cast = crate::chat::cast_cards(conn, session_id)?;
    let mut cast_refs = Vec::new();
    for c in &cast {
        cast_refs.push(char_ref(conn, c)?);
    }
    let player = match s.pc.clone() {
        Some(p) => match crate::chat::card(conn, &p.id)? {
            Some(c) => Some(char_ref(conn, &c)?),
            None => None,
        },
        None => None,
    };
    let lines: &[ChatMessage] = &s.messages;
    let witness = match ask.shape {
        Shape::Full => None,
        Shape::Witnessed => {
            let id = ask.witness.ok_or("A witnessed digest needs the character whose view it takes.")?;
            Some(cast.iter().find(|c| c.id == id).ok_or("That character isn't in this session's cast.")?)
        }
    };

    // Lines, and which of them count for events, lore and canon.
    let mut out_lines = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    match witness {
        None => {
            for m in lines {
                out_lines.push(json!({
                    "id": m.id, "seq": m.seq, "kind": m.kind, "character": m.character_id,
                    "text": m.content, "edited": m.edited, "at": m.created_at,
                }));
                kept.push(&m.id);
            }
        }
        Some(w) => {
            let guide_speaking = lines.iter().any(|m| m.kind == "guide" && m.character_id.as_deref() == Some(w.id.as_str()));
            for m in lines {
                let (own, text) = match crate::chat::heard_line(m, w, &cast, &s.user_name, guide_speaking, cast.len() > 1, crate::turn::Thoughts::Hidden, mods) {
                    Hears::Own(t) => (true, t),
                    Hears::Told(t) => (false, t),
                    Hears::Elsewhere | Hears::Nothing => continue,
                };
                out_lines.push(json!({ "id": m.id, "seq": m.seq, "own": own, "text": text, "at": m.created_at }));
                kept.push(&m.id);
            }
        }
    }
    let mut events = Vec::new();
    for m in mods {
        for e in m.digest_events(conn, session_id)? {
            let line = e.get("line").and_then(Value::as_str).map(str::to_string);
            if witness.is_none() || line.as_deref().is_some_and(|l| kept.contains(&l)) {
                events.push(json!({ "mod": m.id(), "event": e }));
            }
        }
    }
    let lore: Vec<Value> = lore_rows(conn, session_id)?
        .into_iter()
        .filter(|(_, who, _)| witness.is_none_or(|w| &w.id == who))
        .map(|(after, who, fired)| json!({ "after_seq": after, "speaker": who, "fired": fired }))
        .collect();
    let canon: Vec<Value> = canon_rows(conn, session_id)?
        .into_iter()
        .filter(|(line, _)| witness.is_none() || line.as_ref().is_some_and(|l| kept.contains(&l.as_str())))
        .map(|(_, v)| v)
        .collect();

    let doc = json!({
        "digest_version": DIGEST_VERSION,
        "seam_version": crate::seam::SEAM_VERSION,
        "shape": if witness.is_some() { "witnessed" } else { "full" },
        "session": { "id": s.id, "title": s.title, "player_name": s.user_name, "created_at": s.created_at, "branched_from": s.branched_from },
        "witness": witness.map(|w| char_ref(conn, w)).transpose()?,
        "cast": cast_refs,
        "player": player,
        "kyma": { "version": env!("CARGO_PKG_VERSION") },
        "lines": out_lines,
        "events": events,
        "lore": lore,
        "canon": canon,
        "gated_included": ask.include_gated,
        "notes": ["lore lists at most the last 200 pulls a session keeps"],
    });
    let text = crate::agent::canonical(&doc);
    Ok(Digest { sha256: sha256_hex(text.as_bytes()), json: text })
}

/// Where a digest goes in a watched folder: one name per content, so the
/// same session written twice is the same file (R2.3).
pub fn file_name(session_id: &str, shape: Shape, agent_id: Option<&str>, sha256: &str) -> String {
    let safe = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect::<String>();
    match (shape, agent_id) {
        (Shape::Witnessed, Some(a)) => format!("{}.witnessed.{}.{}.json", safe(session_id), safe(a), &sha256[..12]),
        (Shape::Witnessed, None) => format!("{}.witnessed.{}.json", safe(session_id), &sha256[..12]),
        (Shape::Full, _) => format!("{}.full.{}.json", safe(session_id), &sha256[..12]),
    }
}

/// The setting naming the folder digests are written to when a sitting
/// ends. Empty or unset: nothing is written (D-314: pulled, never pushed).
pub const FOLDER_KEY: &str = "digest.folder";

/// The setting that says a chapter's end may write the digests on its own
/// (REVIEW-D 2c). A folder is the place, this is the will; unset is off —
/// digests come on ask, never unasked.
pub const AUTO_WRITE_KEY: &str = "digest.auto_write";


/// A digest as one markdown note for a notes folder (WORLD-MARKDOWN-EXPORT-AND-IMPORT r2, MD3; D-353).
/// The playthrough as a worldbuilding doc: who was there as `[[links]]`, what was said (or, for a witnessed
/// digest, what that character heard), and the canon the session settled. It is a read-only view of the
/// digest (`kyma_readonly`), never read back as the record; an edited canon line is the player's to
/// propose in Kyma (D-110). Pure: the digest's own text goes in, so the same digest renders the same note.
pub fn to_markdown(d: &Digest) -> Result<String, String> {
    let v: Value = serde_json::from_str(&d.json).map_err(err)?;
    let text = |x: &Value| x.as_str().unwrap_or("").to_string();
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let title = text(&v["session"]["title"]);
    let title = if title.trim().is_empty() { "Session".to_string() } else { title };
    let shape = text(&v["shape"]);
    let player = text(&v["session"]["player_name"]);
    let cast: Vec<(String, String)> = v["cast"].as_array().cloned().unwrap_or_default().iter().map(|c| (text(&c["id"]), text(&c["name"]))).collect();
    let name_of = |id: &str| cast.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone());
    let link = |n: &str| format!("[[{}]]", n.replace(['[', ']', '|', '#', '^'], " "));
    let mut o = format!(
        "---\nkyma_kind: \"session-digest\"\nkyma_readonly: true\nkyma_session: {}\nkyma_shape: {}\nkyma_sha256: {}\ntitle: {}\ntags: [\"kyma/session\"]\n---\n# {}\n\n",
        q(&text(&v["session"]["id"])),
        q(&shape),
        q(&d.sha256),
        q(&title),
        title
    );
    let names: Vec<String> = cast.iter().map(|(_, n)| link(n)).collect();
    if !names.is_empty() {
        o.push_str(&format!("**In the scene:** {}\n\n", names.join(", ")));
    }
    let w = text(&v["witness"]["name"]);
    if shape == "witnessed" && !w.is_empty() {
        o.push_str(&format!("*What {} heard. Others' private lines are not here.*\n\n", link(&w)));
    }
    o.push_str(if shape == "witnessed" { "## What was heard\n\n" } else { "## What was said\n\n" });
    for l in v["lines"].as_array().into_iter().flatten() {
        let t = text(&l["text"]);
        // Asides to the guide are the player's own business, not the world's story.
        if t.trim().is_empty() || text(&l["kind"]) == "aside" {
            continue;
        }
        let who = if shape == "witnessed" {
            if l["own"].as_bool().unwrap_or(false) { w.clone() } else { String::new() }
        } else if let Some(n) = l["character"].as_str().and_then(name_of) {
            n
        } else if matches!(text(&l["kind"]).as_str(), "pc" | "user") {
            player.clone()
        } else {
            String::new()
        };
        let t = t.trim().replace('\n', "\n> ");
        if who.is_empty() { o.push_str(&format!("> {t}\n\n")) } else { o.push_str(&format!("> **{who}:** {t}\n\n")) }
    }
    let canon: Vec<&Value> = v["canon"].as_array().into_iter().flatten().filter(|c| text(&c["state"]) != "denied").collect();
    if !canon.is_empty() {
        o.push_str("## What it settled\n\n");
        for c in canon {
            let subj = text(&c["subject"]);
            o.push_str(&format!("- {}{} ({})\n", if subj.is_empty() { String::new() } else { format!("{}: ", link(&subj)) }, text(&c["text"]).trim(), text(&c["state"])));
        }
        o.push('\n');
    }
    o.push_str("%% kyma:readonly %%\n*A view of this session's record. Edit the world's notes, not this one; to change what the story settled, use Make canon in Kyma.*\n");
    Ok(o)
}

/// Where a markdown digest goes: the digest's own name with `.md`.
pub fn markdown_name(json_name: &str) -> String {
    json_name.trim_end_matches(".json").to_string() + ".md"
}

/// The setting that adds a markdown note beside each digest written to the digest folder (MD3).
pub const MARKDOWN_KEY: &str = "digest.markdown";

/// At a sitting's end: if the user picked a folder, write the full digest and
/// a witnessed one for each cast member compiled from an outside agent.
/// Returns the files written (an existing file of the same name is left).
pub fn write_on_close(conn: &Connection, mods: &[&dyn Mod], session_id: &str) -> Result<Vec<String>, String> {
    let Some(dir) = crate::engine::settings::get(conn, FOLDER_KEY).filter(|d| !d.trim().is_empty()) else { return Ok(Vec::new()) };
    // The will beside the place (REVIEW-D 2c): off unless the person said so.
    if crate::engine::settings::get(conn, AUTO_WRITE_KEY).as_deref() != Some("on") {
        return Ok(Vec::new());
    }
    // Gated sessions are never written unasked (D-315).
    if needs_gated_ask(conn) {
        return Ok(Vec::new());
    }
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make the digest folder ({e})"))?;
    let mut written = Vec::new();
    let mut put = |name: String, d: &Digest| -> Result<(), String> {
        let p = dir.join(&name);
        if !p.exists() {
            std::fs::write(&p, &d.json).map_err(|e| format!("Couldn't write {name} ({e})"))?;
        }
        if crate::engine::settings::get(conn, MARKDOWN_KEY).as_deref() == Some("on") {
            let md = markdown_name(&name);
            let mp = dir.join(&md);
            if !mp.exists() {
                std::fs::write(&mp, to_markdown(d)?).map_err(|e| format!("Couldn't write {md} ({e})"))?;
            }
            written.push(md);
        }
        written.push(name);
        Ok(())
    };
    let full = build(conn, mods, session_id, &Ask { shape: Shape::Full, witness: None, include_gated: false })?;
    put(file_name(session_id, Shape::Full, None, &full.sha256), &full)?;
    for c in crate::chat::cast_cards(conn, session_id)? {
        if let Some(src) = &c.agent_source {
            let w = build(conn, mods, session_id, &Ask { shape: Shape::Witnessed, witness: Some(&c.id), include_gated: false })?;
            put(file_name(session_id, Shape::Witnessed, Some(&src.agent_id), &w.sha256), &w)?;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;

    fn card(name: &str, agent: Option<&str>) -> String {
        let mut v = json!({"spec": "chara_card_v3", "spec_version": "3.0", "data": {
            "name": name, "description": format!("SECRET-CARD-TEXT of {name}"), "first_mes": ""
        }});
        if let Some(a) = agent {
            v["data"]["extensions"] = json!({"kyma": {"source": {"agent_id": a, "rev": "r1"}}});
        }
        v.to_string()
    }

    /// Yuki (from an agent) and Brick in a session, with an aside to the
    /// guide, a body event on each of their lines and lore pulled for each.
    fn table() -> (Connection, String, String, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let parsed: Vec<_> = [card("Yuki", Some("yuki-0")), card("Brick", None)]
            .iter()
            .enumerate()
            .map(|(i, j)| library::parse_card(j.clone(), "json", format!("c{i}.json"), j.as_bytes().to_vec(), None).unwrap())
            .collect();
        let ids: Vec<String> = library::import_parsed(&conn, parsed, None).unwrap().added.into_iter().map(|r| r.id).collect();
        let (yuki, brick) = (ids[0].clone(), ids[1].clone());
        let s = crate::chat::create_session(&conn, &ids, None, "Kit").unwrap().id;
        crate::chat::append(&conn, &s, "pc", None, "I open the door.").unwrap();
        let y = crate::chat::append(&conn, &s, "npc", Some(&yuki), "Yuki looks up.").unwrap();
        let b = crate::chat::append(&conn, &s, "npc", Some(&brick), "Brick growls.").unwrap();
        crate::chat::append(&conn, &s, "aside", None, "(is Brick hostile?)").unwrap();
        for (line, who) in [(&y.id, "Yuki"), (&b.id, "Brick")] {
            conn.execute(
                "INSERT INTO body_event (session_id, message_id, source, claim, event, created_at) VALUES (?1, ?2, ?3, 'sit()', '{\"Posture\":\"sit\"}', 't')",
                params![s, line, who],
            )
            .unwrap();
        }
        for who in [&yuki, &brick] {
            conn.execute(
                "INSERT INTO lore_fired (session_id, after_seq, speaker_id, fired, created_at) VALUES (?1, 1, ?2, '[]', 't')",
                params![s, who],
            )
            .unwrap();
        }
        (conn, s, yuki, brick)
    }

    fn full(conn: &Connection, s: &str) -> Digest {
        build(conn, crate::mods::ALL, s, &Ask { shape: Shape::Full, witness: None, include_gated: false }).unwrap()
    }

    #[test]
    fn a_digest_renders_as_a_read_only_note_with_links_and_no_card_text() {
        let (conn, s, yuki, _) = table();
        let md = to_markdown(&full(&conn, &s)).unwrap();
        assert!(md.starts_with("---\nkyma_kind: \"session-digest\"\nkyma_readonly: true"));
        assert!(md.contains("**In the scene:** [[Yuki]], [[Brick]]"), "{md}");
        assert!(md.contains("> **Kit:** I open the door.") && md.contains("> **Brick:** Brick growls."), "{md}");
        assert!(!md.contains("SECRET-CARD-TEXT"));
        // The same digest renders the same note.
        assert_eq!(md, to_markdown(&full(&conn, &s)).unwrap());
        let w = build(&conn, crate::mods::ALL, &s, &Ask { shape: Shape::Witnessed, witness: Some(&yuki), include_gated: false }).unwrap();
        let wm = to_markdown(&w).unwrap();
        assert!(wm.contains("What [[Yuki]] heard") && !wm.contains("hostile"), "{wm}");
    }

    #[test]
    fn the_markdown_setting_writes_a_note_beside_each_digest() {
        let (conn, s, _, _) = table();
        let dir = std::env::temp_dir().join(format!("kyma-digest-{}", uuid::Uuid::new_v4()));
        crate::engine::settings::set(&conn, FOLDER_KEY, dir.to_str().unwrap()).unwrap();
        crate::engine::settings::set(&conn, AUTO_WRITE_KEY, "on").unwrap();
        assert_eq!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().len(), 2, "off by default");
        let _ = std::fs::remove_dir_all(&dir);
        crate::engine::settings::set(&conn, MARKDOWN_KEY, "on").unwrap();
        let names = write_on_close(&conn, crate::mods::ALL, &s).unwrap();
        assert_eq!(names.iter().filter(|n| n.ends_with(".md")).count(), 2, "{names:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_same_session_gives_the_same_digest_and_a_new_line_changes_it() {
        let (conn, s, _, _) = table();
        let a = full(&conn, &s);
        assert_eq!(a.sha256, full(&conn, &s).sha256);
        let v: Value = serde_json::from_str(&a.json).unwrap();
        assert_eq!((v["digest_version"].as_u64(), v["lines"].as_array().unwrap().len()), (Some(1), 4));
        assert_eq!(v["events"].as_array().unwrap().len(), 2);
        assert_eq!(v["cast"][0]["agent"]["agent_id"], "yuki-0");
        assert!(!a.json.contains("SECRET-CARD-TEXT"), "cast members go out as references, never their card text");
        crate::chat::append(&conn, &s, "pc", None, "Easy.").unwrap();
        assert_ne!(a.sha256, full(&conn, &s).sha256);
    }

    #[test]
    fn a_witnessed_digest_is_what_that_character_perceived() {
        let (conn, s, yuki, _) = table();
        let w = build(&conn, crate::mods::ALL, &s, &Ask { shape: Shape::Witnessed, witness: Some(&yuki), include_gated: false }).unwrap();
        let v: Value = serde_json::from_str(&w.json).unwrap();
        let lines = v["lines"].as_array().unwrap();
        let texts: Vec<&str> = lines.iter().map(|l| l["text"].as_str().unwrap()).collect();
        assert!(texts.iter().any(|t| t.contains("I open the door.")));
        assert!(texts.contains(&"Brick: Brick growls."));
        assert!(!texts.iter().any(|t| t.contains("hostile")), "an aside to the guide isn't hers to hear");
        assert_eq!(lines.iter().filter(|l| l["own"] == true).count(), 1);
        assert_eq!(v["lore"].as_array().unwrap().len(), 1, "only the lore pulled for her");
        assert_eq!(v["events"].as_array().unwrap().len(), 2, "events on lines she saw");
        assert_eq!(v["witness"]["name"], "Yuki");
        assert!(build(&conn, crate::mods::ALL, &s, &Ask { shape: Shape::Witnessed, witness: None, include_gated: false }).is_err());
    }

    #[test]
    fn with_gated_content_on_a_digest_needs_the_ask() {
        let (conn, s, _, _) = table();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        let no = build(&conn, crate::mods::ALL, &s, &Ask { shape: Shape::Full, witness: None, include_gated: false });
        assert!(no.unwrap_err().contains("explicitly"));
        assert!(build(&conn, crate::mods::ALL, &s, &Ask { shape: Shape::Full, witness: None, include_gated: true }).is_ok());
        let dir = std::env::temp_dir().join(format!("kyma-digest-{}", uuid::Uuid::new_v4()));
        crate::engine::settings::set(&conn, FOLDER_KEY, dir.to_str().unwrap()).unwrap();
        assert!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().is_empty(), "never written unasked");
    }

    #[test]
    fn a_sitting_end_writes_to_the_picked_folder_once_per_content() {
        let (conn, s, _, _) = table();
        assert!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().is_empty(), "no folder: nothing written");
        let dir = std::env::temp_dir().join(format!("kyma-digest-{}", uuid::Uuid::new_v4()));
        crate::engine::settings::set(&conn, FOLDER_KEY, dir.to_str().unwrap()).unwrap();
        crate::engine::settings::set(&conn, AUTO_WRITE_KEY, "on").unwrap();
        let first = write_on_close(&conn, crate::mods::ALL, &s).unwrap();
        assert_eq!(first.len(), 2, "the full digest and Yuki's witnessed one: {first:?}");
        assert!(first.iter().any(|f| f.contains(".witnessed.yuki-0.")));
        assert_eq!(write_on_close(&conn, crate::mods::ALL, &s).unwrap(), first);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_without_the_writes_on_ask_leaves_the_chapter_alone() {
        // REVIEW-D 2c: the setting is the will beside the place, and unset is off.
        let (conn, s, _, _) = table();
        let dir = std::env::temp_dir().join(format!("kyma-digest-{}", uuid::Uuid::new_v4()));
        crate::engine::settings::set(&conn, FOLDER_KEY, dir.to_str().unwrap()).unwrap();
        assert!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().is_empty(), "a folder alone writes nothing");
        assert!(!dir.exists(), "no folder was even made");
        crate::engine::settings::set(&conn, AUTO_WRITE_KEY, "on").unwrap();
        assert_eq!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().len(), 2, "the will opens the door");
        crate::engine::settings::set(&conn, AUTO_WRITE_KEY, "off").unwrap();
        // A fresh content: the off setting must write nothing again.
        crate::chat::append(&conn, &s, "pc", None, "One more line.").unwrap();
        assert!(write_on_close(&conn, crate::mods::ALL, &s).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_seam_lists_a_characters_sessions_across_versions() {
        let (conn, s, yuki, _) = table();
        assert_eq!(crate::seam::sessions_of(&conn, &yuki).unwrap(), vec![s.clone()]);
        let rec = crate::seam::session_record(&conn, crate::mods::ALL, &s, false).unwrap();
        assert!(rec.json.contains("\"seam_version\":1"));
    }
}
