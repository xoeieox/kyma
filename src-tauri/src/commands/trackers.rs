//! Tracker commands (slice 3): the session's strip and GM view, the player's
//! clicks (through the same gate as the cast's claims), and the Create form
//! that defines a tracker type. Thin wrappers around `mods::trackers`.

use serde::Serialize;
use tauri::Manager;

use crate::library::LibraryState;
use crate::trackers::types::{self, Data, TrackerType};
use crate::trackers::view::{self, View};

/// The file the person's own tracker types are written to, in the packs folder.
pub const MY_TRACKERS: &str = "my-trackers";

#[derive(Debug, Clone, Serialize)]
pub struct MoveResult {
    pub view: View,
    /// Why the gate turned the move back, in words; none when it landed.
    pub refusal: Option<RefusalView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefusalView {
    pub reason: String,
    pub say: String,
}

#[tauri::command]
pub fn trackers_view(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<View, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    view::view_of(&conn, &session_id)
}

/// The player's click, or the GM's, as a claim line ("Iselin: raise(taxes, 10, why=...)").
/// A refused claim writes nothing to the values and comes back with its reason (the history
/// keeps it too); `force` is the seat's table authority, which sets aside "not yours to move"
/// but never a tracker's bounds.
#[tauri::command]
pub fn tracker_move(session_id: String, claim: String, force: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<MoveResult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    move_in(&conn, &session_id, &claim, force.unwrap_or(false))
}

pub fn move_in(conn: &rusqlite::Connection, session_id: &str, claim: &str, force: bool) -> Result<MoveResult, String> {
    let c = crate::claims::parse_line(claim).ok_or("Write a change as Name: raise(tracker, amount).")?;
    let at = crate::trackers::last_line(conn, session_id);
    if force {
        crate::gate::force(crate::mods::ALL, conn, session_id, at.as_deref(), &super::body::table_seat(conn, session_id), &c)?;
        return Ok(MoveResult { view: view::view_of(conn, session_id)?, refusal: None });
    }
    let pass = crate::gate::commit(crate::mods::ALL, conn, session_id, "pc", at.as_deref(), Some(crate::gate::PLAYER), &[c], false)?;
    let refusal = pass.refused.into_iter().next().map(|(_, r)| RefusalView { reason: r.reason, say: r.say });
    Ok(MoveResult { view: view::view_of(conn, session_id)?, refusal })
}

/// Which tracker types this session keeps: the `trackers.use` setting, at session level.
#[tauri::command]
pub fn trackers_use(session_id: String, ids: String, lib: tauri::State<'_, LibraryState>) -> Result<View, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let defs = crate::registry::all_defs(&crate::mods::rule_defs());
    let def = crate::registry::find(&defs, "trackers.use")?;
    let v = crate::registry::normalize(def, &ids)?;
    crate::registry::set(&conn, def, crate::registry::Scope::Session, &session_id, if v.is_empty() { None } else { Some(&v) }, "session")?;
    view::view_of(&conn, &session_id)
}

/// Save a tracker type the person defined (the Create form) to their own tracker pack, then
/// read the packs again. A type with the id of a default replaces it in this app. The type is
/// checked first; what is wrong with it comes back in words.
#[tauri::command]
pub fn tracker_type_save(type_json: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<Vec<view::TypeInfo>, String> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let t: TrackerType = serde_json::from_str(&type_json).map_err(|e| format!("That tracker type can't be read: {e}"))?;
    write_my_type(&conn, &app_data, t)?;
    types_now()
}

/// Take one of the person's own tracker types out of their pack.
#[tauri::command]
pub fn tracker_type_remove(id: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<Vec<view::TypeInfo>, String> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let file = super::body::packs_dir(&conn, &app_data).join(format!("{MY_TRACKERS}.json"));
    let mut d = read_mine(&file)?;
    let before = d.types.len();
    d.types.retain(|t| t.id != id);
    if d.types.len() == before {
        return Err(format!("{id} isn't one of your own tracker types."));
    }
    write_mine(&file, &d)?;
    super::body::reload(&conn, &app_data);
    types_now()
}

fn types_now() -> Result<Vec<view::TypeInfo>, String> {
    let reg = types::loaded();
    Ok(reg
        .types()
        .into_iter()
        .map(|t| view::TypeInfo {
            id: t.id.clone(),
            label: t.label.clone(),
            shape: t.shape,
            owner: t.owner,
            shown: t.shown,
            meaning: t.meaning.clone(),
            in_play: false,
            thresholds: t.thresholds.len(),
            steps: t.steps.clone(),
            unit: t.unit.clone(),
            lo: t.lo(),
            hi: t.hi(),
            start: t.show(t.start_value()),
        })
        .collect())
}

fn read_mine(file: &std::path::Path) -> Result<Data, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Data::parse(&text),
        Err(_) => Ok(Data { name: MY_TRACKERS.into(), version: "1".into(), provenance: "Tracker types you defined in Kyma.".into(), extends: Some(types::BASE_NAME.into()), ..Default::default() }),
    }
}

fn write_mine(file: &std::path::Path, d: &Data) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
    }
    let mut text = serde_json::to_string_pretty(d).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(file, text).map_err(|e| format!("Couldn't write {}: {e}", file.display()))
}

/// Check and add (or replace) a type in the person's own pack, and read the packs again.
pub fn write_my_type(conn: &rusqlite::Connection, app_data: &std::path::Path, t: TrackerType) -> Result<(), String> {
    t.check()?;
    let file = super::body::packs_dir(conn, app_data).join(format!("{MY_TRACKERS}.json"));
    let mut d = read_mine(&file)?;
    d.types.retain(|x| x.id != t.id);
    d.types.push(t);
    write_mine(&file, &d)?;
    let r = super::body::reload(conn, app_data);
    if let Some(e) = r.errors.iter().find(|e| e.contains(MY_TRACKERS)) {
        return Err(e.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_json(id: &str, extra: &str) -> TrackerType {
        serde_json::from_str(&format!(r#"{{"id":"{id}","label":"Guild patience","shape":"number","owner":"faction","shown":"player","meaning":"How long the guilds will wait for the levy to ease.","start":60{extra}}}"#)).unwrap()
    }

    #[test]
    fn a_type_made_in_the_app_is_checked_saved_in_the_persons_pack_and_loaded_again() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let dir = std::env::temp_dir().join(format!("kyma-trackers-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::engine::settings::set(&conn, "packs.dir", &dir.to_string_lossy()).unwrap();
        // A type the checks refuse is turned back in words, and nothing is written.
        let bad = write_my_type(&conn, &dir, serde_json::from_str(r#"{"id":"Bad Id","label":"x","shape":"number","owner":"world","shown":"player","meaning":"m"}"#).unwrap()).unwrap_err();
        assert!(bad.contains("lowercase"), "{bad}");
        assert!(!dir.join("my-trackers.json").exists());
        // A good one lands in my-trackers.json and the loader reads it as a pack for the trackers mod.
        write_my_type(&conn, &dir, type_json("guild_patience", "")).unwrap();
        let text = std::fs::read_to_string(dir.join("my-trackers.json")).unwrap();
        let d = Data::parse(&text).unwrap();
        assert_eq!((d.name.as_str(), d.extends.as_deref(), d.types.len()), ("my-trackers", Some("trackers-base"), 1));
        let report = super::super::body::reload(&conn, &dir);
        let row = report.packs.iter().find(|p| p.name == "my-trackers").expect("listed");
        assert_eq!((row.state.as_str(), row.for_mod.as_str()), ("loaded", "trackers"), "{:?}", report.errors);
        // Saving again with the same id replaces it; another id adds.
        write_my_type(&conn, &dir, type_json("guild_patience", r#","thresholds":[{"at":20,"dir":"down","line":"The guilds close their shutters."}]"#)).unwrap();
        write_my_type(&conn, &dir, type_json("army_morale", "")).unwrap();
        let d = Data::parse(&std::fs::read_to_string(dir.join("my-trackers.json")).unwrap()).unwrap();
        assert_eq!(d.types.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["guild_patience", "army_morale"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_click_goes_through_the_gate_and_a_refusal_comes_back_in_words() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        crate::trackers::types::use_packs(&[]);
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Wren", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "w.json".into(), json.into_bytes(), None).unwrap();
        let wren = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let sid = crate::chat::create_session(&conn, &[wren], None, "Kit").unwrap().id;
        crate::chat::append(&conn, &sid, "pc", None, "I count the sacks.").unwrap();
        let defs = crate::registry::all_defs(&crate::mods::rule_defs());
        let def = crate::registry::find(&defs, "trackers.use").unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::Session, &sid, Some("materials,popularity"), "session").unwrap();
        let ok = move_in(&conn, &sid, "Kit: gain(materials@Granary, 30, why=a delivery)", false).unwrap();
        assert!(ok.refusal.is_none());
        assert_eq!(ok.view.rows.iter().find(|r| r.id == "materials").unwrap().value, 30);
        let no = move_in(&conn, &sid, "Kit: spend(materials@Granary, 50)", false).unwrap();
        let r = no.refusal.expect("refused");
        assert_eq!(r.reason, "short");
        assert_eq!(no.view.rows.iter().find(|r| r.id == "materials").unwrap().value, 30, "nothing moved");
        assert!(no.view.rows.iter().find(|r| r.id == "materials").unwrap().history.iter().any(|h| h.kind == "refused"), "the refusal is in its history");
    }
}
