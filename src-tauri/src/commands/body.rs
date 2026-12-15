//! Body commands (D-171): the entity tracker panel reads body state here and
//! hands its edits back as claims through the same gate as everyone else.

use serde::Serialize;

use crate::body::{self, pack, rules, state};
use crate::library::LibraryState;

#[derive(Debug, Clone, Serialize)]
pub struct HeldView {
    pub item: String,
    pub label: String,
    pub hands: Vec<String>,
    pub profile: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BodyCard {
    pub id: String,
    pub name: String,
    pub posture: String,
    pub posture_label: String,
    pub base: String,
    pub custom: Option<String>,
    pub lifted: Vec<String>,
    pub support: Vec<String>,
    pub face: Option<String>,
    pub back_to: Option<String>,
    pub worn: Vec<state::Worn>,
    pub held: Vec<HeldView>,
    pub load_kg: f32,
    pub capacity_kg: f32,
    pub tier: String,
    pub pinned_by: Option<String>,
    /// Its own parts past the rig, each saying whether it is in play here.
    pub parts: Vec<PartView>,
    pub adult: bool,
    /// The stated age, and why there is none (the card doesn't say, or says two things).
    pub age: Option<u32>,
    pub age_note: Option<String>,
    /// Kept out of the gated families this scene.
    pub out: bool,
    /// What it feels, in its ladders' words (empty: at rest, or no ladders loaded).
    pub sensing: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PartView {
    pub id: String,
    pub def: String,
    pub label: String,
    pub family: String,
    pub gated: bool,
    pub in_play: bool,
    pub attrs: std::collections::BTreeMap<String, String>,
    pub card: Option<String>,
}

/// A family a scene can declare in.
#[derive(Debug, Clone, Serialize)]
pub struct FamilyView {
    pub id: String,
    pub label: String,
    pub gated: bool,
    pub declared: bool,
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContactView {
    pub from: String,
    pub limb: String,
    pub kind: state::Kind,
    pub to: String,
    pub region: Option<String>,
    pub pin: bool,
    pub words: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Distance {
    pub a: String,
    pub b: String,
    pub range: state::Range,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine {
    pub n: i64,
    pub source: String,
    pub claim: String,
    pub words: String,
    pub refused: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BodyView {
    pub on: bool,
    pub bodies: Vec<BodyCard>,
    pub anchors: Vec<String>,
    pub contacts: Vec<ContactView>,
    /// What is tied to what (the attach primitive).
    pub ties: Vec<TieView>,
    pub distances: Vec<Distance>,
    pub waiting: Vec<state::Waiting>,
    /// Newest first.
    pub log: Vec<LogLine>,
    /// The block exactly as the narrator gets it (without "you").
    pub block: String,
    /// Kyma's settings allow gated families.
    pub adult_ok: bool,
    /// Every family loaded, gated ones only when allowed.
    pub families: Vec<FamilyView>,
    pub scene: state::Scene,
    /// Claims the table forced past the body mod's rules, and who (D-177), newest first.
    pub overrides: Vec<crate::gate::Overridden>,
    /// Items the story named that no pack has, waiting for the person (slice 2b).
    pub new_items: Vec<body::items::Pending>,
    /// What became of earlier ones, newest first: added to My items, or left as narration.
    pub item_notes: Vec<state::ItemNote>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TieView {
    pub words: String,
    /// The bodies on either end.
    pub bodies: Vec<String>,
    /// Who tied it, and the claim that undoes it (`Name: untie(...)`).
    pub by: String,
    pub untie: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PostureView {
    pub slug: String,
    pub label: String,
    pub base: String,
    pub method: String,
    pub guard: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemView {
    pub slug: String,
    pub label: String,
    pub usual: String,
    pub allowed: Vec<String>,
    pub tags: Vec<String>,
    pub kg: f32,
    pub weapon: bool,
    pub profile: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackView {
    pub name: String,
    pub version: String,
    pub provenance: String,
    pub regions: Vec<String>,
    pub postures: Vec<PostureView>,
    pub items: Vec<ItemView>,
    pub verbs: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefusalView {
    pub reason: String,
    pub say: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoResult {
    pub view: BodyView,
    /// The gate said no; the GM may do it anyway.
    pub refusal: Option<RefusalView>,
}

pub fn view_of(conn: &rusqlite::Connection, session_id: &str) -> Result<BodyView, String> {
    let rows = body::rows(conn, session_id)?;
    let mut s = state::fold(&rows);
    s.adult_ok = crate::engine::settings::adult_on(conn);
    let p = pack::base();
    let bodies = s
        .bodies
        .iter()
        .map(|b| BodyCard {
            id: b.id.clone(),
            name: b.name.clone(),
            posture: b.posture.clone(),
            posture_label: rules::posture_words(b, p),
            base: b.base(p).to_string(),
            custom: b.custom.clone(),
            lifted: b.lifted.clone(),
            support: b.support(p),
            face: b.face.clone(),
            back_to: b.back_to.clone(),
            worn: b.worn.clone(),
            held: b
                .held
                .iter()
                .map(|h| HeldView { item: h.item.clone(), label: h.label.clone(), hands: h.hands.clone(), profile: p.item(&h.item).map(|i| i.profile()).unwrap_or_else(|| h.label.clone()) })
                .collect(),
            load_kg: b.load_kg(p),
            capacity_kg: b.capacity_kg,
            tier: b.load_tier(p).to_string(),
            pinned_by: s.pinned_by(&b.id).map(|c| c.from.clone()),
            // A gated part is listed only where gated families are allowed at all.
            parts: b
                .parts
                .iter()
                .filter(|x| x.tier.is_none() || s.adult_ok)
                .map(|x| PartView { id: x.id.clone(), def: x.def.clone(), label: rules::part_words(b, &x.id), family: x.family.clone(), gated: x.tier.is_some(), in_play: rules::in_play(&s, b, &x.id), attrs: x.attrs.clone(), card: x.card.clone() })
                .collect(),
            adult: b.adult,
            age: b.age,
            age_note: if b.age.is_some() { None } else { body::card_age(conn, session_id, &b.id).note },
            out: s.scene.out.contains(&b.id),
            sensing: body::sense::words(&s, b),
        })
        .collect();
    let contacts = s
        .contacts
        .iter()
        .filter(|c| body::contact_in_play(&s, c))
        .map(|c| ContactView {
            from: c.from.clone(),
            limb: c.limb.clone(),
            kind: c.kind,
            to: c.to.clone(),
            region: c.region.clone(),
            pin: c.pin,
            words: body::words(&s, &state::Event::Touch { contact: c.clone() }).unwrap_or_default(),
        })
        .collect();
    let ties = s
        .ties
        .iter()
        .filter_map(|t| {
            let words = body::words(&s, &state::Event::Attach { tie: t.clone() })?;
            let what = match (&t.what.part, &t.what.item) {
                (Some(r), _) => format!("{}.{r}", s.name(&t.what.to)),
                (None, Some(i)) => format!("{}.{i}", s.name(&t.what.to)),
                _ => s.name(&t.what.to),
            };
            Some(TieView {
                words: words.trim_start_matches("now: ").to_string(),
                bodies: [t.what.body(), t.to.body()].into_iter().flatten().map(str::to_string).collect(),
                by: t.by.clone(),
                untie: format!("{}: untie({what})", s.name(&t.by)),
            })
        })
        .collect();
    let mut distances = Vec::new();
    for (i, a) in s.bodies.iter().enumerate() {
        for b in &s.bodies[i + 1..] {
            distances.push(Distance { a: a.id.clone(), b: b.id.clone(), range: s.range(&a.id, &b.id) });
        }
    }
    // Each row in words against the state it led to.
    let mut walk = state::State::default();
    let mut log = Vec::new();
    for r in &rows {
        walk.apply(&r.event, r.n, &r.source, &r.claim);
        if let Some(w) = body::words(&walk, &r.event) {
            log.push(LogLine { n: r.n, source: r.source.clone(), claim: r.claim.clone(), words: w, refused: matches!(r.event, state::Event::Refused { .. }) });
        }
    }
    log.reverse();
    log.truncate(60);
    Ok(BodyView {
        on: s.on,
        block: if s.on { body::block(&s, None, &[]) } else { String::new() },
        bodies,
        anchors: s.anchors.clone(),
        contacts,
        ties,
        distances,
        waiting: s.waiting.clone(),
        log,
        adult_ok: s.adult_ok,
        families: p
            .all_families()
            .into_iter()
            .filter(|f| f.tier.is_none() || s.adult_ok)
            .map(|f| FamilyView { id: f.id.clone(), label: f.label.clone(), gated: f.tier.is_some(), declared: f.tier.is_none() || s.scene.families.contains(&f.id), parts: f.parts.iter().map(|d| d.label.clone()).collect() })
            .chain(s.adult_ok.then(|| FamilyView { id: body::port::CARD_FAMILY.into(), label: "Parts only a card names".into(), gated: true, declared: s.scene.families.iter().any(|f| f == body::port::CARD_FAMILY), parts: vec![] }))
            .collect(),
        scene: s.scene.clone(),
        overrides: crate::gate::overrides(conn, session_id)?.into_iter().filter(|o| o.mod_id == "body").collect(),
        new_items: body::items::pending(&s),
        item_notes: s.item_notes.iter().rev().cloned().collect(),
    })
}

#[tauri::command]
pub fn body_view(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::ensure(&conn, &session_id)?;
    view_of(&conn, &session_id)
}

#[tauri::command]
pub fn body_pack() -> PackView {
    let p = pack::base();
    PackView {
        name: p.name.clone(),
        version: p.version.clone(),
        provenance: p.provenance.clone(),
        regions: p.region_ids(),
        postures: p.postures.iter().map(|x| PostureView { slug: x.slug.clone(), label: x.label.clone(), base: x.base.clone(), method: x.method.clone(), guard: x.guard }).collect(),
        items: p
            .items
            .iter()
            .map(|i| ItemView { slug: i.slug.clone(), label: i.label.clone(), usual: i.usual.clone(), allowed: i.allowed.clone(), tags: i.tags.clone(), kg: i.kg, weapon: i.is_weapon(), profile: i.profile() })
            .collect(),
        verbs: body::VERBS.to_string(),
    }
}

/// Body tracking on or off for a session.
#[tauri::command]
pub fn body_track(session_id: String, on: bool, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::track(&conn, &session_id, on)?;
    view_of(&conn, &session_id)
}

/// The panel's edit: one claim line ("Mara: assume(kneeling)") through the
/// gate as the GM. Refused, nothing is written and the reason comes back;
/// `force` does it anyway (the GM is sovereign).
#[tauri::command]
pub fn body_do(session_id: String, claim: String, force: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<DoResult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    do_claim(&conn, &session_id, &claim, force.unwrap_or(false))
}

/// The seat at this screen (D-177). The Kyma app has one person at the
/// table, the one using it, and the host grants their seat table authority;
/// no model's turn ever gets a seat.
pub fn table_seat(conn: &rusqlite::Connection, session_id: &str) -> crate::gate::Seat {
    let name = crate::chat::get_session(conn, session_id).map(|v| v.user_name).ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "the GM".into());
    crate::gate::Seat { id: "gm".into(), name, table_authority: true }
}

pub fn do_claim(conn: &rusqlite::Connection, session_id: &str, claim: &str, force: bool) -> Result<DoResult, String> {
    let c = body::claims::parse_line(claim).ok_or("Write a claim as Name: verb(…).")?;
    let at = body::last_line(conn, session_id);
    if force {
        crate::gate::force(crate::mods::ALL, conn, session_id, at.as_deref(), &table_seat(conn, session_id), &c)?;
        return Ok(DoResult { view: view_of(conn, session_id)?, refusal: None });
    }
    let s = body::state_of(conn, session_id)?;
    let v = rules::judge(&s, &c, None);
    if let Some(r) = v.refusal {
        return Ok(DoResult { view: view_of(conn, session_id)?, refusal: Some(RefusalView { reason: r.reason, say: r.say }) });
    }
    body::commit(conn, session_id, "gm", at.as_deref(), None, &[c], false)?;
    Ok(DoResult { view: view_of(conn, session_id)?, refusal: None })
}

/// Put a thing in the room (a wall, a table, a rail) that bodies can lean on or stand on.
#[tauri::command]
pub fn body_anchor(session_id: String, name: String, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body_anchor_in(&conn, &session_id, &name)?;
    view_of(&conn, &session_id)
}

pub fn body_anchor_in(conn: &rusqlite::Connection, session_id: &str, name: &str) -> Result<(), String> {
    let name = name.trim().trim_start_matches("the ").trim().to_lowercase();
    if name.is_empty() || name.len() > 40 {
        return Err("Name the thing in a few words.".into());
    }
    let at = body::last_line(conn, session_id);
    body::write(conn, session_id, "gm", at.as_deref(), &format!("room({name})"), &state::Event::Anchor { name })?;
    Ok(())
}

/// Allow or let go of a refused claim that waits on the player or GM.
#[tauri::command]
pub fn body_settle(session_id: String, n: i64, allow: bool, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    settle(&conn, &session_id, n, allow)?;
    view_of(&conn, &session_id)
}

/// Close a waiting refusal; allowed, the seat at this screen forces it.
pub fn settle(conn: &rusqlite::Connection, session_id: &str, n: i64, allow: bool) -> Result<(), String> {
    if let Some(c) = body::settle(conn, session_id, n, allow)? {
        let at = body::last_line(conn, session_id);
        crate::gate::force(crate::mods::ALL, conn, session_id, at.as_deref(), &table_seat(conn, session_id), &c)?;
    }
    Ok(())
}

// ───────────────────────── items that grow by accept (slice 2b) ─────────────────────────

/// The person's own items pack: one file in the packs folder, written by Accept.
pub const MY_ITEMS: &str = "my-items";

fn my_items_path(conn: &rusqlite::Connection, app_data: &std::path::Path) -> std::path::PathBuf {
    packs_dir(conn, app_data).join("body").join("my-items.json")
}

/// Add the item to `my-items.json` (made on first use), keeping the ones already there.
pub fn write_my_item(conn: &rusqlite::Connection, app_data: &std::path::Path, g: &body::items::Guess) -> Result<(), String> {
    let path = my_items_path(conn, app_data);
    let mut pack: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({ "name": MY_ITEMS, "version": "1", "extends": body::pack::base().name, "provenance": "Items you accepted while playing", "items": [] }));
    let list = pack["items"].as_array_mut().ok_or("My items is not a list of items.")?;
    list.retain(|i| i["slug"] != g.slug);
    list.push(body::items::as_entry(g));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(&pack).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Accept a pending item: it goes into My items, the packs are read again, and
/// the claims held for it land (or are closed with their reason). Returns what landed.
pub fn item_accept_in(conn: &rusqlite::Connection, app_data: &std::path::Path, session_id: &str, slug: &str) -> Result<Vec<String>, String> {
    let p = body::pending_items(conn, session_id)?.into_iter().find(|p| p.slug == slug).ok_or("That item is no longer waiting.")?;
    write_my_item(conn, app_data, &p.guess)?;
    let loaded = reload(conn, app_data);
    if let Some(e) = loaded.errors.iter().find(|e| e.contains(MY_ITEMS)) {
        return Err(format!("My items could not be read: {e}"));
    }
    body::item_added(conn, session_id, slug)
}

pub fn item_decline_in(conn: &rusqlite::Connection, session_id: &str, slug: &str) -> Result<(), String> {
    body::item_declined(conn, session_id, slug)
}

/// With "Add small props myself" on, take in the pending items that are plain props.
/// Weapons, clothes and anything unknown-looking always wait. Returns the labels added.
pub fn auto_items(conn: &rusqlite::Connection, app_data: &std::path::Path, session_id: &str) -> Result<Vec<String>, String> {
    let ds = crate::registry::all_defs(&crate::mods::rule_defs());
    let def = crate::registry::find(&ds, "play.auto_items")?;
    if crate::registry::resolve(conn, def, &crate::registry::Ctx::of_session(conn, session_id)).value != "on" {
        return Ok(Vec::new());
    }
    let mut added = Vec::new();
    for p in body::pending_items(conn, session_id)? {
        if p.guess.small {
            item_accept_in(conn, app_data, session_id, &p.slug)?;
            added.push(p.label);
        }
    }
    Ok(added)
}

#[tauri::command]
pub fn body_item_accept(session_id: String, slug: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    item_accept_in(&conn, &app_data, &session_id, &slug)?;
    view_of(&conn, &session_id)
}

#[tauri::command]
pub fn body_item_decline(session_id: String, slug: String, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    item_decline_in(&conn, &session_id, &slug)?;
    view_of(&conn, &session_id)
}

// ───────────────────────── parts, the scene, the opt-in ─────────────────────────

/// What a scene has in play (ruling 1): the gated families declared in, and
/// the bodies kept out of them. Gated families need Kyma's settings on.
#[tauri::command]
pub fn body_scene(session_id: String, families: Vec<String>, out: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::set_scene(&conn, &session_id, families, out)?;
    view_of(&conn, &session_id)
}

/// State a body's age (none clears it); adult is 18 or over (D-188). The card
/// is ported again, so the gated parts it names come in (or go).
#[tauri::command]
pub fn body_age(session_id: String, id: String, age: Option<u32>, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::set_age(&conn, &session_id, &id, age)?;
    view_of(&conn, &session_id)
}

/// The table's edit of a body's parts, as rows (`part`, `count`, `attrs`, `text`).
#[tauri::command]
pub fn body_parts(session_id: String, id: String, rows: Vec<body::port::Row>, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::set_parts(&conn, &session_id, &id, &rows)?;
    view_of(&conn, &session_id)
}

/// Add a part (or more arms: `shoulder` with a count of 4) to a body.
#[tauri::command]
pub fn body_part_add(session_id: String, id: String, row: body::port::Row, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::add_parts(&conn, &session_id, &id, &row)?;
    view_of(&conn, &session_id)
}

/// Take a part (every instance of its definition) off a body.
#[tauri::command]
pub fn body_part_remove(session_id: String, id: String, def: String, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::remove_parts(&conn, &session_id, &id, &def)?;
    view_of(&conn, &session_id)
}

/// Set or clear one attribute on one of a body's parts.
#[tauri::command]
pub fn body_attr(session_id: String, id: String, part: String, key: String, value: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::set_attr(&conn, &session_id, &id, &part, &key, value)?;
    view_of(&conn, &session_id)
}

/// What a body (or one part) feels goes back to rest.
#[tauri::command]
pub fn body_ease(session_id: String, id: String, part: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::ease(&conn, &session_id, &id, part.as_deref())?;
    view_of(&conn, &session_id)
}

/// The verbs the gate didn't know, most seen first: where new aliases come from.
#[tauri::command]
pub fn body_unknown_verbs(lib: tauri::State<'_, LibraryState>) -> Result<Vec<(String, i64)>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::unknown_verbs(&conn)
}

/// Port a body's card again (after a pack or the settings changed).
#[tauri::command]
pub fn body_port(session_id: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<BodyView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    body::report(&conn, &session_id, &id)?;
    view_of(&conn, &session_id)
}

/// Kyma's own packs folder, the default: `<app data>/packs` (D-178: one
/// folder per pack inside it; loose body packs also in its `body/` folder).
pub fn default_packs_dir(app_data: &std::path::Path) -> std::path::PathBuf {
    app_data.join("packs")
}

/// The packs folder: the one the person chose in Settings (`packs.dir`), else
/// Kyma's own. A chosen folder can be shared with other apps reading the same
/// cards and assets.
pub fn packs_dir(conn: &rusqlite::Connection, app_data: &std::path::Path) -> std::path::PathBuf {
    match crate::engine::settings::get(conn, "packs.dir") {
        Some(d) if !d.trim().is_empty() => std::path::PathBuf::from(d),
        _ => default_packs_dir(app_data),
    }
}

/// What loading did, for Settings: the loader's report.
pub type PacksLoaded = crate::packs::Report;

/// The loose pack files in a folder and in its `body/` folder, as (file, text).
/// Other JSON in a shared folder (cards, assets) has no `extends` and isn't a
/// pack, so it's passed over without a problem reported.
#[cfg(test)]
pub fn pack_files(dir: &std::path::Path) -> (Vec<(String, String)>, Vec<String>) {
    let (found, errors) = crate::packs::discover(dir);
    (found.into_iter().filter(|f| matches!(f.origin, crate::packs::Origin::Folder(_)) && f.texts.len() == 1).flat_map(|f| f.texts).collect(), errors)
}

/// Load every pack (`packs::load`): the mods' and the app's built-in ones and
/// the folder's, minus those switched off. A pack with a gated family or item
/// loads only with gated families switched on.
pub fn load_packs(dir: &std::path::Path, adult_on: bool, off: &[String]) -> PacksLoaded {
    crate::packs::load(crate::mods::ALL, crate::app_packs::builtin(), &[dir.to_path_buf()], off, adult_on)
}

/// Read the packs again with this app's settings.
pub fn reload(conn: &rusqlite::Connection, app_data: &std::path::Path) -> PacksLoaded {
    load_packs(&packs_dir(conn, app_data), crate::engine::settings::adult_on(conn), &crate::packs::off(conn))
}

#[tauri::command]
pub fn body_packs_reload(app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<PacksLoaded, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(reload(&conn, &app_data))
}

/// Switch a pack on or off for this app (D-178), then read the packs again.
#[tauri::command]
pub fn packs_set_on(name: String, on: bool, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<PacksLoaded, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::packs::set_on(&conn, &name, on)?;
    Ok(reload(&conn, &app_data))
}

/// Where packs are read from, and whether the person chose it.
#[derive(Debug, Clone, Serialize)]
pub struct PacksFolder {
    pub dir: String,
    pub default_dir: String,
    pub chosen: bool,
}

fn packs_folder(conn: &rusqlite::Connection, app_data: &std::path::Path) -> PacksFolder {
    let default_dir = default_packs_dir(app_data);
    // Kyma's own folder exists, so "show the folder" always has somewhere to go.
    let _ = std::fs::create_dir_all(&default_dir);
    let dir = packs_dir(conn, app_data);
    PacksFolder { chosen: dir != default_dir, dir: dir.to_string_lossy().to_string(), default_dir: default_dir.to_string_lossy().to_string() }
}

#[tauri::command]
pub fn settings_packs_get(app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<PacksFolder, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(packs_folder(&conn, &app_data))
}

/// Choose the packs folder (none goes back to Kyma's own). The packs are
/// loaded again from it.
#[tauri::command]
pub fn settings_packs_set(dir: Option<String>, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<PacksFolder, String> {
    use tauri::Manager;
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    set_packs_dir(&conn, dir.as_deref())?;
    let f = packs_folder(&conn, &app_data);
    reload(&conn, &app_data);
    Ok(f)
}

/// Save the chosen packs folder; it must be a folder that exists.
pub fn set_packs_dir(conn: &rusqlite::Connection, dir: Option<&str>) -> Result<(), String> {
    match dir.map(str::trim).filter(|d| !d.is_empty()) {
        None => crate::engine::settings::set(conn, "packs.dir", ""),
        Some(d) => {
            if !std::path::Path::new(d).is_dir() {
                return Err(format!("{d} isn't a folder Kyma can read."));
            }
            crate::engine::settings::set(conn, "packs.dir", d)
        }
    }
}

#[tauri::command]
pub fn settings_adult_get(lib: tauri::State<'_, LibraryState>) -> Result<crate::engine::settings::Adult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(crate::engine::settings::adult(&conn))
}

/// Switch gated families on (with the person's word that they are an adult)
/// or off. The packs folder is loaded again either way.
#[tauri::command]
pub fn settings_adult_set(on: bool, attest: bool, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<crate::engine::settings::Adult, String> {
    use tauri::Manager;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let a = crate::engine::settings::set_adult(&conn, on, attest)?;
    if let Ok(dir) = app.path().app_data_dir() {
        reload(&conn, &dir);
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{params, Connection};

    /// Lab's acceptance checks against a pack folder (the 2026-10-22 pack
    /// draft), run locally and structurally only: nothing here goes to a model.
    /// `KYMA_PACK_DIR=<folder with the packs> cargo test --lib pack_draft_acceptance -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pack_draft_acceptance() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let dir = std::path::PathBuf::from(std::env::var("KYMA_PACK_DIR").expect("KYMA_PACK_DIR"));
        // Attestation off: the tierless pack loads, the gated ones are held back whole.
        let off = load_packs(&dir, false, &[]);
        println!("off: {off:?}");
        assert!(off.errors.is_empty(), "{:?}", off.errors);
        assert!(!off.loaded.is_empty(), "the ungated packs load: {off:?}");
        assert_eq!(off.held_back.len(), 2);
        assert!(pack::overlays().iter().all(|p| !p.gated()));
        // Restraints ride ungated (the anchor doctrine): no ungated pack's items gate.
        assert!(pack::overlays().iter().flat_map(|p| p.items.iter()).all(|i| body::rules::gated_item(Some(i)).is_none()), "restraints are ungated");
        // Parts every body has (a default family) are there with gated content off.
        let every: Vec<String> = pack::base().all_families().iter().filter(|f| f.default).flat_map(|f| f.parts.iter().map(|d| d.id.clone())).collect();
        println!("on every body: {every:?}");
        // Attestation on: all three, and the adult ones gate as wholes.
        let on = load_packs(&dir, true, &[]);
        println!("on: loaded {:?} errors {:?}", on.loaded, on.errors);
        for w in &on.warnings {
            println!("  note: {w}");
        }
        assert!(on.errors.is_empty(), "{:?}", on.errors);
        assert_eq!(on.loaded.len(), off.loaded.len() + 2);
        let furniture: Vec<String> = pack::overlays().iter().flat_map(|p| p.furniture.iter().map(|f| f.slug.clone())).collect();
        println!("furniture: {furniture:?}");
        let packs = pack::overlays();
        let gated: Vec<&str> = packs.iter().filter(|p| p.gated()).map(|p| p.name.as_str()).collect();
        assert_eq!(gated.len(), 2, "{gated:?}");
        let equipment = packs.iter().find(|p| p.families.iter().any(|f| f.parts.is_empty() && f.tier.is_some())).unwrap();
        assert!(equipment.items.iter().all(|i| body::rules::gated_item(Some(i)).is_some()), "equipment stays gated");
        // Erah's acceptance configuration, in the modular kit.
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
        body::track(&conn, "s", true).unwrap();
        body::set_age(&conn, "s", crate::gate::PLAYER, Some(30)).unwrap();
        let fams: Vec<String> = pack::base().all_families().iter().filter(|f| f.tier.is_some()).map(|f| f.id.clone()).collect();
        body::set_scene(&conn, "s", fams, vec![]).unwrap();
        let row = |p: &str| body::port::Row { part: p.into(), ..Default::default() };
        body::set_parts(&conn, "s", crate::gate::PLAYER, &[row("futanari_penis"), row("vaginal_canal"), row("cervix"), row("ovaries")]).unwrap();
        for (k, v) in [("placement", "clitoral"), ("can_orgasm", "yes"), ("produces_semen", "no"), ("can_impregnate", "no")] {
            body::set_attr(&conn, "s", crate::gate::PLAYER, "futanari_penis", k, Some(v.into())).unwrap();
        }
        let s = body::state_of(&conn, "s").unwrap();
        let b = s.body(crate::gate::PLAYER).unwrap();
        let ids: Vec<&str> = b.parts.iter().map(|x| x.id.as_str()).collect();
        println!("parts: {ids:?}");
        let hidden: Vec<&str> = b.parts.iter().filter(|x| pack::base().family(&x.family).and_then(|f| f.parts.iter().find(|d| d.id == x.def)).is_some_and(|d| d.hidden)).map(|x| x.id.as_str()).collect();
        println!("carried, not listed: {hidden:?}");
        for p in ["futanari_penis", "vaginal_canal", "cervix", "ovaries"] {
            assert!(ids.iter().any(|x| x.starts_with(p)), "{p} in {ids:?}");
        }
        assert!(!ids.iter().any(|x| x.starts_with("testicle")), "absence is non-declaration");
        let fp = b.parts.iter().find(|x| x.id.starts_with("futanari_penis")).unwrap();
        assert_eq!(fp.attrs.get("placement").map(String::as_str), Some("clitoral"));
        assert_eq!(fp.attrs.get("produces_semen").map(String::as_str), Some("no"));
        // The stim loop: these packs declare no ladder yet, so it costs nothing.
        let ladders: Vec<String> = pack::base().all_families().iter().flat_map(|f| f.attrs.iter().filter(|a| a.ladder().is_some()).map(|a| a.id.clone())).collect();
        println!("ladders declared: {ladders:?}");
        pack::clear_overlays();
    }

    fn items_db(tag: &str) -> (Connection, std::path::PathBuf) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
        body::track(&conn, "s", true).unwrap();
        let dir = std::env::temp_dir().join(format!("kyma-myitems-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (conn, dir)
    }

    fn say(conn: &Connection, line: &str, claim: &str) -> String {
        let m = crate::chat::append(conn, "s", "pc", None, line).unwrap();
        let c = body::claims::parse_line(claim).unwrap();
        body::commit(conn, "s", "pc", Some(&m.id), Some("pc"), &[c], true).unwrap();
        m.id
    }

    #[test]
    fn a_new_item_waits_then_lands_when_accepted() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let (conn, dir) = items_db("lemon");
        say(&conn, "I take the glass of lemonade.", "Mara: pick_up(glass of lemonade)");
        let v = view_of(&conn, "s").unwrap();
        assert!(v.bodies[0].held.is_empty(), "not in the record before the person says");
        assert_eq!(v.new_items.len(), 1);
        assert_eq!(v.new_items[0].label, "glass of lemonade");
        // Named again, still one entry (two claims held for it).
        say(&conn, "I sip.", "Mara: pick_up(glass of lemonade)");
        let v = view_of(&conn, "s").unwrap();
        assert_eq!(v.new_items.len(), 1);
        assert_eq!(v.new_items[0].claims.len(), 2);
        let landed = item_accept_in(&conn, &dir, "s", "glass_of_lemonade").unwrap();
        assert!(!landed.is_empty(), "the held claim lands");
        let v = view_of(&conn, "s").unwrap();
        assert!(v.new_items.is_empty());
        assert!(v.waiting.iter().all(|w| w.reason != body::items::REASON), "nothing left waiting on it");
        assert_eq!(v.bodies[0].held.len(), 1);
        assert_eq!(v.item_notes[0].state, "added");
        let file = std::fs::read_to_string(dir.join("packs").join("body").join("my-items.json")).unwrap();
        assert!(file.contains("glass_of_lemonade") && file.contains("\"extends\""));
        // From now on it is a known item: no chip.
        say(&conn, "I set it down.", "Mara: put_down(glass of lemonade)");
        assert!(view_of(&conn, "s").unwrap().bodies[0].held.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_declined_item_stays_narration_and_is_not_asked_again() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let (conn, dir) = items_db("decl");
        say(&conn, "I take the letter.", "Mara: pick_up(sealed letter)");
        item_decline_in(&conn, "s", "sealed_letter").unwrap();
        let v = view_of(&conn, "s").unwrap();
        assert!(v.new_items.is_empty() && v.waiting.is_empty());
        assert_eq!(v.item_notes[0].state, "declined");
        say(&conn, "I read it again.", "Mara: pick_up(sealed letter)");
        let v = view_of(&conn, "s").unwrap();
        assert!(v.new_items.is_empty(), "declined: not a chip again");
        assert!(v.bodies[0].held.is_empty());
        assert!(v.log.iter().any(|l| l.refused && l.words.contains("isn't tracking")), "said in plain words");
        assert!(!dir.join("packs").join("body").join("my-items.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pending_item_made_after_a_rewind_point_is_dropped() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let (conn, dir) = items_db("rew");
        let first = crate::chat::append(&conn, "s", "pc", None, "We sit.").unwrap();
        say(&conn, "I take the flagon.", "Mara: pick_up(blue flagon)");
        assert_eq!(view_of(&conn, "s").unwrap().new_items.len(), 1);
        crate::chat::rewind_to(&conn, "s", &first.id).unwrap();
        assert!(view_of(&conn, "s").unwrap().new_items.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_accept_takes_small_props_only_and_is_off_by_default() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let (conn, dir) = items_db("auto");
        say(&conn, "I pick up the mug.", "Mara: pick_up(tin mug)");
        say(&conn, "I take the blade.", "Mara: pick_up(rusty blade)");
        assert!(auto_items(&conn, &dir, "s").unwrap().is_empty(), "off by default");
        let ds = crate::registry::all_defs(&crate::mods::rule_defs());
        let def = crate::registry::find(&ds, "play.auto_items").unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some("on"), "test").unwrap();
        assert_eq!(auto_items(&conn, &dir, "s").unwrap(), vec!["tin mug".to_string()]);
        let v = view_of(&conn, "s").unwrap();
        assert_eq!(v.new_items.len(), 1, "the blade still waits for a look");
        assert_eq!(v.new_items[0].slug, "rusty_blade");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_panel_edits_through_the_gate_and_may_force() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
        body::track(&conn, "s", true).unwrap();
        let r = do_claim(&conn, "s", "Mara: assume(supine)", false).unwrap();
        assert!(r.refusal.is_none());
        let r = do_claim(&conn, "s", "Mara: jump()", false).unwrap();
        assert_eq!(r.refusal.unwrap().reason, "not-on-their-feet");
        assert!(r.view.log.iter().all(|l| !l.refused), "a GM's refused try isn't written");
        let r = do_claim(&conn, "s", "Mara: stand()", true).unwrap();
        assert_eq!(r.view.bodies[0].posture, "standing");
        assert!(r.view.block.contains("Mara: standing"));
        // Table authority (D-177): the force is on the record, with whose seat it was.
        assert_eq!(r.view.overrides.len(), 1);
        assert_eq!((r.view.overrides[0].by.as_str(), r.view.overrides[0].by_name.as_str(), r.view.overrides[0].claim.as_str()), ("gm", "Mara", "Mara: stand()"));
        let r = do_claim(&conn, "s", "Mara: assume(supine)", false).unwrap();
        assert_eq!(r.view.overrides.len(), 1, "a claim the gate allows is no override");
        let jump = do_claim(&conn, "s", "Mara: jump()", false).unwrap();
        assert!(jump.refusal.is_some());
    }

    #[test]
    fn only_a_seat_with_table_authority_forces() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
        body::track(&conn, "s", true).unwrap();
        let c = body::claims::parse_line("Mara: assume(supine)").unwrap();
        let guest = crate::gate::Seat { id: "seat-2".into(), name: "Ola".into(), table_authority: false };
        assert!(crate::gate::force(crate::mods::ALL, &conn, "s", None, &guest, &c).unwrap_err().contains("doesn't hold table authority"));
        assert!(crate::gate::overrides(&conn, "s").unwrap().is_empty());
        let host = table_seat(&conn, "s");
        assert!(crate::gate::force(crate::mods::ALL, &conn, "s", None, &host, &c).unwrap().is_none(), "nothing refused it");
        let o = crate::gate::overrides(&conn, "s").unwrap();
        assert_eq!((o.len(), o[0].mod_id.as_str(), o[0].reason.as_str()), (1, "body", ""));
        crate::gate::delete_session(crate::mods::ALL, &conn, "s").unwrap();
        assert!(crate::gate::overrides(&conn, "s").unwrap().is_empty());
    }

    #[test]
    fn the_panel_lists_gated_families_only_with_the_setting_on() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
        body::track(&conn, "s", true).unwrap();
        let v = view_of(&conn, "s").unwrap();
        assert!(!v.adult_ok && v.families.iter().all(|f| !f.gated), "off: no gated family is even listed");
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        let v = view_of(&conn, "s").unwrap();
        assert!(v.adult_ok && v.families.iter().any(|f| f.id == body::port::CARD_FAMILY && f.gated && !f.declared));
        assert!(!v.bodies[0].adult && v.bodies[0].age.is_none(), "nobody is adult until an age is stated");
        assert_eq!(v.bodies[0].age_note.as_deref(), Some("no card"));
    }

    #[test]
    fn packs_come_from_the_folder_chosen_and_its_body_folder() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let app_data = std::path::Path::new("/kyma-app-data");
        assert_eq!(packs_dir(&conn, app_data), default_packs_dir(app_data), "Kyma's own folder until one is chosen");
        let dir = std::env::temp_dir().join(format!("kyma-packs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("body")).unwrap();
        std::fs::write(dir.join("one.json"), r#"{"name":"one","extends":"body-base"}"#).unwrap();
        std::fs::write(dir.join("body").join("two.json"), r#"{"name":"two","extends":"body-base"}"#).unwrap();
        std::fs::write(dir.join("kit.card.json"), r#"{"spec":"chara_card_v2","data":{"name":"Kit"}}"#).unwrap();
        std::fs::write(dir.join("notes.txt"), "not json").unwrap();
        assert!(set_packs_dir(&conn, Some("/no/such/folder")).is_err());
        set_packs_dir(&conn, Some(dir.to_str().unwrap())).unwrap();
        assert_eq!(packs_dir(&conn, app_data), dir);
        let (files, errors) = pack_files(&packs_dir(&conn, app_data));
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        let two = std::path::Path::new("body").join("two.json").to_string_lossy().to_string();
        assert_eq!(names, vec![two.as_str(), "one.json"], "the body folder and the folder itself; the card and the notes are passed over");
        assert!(errors.is_empty(), "a card in a shared folder isn't a problem");
        set_packs_dir(&conn, None).unwrap();
        assert_eq!(packs_dir(&conn, app_data), default_packs_dir(app_data), "cleared, back to Kyma's own");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
