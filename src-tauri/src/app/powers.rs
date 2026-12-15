//! Abilities on cards, and the wrap (Final VM Run slice 5; D-093, D-098).
//!
//! A card carries what its character can do in `data.extensions.kyma.powers`
//! (`powers::state::Held`: an ability id, a rank, and the progress counted
//! toward the next step). A **published card never changes in play**: growth
//! is the session's state (the powers mod's log). At a **wrap** (the end of a
//! sitting, or Save growth) what the session changed is written into the
//! character's next version, on the head of their lineage, the way a lorebook
//! edit makes one (D-266). Nothing is asked, nothing is overwritten: the
//! version before stays. A second wrap with nothing new makes no version.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

use crate::powers::state::{self, Event, Held};
use crate::powers::types::{self, Registry, Source};

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn card_json(conn: &Connection, id: &str) -> Result<String, String> {
    conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![id], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| "That character isn't in the library.".to_string())
}

/// What a card carries.
pub fn held_of(conn: &Connection, id: &str) -> Result<Vec<Held>, String> {
    Ok(state::card_powers(&card_json(conn, id)?))
}

fn to_value(held: &[Held]) -> Value {
    json!(held)
}

/// Write a character's abilities into their next version (the card's own
/// `extensions.kyma.powers`; an empty list removes the key). Returns the new
/// version's id.
pub fn save_held(conn: &Connection, id: &str, held: &[Held]) -> Result<String, String> {
    let list = to_value(held);
    let empty = held.is_empty();
    super::create::rewrite_data(conn, id, move |data, _| {
        let ext = data.entry("extensions").or_insert_with(|| json!({}));
        if !ext.is_object() {
            *ext = json!({});
        }
        let kyma = ext.as_object_mut().unwrap().entry("kyma").or_insert_with(|| json!({}));
        if !kyma.is_object() {
            *kyma = json!({});
        }
        let k = kyma.as_object_mut().unwrap();
        if empty {
            k.remove("powers");
        } else {
            k.insert("powers".into(), list);
        }
        Ok(())
    })
}

/// Set one ability's rank on a card (a new version), or take it off with `None`.
/// The ability has to exist in a loaded pack, and the rank within its rating.
pub fn set_rank(conn: &Connection, id: &str, ability: &str, rank: Option<i64>) -> Result<String, String> {
    let reg = types::loaded();
    let mut held = held_of(conn, id)?;
    match rank {
        None => {
            let before = held.len();
            held.retain(|h| h.id != ability);
            if held.len() == before {
                return Err("The card doesn't carry that ability.".into());
            }
        }
        Some(r) => {
            let ab = reg.get(ability).ok_or_else(|| format!("No loaded pack has an ability called {ability:?}."))?;
            let r = if ab.rated() { r } else { 1 };
            if r < 1 || r > ab.top() {
                return Err(format!("{} goes from rank 1 to {}.", ab.label, ab.top()));
            }
            match held.iter_mut().find(|h| h.id == ability) {
                Some(h) => h.rank = r,
                None => held.push(Held { id: ability.into(), rank: r, progress: BTreeMap::new() }),
            }
        }
    }
    save_held(conn, id, &held)
}

// ------------------------------------------------------------------ suggestions

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub meaning: String,
    /// The words of the card that made Kyma think of it.
    pub because: String,
}

const STOP: &[&str] = &["with", "that", "this", "from", "have", "been", "were", "their", "they", "them", "when", "what", "then", "than", "into", "over", "under", "about", "after", "before", "always", "never", "very", "more", "most", "some", "only", "also", "just", "will", "would", "could", "should", "your", "who", "which", "does", "doing", "keeps", "kept"];

fn words(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3 && !STOP.contains(w)).map(|w| w.trim_end_matches('s').to_string()).collect();
    v.sort();
    v.dedup();
    v
}

/// Abilities from the loaded packs that fit a card, by the words they share
/// with it (its description, personality, scenario, tags and lorebook titles),
/// most shared first. Kyma's own reading: no model call, nothing invented.
pub fn suggest(conn: &Connection, id: &str) -> Result<Vec<Suggestion>, String> {
    let Some(card) = crate::chat::card(conn, id)? else { return Err("That character isn't in the library.".into()) };
    let held = held_of(conn, id)?;
    let mut text = format!("{} {} {} {} {}", card.description, card.personality, card.scenario, card.tags.join(" "), card.creator_notes);
    if let Some(b) = &card.lorebook {
        text.push(' ');
        text.push_str(&b.name);
    }
    let mine = words(&text);
    let reg = types::loaded();
    let mut out: Vec<(usize, Suggestion)> = reg
        .abilities()
        .into_iter()
        .filter(|a| !held.iter().any(|h| h.id == a.id))
        .filter_map(|a| {
            let hit = |theirs: &[String], m: &&String| theirs.iter().any(|w| w == *m || (m.len() >= 5 && w.starts_with(m.as_str())) || (w.len() >= 5 && m.starts_with(w.as_str())));
            // A word of the ability's own name counts for more than one in its description: one stray word of a long description is not a reason.
            let named = words(&format!("{} {}", a.label, a.id.replace('-', " ")));
            let described = words(&format!("{} {}", a.meaning, a.kind.word()));
            let by_name: Vec<&String> = mine.iter().filter(|m| hit(&named, m)).collect();
            let by_meaning: Vec<&String> = mine.iter().filter(|m| !by_name.contains(m) && hit(&described, m)).collect();
            let score = by_name.len() * 3 + by_meaning.len();
            let shared: Vec<&String> = by_name.iter().chain(by_meaning.iter()).copied().collect();
            (score >= 2).then(|| {
                (
                    score,
                    Suggestion { id: a.id.clone(), label: a.label.clone(), kind: a.kind.word().into(), meaning: a.meaning.clone(), because: format!("the card says {}", shared.iter().take(3).map(|w| format!("\u{201c}{w}\u{201d}")).collect::<Vec<_>>().join(", ")) },
                )
            })
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.label.cmp(&b.1.label)));
    Ok(out.into_iter().take(5).map(|(_, s)| s).collect())
}

// ------------------------------------------------------------------ wrap

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Wrapped {
    pub name: String,
    /// The version the character was at (the roster's head), and the one the wrap made.
    pub from: String,
    pub to: String,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct WrapResult {
    pub saved: Vec<Wrapped>,
    /// People whose abilities changed but who have no card to save them on (the player).
    pub unsaved: Vec<String>,
}

fn rule_progress(reg: &Registry, st: &state::State, who: &str, ability: &str) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    for g in reg.growth().into_iter().filter(|g| g.ability == ability && g.step > 0 && g.on != Source::Loss) {
        let counts = crate::powers::counts_for(g.on, g);
        let n = st.progress(who, ability, &g.id(), &counts);
        if n > 0 && n < g.count {
            out.insert(g.id(), n);
        }
    }
    out
}

/// The abilities this session changed for each person with a card, written
/// into that character's next version. Idempotent: what the head already holds
/// makes no new version.
pub fn wrap(conn: &Connection, session_id: &str) -> Result<WrapResult, String> {
    let reg = types::loaded();
    let st = crate::powers::state_of(conn, session_id)?;
    let lineage = crate::lineage::Lineage::load(conn)?;
    let heads = lineage.heads();
    let mut res = WrapResult::default();
    for (cid, name) in crate::powers::participants(conn, session_id) {
        let Some(p) = st.find(&name) else { continue };
        let touched: Vec<String> = {
            let mut v: Vec<String> = Vec::new();
            for l in &st.log {
                let id = match &l.event {
                    Event::Use { who, ability, .. } | Event::Counted { who, ability, .. } | Event::Grew { who, ability, .. } | Event::Learned { who, ability, .. } | Event::Lost { who, ability, .. } if who == &p.key => Some(ability),
                    _ => None,
                };
                if let Some(i) = id {
                    if !v.contains(i) {
                        v.push(i.clone());
                    }
                }
            }
            v
        };
        if touched.is_empty() {
            continue;
        }
        let Some(cid) = cid else {
            res.unsaved.push(name);
            continue;
        };
        let head = heads.get(&lineage.root(&cid)).cloned().unwrap_or(cid);
        let mut held = held_of(conn, &head)?;
        let before = held.clone();
        let mut changes = Vec::new();
        for ab in &touched {
            let label = reg.get(ab).map(|a| a.label.clone()).unwrap_or_else(|| ab.clone());
            match p.have.iter().find(|h| &h.id == ab) {
                Some(h) => {
                    let progress = rule_progress(&reg, &st, &p.key, ab);
                    match held.iter_mut().find(|x| &x.id == ab) {
                        Some(x) => {
                            if x.rank != h.rank {
                                let a = reg.get(ab);
                                let w = |r: i64| a.map(|a| a.rank_word(r)).filter(|w| !w.is_empty()).unwrap_or_else(|| r.to_string());
                                changes.push(format!("{label}: {} to {}", w(x.rank), w(h.rank)));
                            }
                            if x.progress != progress && x.rank == h.rank {
                                changes.push(format!("{label}: progress toward the next step saved"));
                            }
                            x.rank = h.rank;
                            x.progress = progress;
                        }
                        None => {
                            changes.push(format!("{label}: learned"));
                            held.push(Held { id: ab.clone(), rank: h.rank, progress });
                        }
                    }
                }
                None => {
                    if held.iter().any(|x| &x.id == ab) {
                        held.retain(|x| &x.id != ab);
                        changes.push(format!("{label}: lost"));
                    }
                }
            }
        }
        held.sort_by(|a, b| a.id.cmp(&b.id));
        let mut was = before;
        was.sort_by(|a, b| a.id.cmp(&b.id));
        if held == was {
            continue;
        }
        let to = save_held(conn, &head, &held)?;
        res.saved.push(Wrapped { name, from: head, to, changes });
    }
    Ok(res)
}

/// Whether a wrap would change anything now (for the sheet's "will be saved" line).
pub fn pending(conn: &Connection, session_id: &str) -> Vec<String> {
    let Ok(st) = crate::powers::state_of(conn, session_id) else { return Vec::new() };
    st.people.iter().filter(|p| p.have.iter().any(|h| h.changed) || !p.lost.is_empty()).map(|p| p.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claims::parse_line;

    const PACK: &str = r#"{"name":"t","abilities":[
        {"id":"swordwork","label":"Swordwork","kind":"skill","meaning":"Fighting with a blade and a steady hand.","rating":{"steps":["novice","skilled","expert"]},"dc":10},
        {"id":"tracking","label":"Tracking","kind":"skill","meaning":"Reading the trail of a hunted creature through forest.","rating":{"max":4}},
        {"id":"chime","label":"Tapper's chime","kind":"spell","meaning":"A struck bronze chime warms a hand."}],
      "growth":[{"ability":"swordwork","on":"use","when":"danger","count":3,"step":1},{"ability":"swordwork","on":"loss","step":-1}]}"#;

    struct T {
        conn: Connection,
        sid: String,
        id: String,
    }

    fn start(powers: &str) -> T {
        crate::trackers::types::use_packs(&[]);
        crate::powers::types::use_packs(&[PACK]);
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = format!(
            r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"Corvane","description":"A marshal who hunts raiders through forest, sword always at his hip.","extensions":{{"kyma":{{"powers":{powers}}}}}}}}}"#
        );
        let parsed = crate::library::parse_card(json.clone(), "json", "c.json".into(), json.into_bytes(), None).unwrap();
        let id = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let sid = crate::chat::create_session(&conn, std::slice::from_ref(&id), None, "Kit").unwrap().id;
        let def = crate::registry::APP_DEFS.iter().find(|d| d.id == "powers.use").unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some("all"), "app").unwrap();
        T { conn, sid, id }
    }

    fn danger(t: &T, n: usize) {
        for _ in 0..n {
            let at = crate::chat::append(&t.conn, &t.sid, "npc", Some(&t.id), "He swings.").unwrap().id;
            let c = parse_line("Corvane: use(swordwork, danger)").unwrap();
            crate::gate::commit(crate::mods::ALL, &t.conn, &t.sid, "npc", Some(&at), Some(&t.id), &[c], true).unwrap();
        }
    }

    fn head_rank(t: &T, ability: &str) -> Option<i64> {
        let lin = crate::lineage::Lineage::load(&t.conn).unwrap();
        let head = lin.heads().get(&lin.root(&t.id)).cloned().unwrap();
        held_of(&t.conn, &head).unwrap().into_iter().find(|h| h.id == ability).map(|h| h.rank)
    }

    #[test]
    fn a_wrap_writes_the_grown_values_into_the_next_version_and_leaves_the_published_card() {
        let t = start(r#"[{"id":"swordwork","rank":1}]"#);
        danger(&t, 3);
        assert_eq!(crate::powers::state_of(&t.conn, &t.sid).unwrap().rank("corvane", "swordwork"), Some(2), "it grew in the session");
        assert_eq!(held_of(&t.conn, &t.id).unwrap()[0].rank, 1, "the card did not change in play");
        let w = wrap(&t.conn, &t.sid).unwrap();
        assert_eq!(w.saved.len(), 1);
        assert_eq!(w.saved[0].changes, ["Swordwork: novice to skilled"]);
        assert_ne!(w.saved[0].to, t.id);
        assert_eq!(held_of(&t.conn, &t.id).unwrap()[0].rank, 1, "the published version still says novice");
        assert_eq!(head_rank(&t, "swordwork"), Some(2), "the roster's version says skilled");
        let status: String = t.conn.query_row("SELECT status FROM character WHERE id = ?1", params![t.id], |r| r.get(0)).unwrap();
        assert_eq!(status, "superseded");
        // A second wrap with nothing new makes no version.
        assert!(wrap(&t.conn, &t.sid).unwrap().saved.is_empty());
        let n: i64 = t.conn.query_row("SELECT COUNT(*) FROM character", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn progress_toward_the_next_step_is_saved_so_the_next_story_carries_on() {
        let t = start(r#"[{"id":"swordwork","rank":1}]"#);
        danger(&t, 2);
        let w = wrap(&t.conn, &t.sid).unwrap();
        assert_eq!(w.saved.len(), 1, "two uses is not a rank, but it is progress and it is saved");
        let lin = crate::lineage::Lineage::load(&t.conn).unwrap();
        let head = lin.heads().get(&lin.root(&t.id)).cloned().unwrap();
        let held = held_of(&t.conn, &head).unwrap();
        assert_eq!((held[0].rank, held[0].progress.get("swordwork:use:danger:-")), (1, Some(&2)));
        // A new story with the head: one more use finishes the step.
        let json: String = t.conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![head], |r| r.get(0)).unwrap();
        assert!(json.contains("\"progress\""));
        let sid = crate::chat::create_session(&t.conn, std::slice::from_ref(&head), None, "Kit").unwrap().id;
        let def = crate::registry::APP_DEFS.iter().find(|d| d.id == "powers.use").unwrap();
        crate::registry::set(&t.conn, def, crate::registry::Scope::App, "", Some("all"), "app").unwrap();
        let at = crate::chat::append(&t.conn, &sid, "npc", Some(&head), "He swings.").unwrap().id;
        let c = parse_line("Corvane: use(swordwork, danger)").unwrap();
        crate::gate::commit(crate::mods::ALL, &t.conn, &sid, "npc", Some(&at), Some(&head), &[c], true).unwrap();
        assert_eq!(crate::powers::state_of(&t.conn, &sid).unwrap().rank("corvane", "swordwork"), Some(2));
    }

    #[test]
    fn a_loss_is_saved_too_and_the_player_with_no_card_is_reported_not_lost() {
        let t = start(r#"[{"id":"swordwork","rank":1},{"id":"chime","rank":1}]"#);
        let at = crate::chat::append(&t.conn, &t.sid, "npc", Some(&t.id), "A curse.").unwrap().id;
        crate::gate::commit(crate::mods::ALL, &t.conn, &t.sid, "npc", Some(&at), Some(&t.id), &[parse_line("Corvane: lose(swordwork, why=the curse)").unwrap()], true).unwrap();
        // The player (Kit, no card) is taught by the table.
        let seat = crate::gate::Seat { id: "gm".into(), name: "GM".into(), table_authority: true };
        crate::gate::force(crate::mods::ALL, &t.conn, &t.sid, Some(&at), &seat, &parse_line("Kit: use(chime)").unwrap()).unwrap();
        let w = wrap(&t.conn, &t.sid).unwrap();
        assert_eq!(w.saved[0].changes, ["Swordwork: lost"]);
        assert_eq!(w.unsaved, ["Kit"], "Kit has no card to save onto, and the wrap says so");
        assert_eq!(head_rank(&t, "swordwork"), None);
        assert_eq!(head_rank(&t, "chime"), Some(1));
    }

    #[test]
    fn abilities_are_added_ranked_and_removed_by_new_versions_and_survive_an_export() {
        let t = start("[]");
        let v2 = set_rank(&t.conn, &t.id, "swordwork", Some(2)).unwrap();
        assert_eq!(held_of(&t.conn, &v2).unwrap()[0].rank, 2);
        assert!(set_rank(&t.conn, &v2, "swordwork", Some(9)).unwrap_err().contains("rank 1 to 3"));
        assert!(set_rank(&t.conn, &v2, "nothing", Some(1)).unwrap_err().contains("No loaded pack"));
        let (bytes, _) = super::super::create::export_bytes(&t.conn, &v2).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("\"powers\""), "the export carries the card's abilities");
        let v3 = set_rank(&t.conn, &v2, "swordwork", None).unwrap();
        assert!(held_of(&t.conn, &v3).unwrap().is_empty());
        let json: String = t.conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![v3], |r| r.get(0)).unwrap();
        assert!(!json.contains("powers"), "an empty list is no key");
    }

    #[test]
    fn kyma_suggests_from_the_pack_by_what_the_card_says() {
        let t = start("[]");
        let s = suggest(&t.conn, &t.id).unwrap();
        let ids: Vec<&str> = s.iter().map(|x| x.id.as_str()).collect();
        assert!(ids.contains(&"swordwork") && ids.contains(&"tracking"), "{ids:?}");
        assert!(!ids.contains(&"chime"), "nothing in the card suggests a chime");
        assert!(s[0].because.starts_with("the card says"), "{}", s[0].because);
        set_rank(&t.conn, &t.id, "swordwork", Some(1)).unwrap();
        let lin = crate::lineage::Lineage::load(&t.conn).unwrap();
        let head = lin.heads().get(&lin.root(&t.id)).cloned().unwrap();
        assert!(!suggest(&t.conn, &head).unwrap().iter().any(|x| x.id == "swordwork"), "what the card has is not suggested");
    }
}
