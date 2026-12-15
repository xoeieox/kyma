//! Readings and the cast view (SCENE-ENGINE r4 §3.1, §3.5; build step S1).
//!
//! A reading is an overlay beside one character version: weighted primaries,
//! shadows, and (from S2) a "holds to" list. It never touches the card. A new
//! version with no reading of its own uses its nearest ancestor's, shown as
//! inherited. T/C/V is never stored: it is arithmetic over two readings, done
//! when a cast needs it.
//!
//! S1 wrote authored (hand-entered) readings. S2 adds assisted ones: Kyma
//! proposes a reading in the background after import (`decompose`,
//! `reading_queue`), saved as `pending` and used at once, labelled as not
//! reviewed until someone accepts it. The sample cast (the archetype
//! canonicals, D-047) reads from the pack.
//!
//! No model calls here.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::archetypes::party::{compute_party_matrix, Aggregates, Highlights};
use crate::archetypes::perception::{Cue, Mind};
use crate::archetypes::tcv::{compute_pair_scores, PairScores, Scales};
use crate::archetypes::{pack, sample_cast, EngineCharacter, Weighted};

pub const READINGS_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS reading (
    character_id TEXT PRIMARY KEY REFERENCES character(id),
    primary_json TEXT NOT NULL,
    shadow_json TEXT NOT NULL DEFAULT '[]',
    holds_to_json TEXT NOT NULL DEFAULT '[]',
    how TEXT NOT NULL,
    catalog_hash TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
"#;

/// v8 (S2): the model's notes per primitive, how an assisted reading was made,
/// and the background reading jobs that survive a restart.
pub const READINGS_SCHEMA_V8: &str = r#"
ALTER TABLE reading ADD COLUMN notes_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE reading ADD COLUMN method_json TEXT NOT NULL DEFAULT '{}';
CREATE TABLE IF NOT EXISTS reading_job (
    character_id TEXT PRIMARY KEY REFERENCES character(id),
    replace_pending INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    queued_at TEXT NOT NULL
);
"#;

pub const MAX_PRIMARY: usize = 7;
pub const MAX_SHADOW: usize = 4;
pub const MAX_CAST: usize = 6;

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// A "holds to" line (D-043), read from a *Won't do* phrase. Its primitives
/// count as primaries in scoring once read (pending or accepted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HoldsTo {
    pub phrase: String,
    #[serde(default)]
    pub primitives: Vec<Weighted>,
    /// "all", or a description, or names; S1 stores it untouched.
    #[serde(default)]
    pub toward: serde_json::Value,
    /// written | pending | accepted
    pub state: String,
    /// Which primitives were picked and why (assisted readings).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reading {
    pub character_id: String,
    pub primary: Vec<Weighted>,
    pub shadow: Vec<Weighted>,
    pub holds_to: Vec<HoldsTo>,
    /// authored | assisted
    pub how: String,
    pub catalog_hash: String,
    /// pending | accepted
    pub status: String,
    /// The version this reading was written for, when it isn't `character_id`'s own.
    pub inherited_from: Option<String>,
    pub updated_at: String,
    /// Per primitive id: the model's `rationale`, `trigger`, `manifestation`.
    pub notes: serde_json::Value,
    /// For assisted readings: `{lane, model, prompt_version}`.
    pub method: serde_json::Value,
}

/// Check ids against the catalog, drop non-positive weights, and normalize
/// primaries to sum to 1 (4 places). Shadows keep independent weights in (0, 1].
pub fn validate(primary: &[Weighted], shadow: &[Weighted]) -> Result<(Vec<Weighted>, Vec<Weighted>), String> {
    let p = pack();
    let known = |w: &Weighted| -> Result<(), String> {
        if p.primitive(&w.primitive_id).is_none() {
            return Err(format!("“{}” isn't in the primitive catalog", w.primitive_id));
        }
        if !w.weight.is_finite() || w.weight < 0.0 {
            return Err(format!("{} has a weight that isn't a positive number", w.primitive_id));
        }
        Ok(())
    };
    let mut prim: Vec<Weighted> = Vec::new();
    for w in primary {
        known(w)?;
        if w.weight == 0.0 {
            continue;
        }
        if prim.iter().any(|x| x.primitive_id == w.primitive_id) {
            return Err(format!("{} is listed twice", w.primitive_id));
        }
        prim.push(w.clone());
    }
    if prim.is_empty() {
        return Err("A reading needs at least one primary".to_string());
    }
    if prim.len() > MAX_PRIMARY {
        return Err(format!("A reading has at most {MAX_PRIMARY} primaries"));
    }
    let total: f64 = prim.iter().map(|w| w.weight).sum();
    for w in &mut prim {
        w.weight = crate::archetypes::round_to(w.weight / total, 4);
    }
    let mut shad: Vec<Weighted> = Vec::new();
    for w in shadow {
        known(w)?;
        if w.weight == 0.0 {
            continue;
        }
        if w.weight > 1.0 {
            return Err(format!("{}: a shadow's weight is at most 1", w.primitive_id));
        }
        if shad.iter().any(|x| x.primitive_id == w.primitive_id) || prim.iter().any(|x| x.primitive_id == w.primitive_id) {
            return Err(format!("{} is listed twice", w.primitive_id));
        }
        shad.push(Weighted { primitive_id: w.primitive_id.clone(), weight: crate::archetypes::round_to(w.weight, 4) });
    }
    if shad.len() > MAX_SHADOW {
        return Err(format!("A reading has at most {MAX_SHADOW} shadows"));
    }
    Ok((prim, shad))
}

fn row_reading(conn: &Connection, character_id: &str) -> Result<Option<Reading>, String> {
    conn.query_row(
        "SELECT primary_json, shadow_json, holds_to_json, how, catalog_hash, status, updated_at, notes_json, method_json
         FROM reading WHERE character_id = ?1",
        params![character_id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
            ))
        },
    )
    .optional()
    .map_err(|e| e.to_string())?
    .map(|(p, s, h, how, hash, status, updated_at, notes, method)| {
        Ok(Reading {
            character_id: character_id.to_string(),
            primary: serde_json::from_str(&p).map_err(|e| e.to_string())?,
            shadow: serde_json::from_str(&s).map_err(|e| e.to_string())?,
            holds_to: serde_json::from_str(&h).map_err(|e| e.to_string())?,
            how,
            catalog_hash: hash,
            status,
            inherited_from: None,
            updated_at,
            notes: serde_json::from_str(&notes).map_err(|e| e.to_string())?,
            method: serde_json::from_str(&method).map_err(|e| e.to_string())?,
        })
    })
    .transpose()
}

/// The reading for a character version: its own, else its nearest ancestor's.
pub fn get_reading(conn: &Connection, character_id: &str) -> Result<Option<Reading>, String> {
    let mut id = character_id.to_string();
    for _ in 0..64 {
        if let Some(mut r) = row_reading(conn, &id)? {
            if id != character_id {
                r.inherited_from = Some(id);
                r.character_id = character_id.to_string();
            }
            return Ok(Some(r));
        }
        let parent: Option<String> = conn
            .query_row("SELECT parent_id FROM character WHERE id = ?1", params![id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
        match parent {
            Some(p) => id = p,
            None => return Ok(None),
        }
    }
    Ok(None)
}

fn character_exists(conn: &Connection, character_id: &str) -> Result<bool, String> {
    Ok(conn
        .query_row("SELECT 1 FROM character WHERE id = ?1", params![character_id], |_| Ok(()))
        .optional()
        .map_err(|e| e.to_string())?
        .is_some())
}

/// Check "holds to" lines: the author's phrase kept verbatim, ids against the
/// catalog, each line's weights normalized to 1. A line with no primitives is
/// `written` (stored, not yet read).
pub fn validate_holds_to(lines: &[HoldsTo]) -> Result<Vec<HoldsTo>, String> {
    let mut out = Vec::new();
    for h in lines {
        let phrase = h.phrase.trim();
        if phrase.is_empty() {
            continue;
        }
        let mut prims: Vec<Weighted> = Vec::new();
        for w in &h.primitives {
            if pack().primitive(&w.primitive_id).is_none() {
                return Err(format!("“{}” isn't in the primitive catalog", w.primitive_id));
            }
            if w.weight.is_finite() && w.weight > 0.0 && !prims.iter().any(|x| x.primitive_id == w.primitive_id) {
                prims.push(w.clone());
            }
        }
        let total: f64 = prims.iter().map(|w| w.weight).sum();
        for w in &mut prims {
            w.weight = crate::archetypes::round_to(w.weight / total, 4);
        }
        let state = match (prims.is_empty(), h.state.as_str()) {
            (true, _) => "written",
            (false, "accepted") => "accepted",
            (false, _) => "pending",
        };
        out.push(HoldsTo { phrase: phrase.to_string(), primitives: prims, toward: h.toward.clone(), state: state.into(), why: h.why.clone() });
    }
    Ok(out)
}

/// Save a reading someone wrote or reviewed, for this version. It's accepted:
/// a person stands behind it. A reading Kyma proposed stays `assisted` after
/// review; anything else is `authored`. `holds_to: None` keeps the stored
/// lines; reviewed lines that were read become accepted.
pub fn save_reviewed(
    conn: &Connection,
    character_id: &str,
    primary: &[Weighted],
    shadow: &[Weighted],
    holds_to: Option<&[HoldsTo]>,
) -> Result<Reading, String> {
    if !character_exists(conn, character_id)? {
        return Err("That character isn't in your library".to_string());
    }
    let (prim, shad) = validate(primary, shadow)?;
    let own = row_reading(conn, character_id)?;
    let holds = match holds_to {
        Some(h) => validate_holds_to(h)?
            .into_iter()
            .map(|mut h| {
                if h.state == "pending" {
                    h.state = "accepted".into();
                }
                h
            })
            .collect(),
        None => own.as_ref().map(|r| r.holds_to.clone()).unwrap_or_default(),
    };
    let how = match &own {
        Some(r) if r.how == "assisted" => "assisted",
        _ => "authored",
    };
    let t = now();
    conn.execute(
        "INSERT INTO reading (character_id, primary_json, shadow_json, holds_to_json, how, catalog_hash, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'accepted', ?7, ?7)
         ON CONFLICT(character_id) DO UPDATE SET primary_json = ?2, shadow_json = ?3, holds_to_json = ?4,
           how = ?5, catalog_hash = ?6, status = 'accepted', updated_at = ?7",
        params![
            character_id,
            serde_json::to_string(&prim).map_err(|e| e.to_string())?,
            serde_json::to_string(&shad).map_err(|e| e.to_string())?,
            serde_json::to_string(&holds).map_err(|e| e.to_string())?,
            how,
            pack().catalog_hash,
            t
        ],
    )
    .map_err(|e| e.to_string())?;
    get_reading(conn, character_id)?.ok_or_else(|| "The reading didn't save".to_string())
}

/// What Kyma proposed for a character, ready to store.
#[derive(Debug, Clone, Default)]
pub struct Assisted {
    pub primary: Vec<Weighted>,
    pub shadow: Vec<Weighted>,
    pub holds_to: Vec<HoldsTo>,
    pub notes: serde_json::Value,
    pub method: serde_json::Value,
}

/// Store a proposed reading as `assisted` and `pending`. It never replaces a
/// reading a person wrote or reviewed, and it replaces an inherited or
/// pending one only when `replace_pending` (someone asked for a new read).
/// Returns false when it was set aside for one of those reasons.
pub fn save_assisted(conn: &Connection, character_id: &str, a: &Assisted, replace_pending: bool) -> Result<bool, String> {
    if !character_exists(conn, character_id)? {
        return Err("That character isn't in your library".to_string());
    }
    match get_reading(conn, character_id)? {
        Some(r) if r.inherited_from.is_none() && r.status == "accepted" => return Ok(false),
        Some(_) if !replace_pending => return Ok(false),
        _ => {}
    }
    let (prim, shad) = validate(&a.primary, &a.shadow)?;
    let holds = validate_holds_to(&a.holds_to)?;
    let t = now();
    conn.execute(
        "INSERT INTO reading (character_id, primary_json, shadow_json, holds_to_json, how, catalog_hash, status, created_at, updated_at, notes_json, method_json)
         VALUES (?1, ?2, ?3, ?4, 'assisted', ?5, 'pending', ?6, ?6, ?7, ?8)
         ON CONFLICT(character_id) DO UPDATE SET primary_json = ?2, shadow_json = ?3, holds_to_json = ?4,
           how = 'assisted', catalog_hash = ?5, status = 'pending', updated_at = ?6, notes_json = ?7, method_json = ?8",
        params![
            character_id,
            serde_json::to_string(&prim).map_err(|e| e.to_string())?,
            serde_json::to_string(&shad).map_err(|e| e.to_string())?,
            serde_json::to_string(&holds).map_err(|e| e.to_string())?,
            pack().catalog_hash,
            t,
            a.notes.to_string(),
            a.method.to_string()
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// The label a reading shows: none | inherited | authored | assisted
/// (reviewed) | unreviewed (Kyma's, not reviewed yet).
/// A reading as perception sees it (P1, who speaks next): each primitive
/// with the words for how it shows in this character. Kyma's notes give the
/// manifestation (primaries) and trigger (shadows); without notes, the
/// catalog description stands in. Read "holds to" lines count as primaries,
/// worded by the author's phrase and why.
pub fn mind_of(r: &Reading) -> Mind {
    let note = |pid: &str, key: &str| -> Option<String> {
        r.notes.get(pid).and_then(|n| n.get(key)).and_then(|v| v.as_str()).map(str::to_string)
    };
    let described = |pid: &str| pack().primitive(pid).map(|p| p.description.clone()).unwrap_or_default();
    let mut primary: Vec<Cue> = r
        .primary
        .iter()
        .map(|w| Cue {
            primitive_id: w.primitive_id.clone(),
            weight: w.weight,
            text: note(&w.primitive_id, "manifestation").unwrap_or_else(|| described(&w.primitive_id)),
        })
        .collect();
    for line in r.holds_to.iter().filter(|h| h.state != "written") {
        for w in &line.primitives {
            primary.push(Cue {
                primitive_id: w.primitive_id.clone(),
                weight: w.weight,
                text: format!("{} {}", line.phrase, line.why),
            });
        }
    }
    let shadow = r
        .shadow
        .iter()
        .map(|w| Cue {
            primitive_id: w.primitive_id.clone(),
            weight: w.weight,
            text: note(&w.primitive_id, "trigger").unwrap_or_else(|| described(&w.primitive_id)),
        })
        .collect();
    Mind { id: r.character_id.clone(), primary, shadow }
}

pub fn reading_label(r: Option<&Reading>) -> String {
    match r {
        None => "none".into(),
        Some(r) if r.inherited_from.is_some() => "inherited".into(),
        Some(r) if r.how == "assisted" && r.status == "pending" => "unreviewed".into(),
        Some(r) => r.how.clone(),
    }
}

/// Remove this version's own reading (an inherited one stays with its ancestor).
pub fn clear_reading(conn: &Connection, character_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM reading WHERE character_id = ?1", params![character_id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ───────────────────────── the cast ─────────────────────────

/// Who fills a seat: the engine's (scenes), shared with the cast matrix.
pub use crate::scenes::{MemberKind, MemberRef};

#[derive(Debug, Clone, Serialize)]
pub struct SampleCharacter {
    pub id: String,
    pub name: String,
    pub source: String,
    pub primary: Vec<Weighted>,
    pub shadow: Vec<Weighted>,
}

/// The archetype canonicals, with their sources ("Asclepius; Imhotep; …").
pub fn sample_list() -> Vec<SampleCharacter> {
    #[derive(Deserialize)]
    struct F {
        characters: Vec<C>,
    }
    #[derive(Deserialize)]
    struct C {
        character_id: String,
        #[serde(default)]
        source: String,
    }
    let sources: Vec<C> = serde_json::from_str::<F>(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/archetypes/sample-cast.json")))
        .map(|f| f.characters)
        .unwrap_or_default();
    sample_cast()
        .iter()
        .map(|c| SampleCharacter {
            id: c.id.clone(),
            name: c.name.clone(),
            source: sources.iter().find(|s| s.character_id == c.id).map(|s| s.source.clone()).unwrap_or_default(),
            primary: c.primary.clone(),
            shadow: c.shadow.clone(),
        })
        .collect()
}

/// A reading as the engine scores it. "Holds to" primitives count as
/// primaries (§3.3), alongside the reading's own primaries, once they're read
/// (pending ones too: unreviewed readings are used, §3.5).
fn engine_character(key: String, name: String, primary: &[Weighted], shadow: &[Weighted], holds: &[HoldsTo]) -> EngineCharacter {
    let mut prim = primary.to_vec();
    for h in holds.iter().filter(|h| h.state != "written") {
        // A line often restates a primary ("won't lie" → truth-above-all).
        // Its weight adds to that primary: the same T and C sums, one row.
        for w in &h.primitives {
            match prim.iter_mut().find(|p| p.primitive_id == w.primitive_id) {
                Some(p) => p.weight += w.weight,
                None => prim.push(w.clone()),
            }
        }
    }
    EngineCharacter { id: key, name, primary: prim, shadow: shadow.to_vec() }
}

#[derive(Debug, Clone, Serialize)]
pub struct CastMember {
    pub key: String,
    pub kind: MemberKind,
    pub id: String,
    pub name: String,
    /// sample | authored | assisted | unreviewed | inherited | none
    pub reading: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CastMatrix {
    pub members: Vec<CastMember>,
    /// Keys of members with no reading yet; they're left out of the scores.
    pub unread: Vec<String>,
    /// Pairs in cast order; `a` and `b` are member keys.
    pub pairs: Vec<PairScores>,
    pub aggregates: Option<Aggregates>,
    pub highlights: Option<Highlights>,
    pub catalog_hash: String,
}

fn resolve(conn: &Connection, m: &MemberRef) -> Result<(CastMember, Option<EngineCharacter>), String> {
    let key = m.key();
    match m.kind {
        MemberKind::Sample => {
            let c = sample_cast().iter().find(|c| c.id == m.id).ok_or_else(|| format!("No sample character {}", m.id))?;
            let ec = engine_character(key.clone(), c.name.clone(), &c.primary, &c.shadow, &[]);
            Ok((
                CastMember { key, kind: m.kind, id: m.id.clone(), name: c.name.clone(), reading: "sample".into() },
                Some(ec),
            ))
        }
        MemberKind::Library => {
            let (spec, json): (String, String) = conn
                .query_row("SELECT spec, card_json FROM character WHERE id = ?1", params![m.id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "That character isn't in your library".to_string())?;
            let name = crate::library::view_of(m.id.clone(), spec, &json)?.name;
            let reading = get_reading(conn, &m.id)?;
            let label = reading_label(reading.as_ref());
            let ec = reading.map(|r| engine_character(key.clone(), name.clone(), &r.primary, &r.shadow, &r.holds_to));
            Ok((CastMember { key, kind: m.kind, id: m.id.clone(), name, reading: label }, ec))
        }
    }
}

/// Score a cast of 2–6. Members without a reading are listed, not scored.
pub fn cast_matrix(conn: &Connection, members: &[MemberRef]) -> Result<CastMatrix, String> {
    if members.len() > MAX_CAST {
        return Err(format!("A cast has at most {MAX_CAST} people"));
    }
    let mut out_members = Vec::new();
    let mut chars = Vec::new();
    let mut unread = Vec::new();
    for m in members {
        if out_members.iter().any(|x: &CastMember| x.key == m.key()) {
            continue;
        }
        let (cm, ec) = resolve(conn, m)?;
        match ec {
            Some(c) => chars.push(c),
            None => unread.push(cm.key.clone()),
        }
        out_members.push(cm);
    }
    let matrix = compute_party_matrix(&chars, Scales::default());
    Ok(CastMatrix {
        members: out_members,
        unread,
        pairs: matrix.pairs,
        aggregates: matrix.aggregates,
        highlights: matrix.highlights,
        catalog_hash: pack().catalog_hash.clone(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Want {
    Tension,
    Complement,
    Volatile,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub member: CastMember,
    /// Means against the current cast.
    pub t: f64,
    pub c: f64,
    pub v: f64,
    /// The pair that most drives the pick (by the wanted axis).
    pub strongest_with: String,
}

/// "Add someone": rank everyone with a reading who isn't in the cast by the
/// mean of the wanted axis against the cast (ARCHETYPAL-LENS §2).
pub fn suggest(conn: &Connection, members: &[MemberRef], want: Want, limit: usize) -> Result<Vec<Suggestion>, String> {
    let mut cast = Vec::new();
    for m in members {
        if let (_, Some(c)) = resolve(conn, m)? {
            cast.push(c);
        }
    }
    if cast.is_empty() {
        return Ok(Vec::new());
    }
    let taken: Vec<String> = members.iter().map(MemberRef::key).collect();
    let mut candidates: Vec<MemberRef> = sample_cast()
        .iter()
        .map(|c| MemberRef { kind: MemberKind::Sample, id: c.id.clone() })
        .collect();
    let mut stmt = conn
        .prepare("SELECT id FROM character WHERE status = 'active' ORDER BY name COLLATE NOCASE")
        .map_err(|e| e.to_string())?;
    let ids = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    for id in ids {
        candidates.push(MemberRef { kind: MemberKind::Library, id: id.map_err(|e| e.to_string())? });
    }

    let mut out = Vec::new();
    for cand in candidates.into_iter().filter(|c| !taken.contains(&c.key())) {
        let (member, Some(ec)) = resolve(conn, &cand)? else { continue };
        let scores: Vec<PairScores> = cast.iter().map(|c| compute_pair_scores(&ec, c, Scales::default())).collect();
        let n = scores.len() as f64;
        let axis = |p: &PairScores| match want {
            Want::Tension => p.t,
            Want::Complement => p.c,
            Want::Volatile => p.v,
        };
        let best = scores.iter().fold(&scores[0], |b, p| if axis(p) > axis(b) { p } else { b });
        out.push(Suggestion {
            strongest_with: best.b_name.clone(),
            t: crate::archetypes::round_to(scores.iter().map(|p| p.t).sum::<f64>() / n, 3),
            c: crate::archetypes::round_to(scores.iter().map(|p| p.c).sum::<f64>() / n, 3),
            v: crate::archetypes::round_to(scores.iter().map(|p| p.v).sum::<f64>() / n, 3),
            member,
        });
    }
    let key = |s: &Suggestion| match want {
        Want::Tension => s.t,
        Want::Complement => s.c,
        Want::Volatile => s.v,
    };
    out.sort_by(|a, b| key(b).partial_cmp(&key(a)).unwrap_or(std::cmp::Ordering::Equal).then(a.member.name.cmp(&b.member.name)));
    out.truncate(limit);
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogPrimitive {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub tension_with: Vec<String>,
    pub complementary_with: Vec<String>,
    /// card | scoring-only
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Catalog {
    pub catalog_hash: String,
    pub primitives: Vec<CatalogPrimitive>,
}

pub fn catalog() -> Catalog {
    let p = pack();
    Catalog {
        catalog_hash: p.catalog_hash.clone(),
        primitives: p
            .primitives
            .iter()
            .map(|x| CatalogPrimitive {
                id: x.id.clone(),
                name: x.name.clone(),
                category: x.category.clone(),
                description: x.description.clone(),
                tension_with: x.tension_with.clone(),
                complementary_with: x.complementary_with.clone(),
                body: x.body.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn add_character(conn: &Connection, id: &str, name: &str, parent: Option<&str>) {
        let json = format!(r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}"}}}}"#);
        conn.execute(
            "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, parent_id, created_at)
             VALUES (?1, ?2, 'chara_card_v2', ?3, 'json', 'x.json', x'', '', ?4, '2026-10-14')",
            params![id, name, json, parent],
        )
        .unwrap();
        conn.execute("INSERT INTO character_library (character_id) VALUES (?1)", params![id]).unwrap();
    }

    fn w(id: &str, weight: f64) -> Weighted {
        Weighted { primitive_id: id.into(), weight }
    }

    #[test]
    fn validate_normalizes_and_rejects_unknowns() {
        let (p, s) = validate(&[w("justice-seeking", 3.0), w("truth-above-all", 1.0)], &[w("wrath", 0.2)]).unwrap();
        assert_eq!(p[0].weight, 0.75);
        assert_eq!(p[1].weight, 0.25);
        assert_eq!(s[0].weight, 0.2);
        assert!(validate(&[w("honesty", 1.0)], &[]).unwrap_err().contains("isn't in the primitive catalog"));
        assert!(validate(&[], &[]).is_err());
        assert!(validate(&[w("wrath", 1.0)], &[w("wrath", 0.3)]).unwrap_err().contains("twice"));
        assert!(validate(&[w("pride", 1.0)], &[w("wrath", 1.5)]).is_err());
    }

    #[test]
    fn readings_save_and_inherit_down_versions() {
        let conn = db();
        add_character(&conn, "v1", "Maud", None);
        add_character(&conn, "v2", "Maud", Some("v1"));
        assert!(get_reading(&conn, "v2").unwrap().is_none());
        save_reviewed(&conn, "v1", &[w("truth-above-all", 0.6), w("nurturing", 0.4)], &[], None).unwrap();
        let r = get_reading(&conn, "v2").unwrap().unwrap();
        assert_eq!(r.inherited_from.as_deref(), Some("v1"));
        assert_eq!(r.primary.len(), 2);
        save_reviewed(&conn, "v2", &[w("risk-taking", 1.0)], &[], None).unwrap();
        assert!(get_reading(&conn, "v2").unwrap().unwrap().inherited_from.is_none());
        clear_reading(&conn, "v2").unwrap();
        assert_eq!(get_reading(&conn, "v2").unwrap().unwrap().inherited_from.as_deref(), Some("v1"));
        assert!(save_reviewed(&conn, "nobody", &[w("risk-taking", 1.0)], &[], None).is_err());
    }

    fn holds(phrase: &str, prims: &[Weighted], state: &str) -> HoldsTo {
        HoldsTo { phrase: phrase.into(), primitives: prims.to_vec(), toward: serde_json::json!("all"), state: state.into(), why: String::new() }
    }

    #[test]
    fn assisted_readings_are_pending_and_never_overwrite_a_persons() {
        let conn = db();
        add_character(&conn, "a", "Ada", None);
        add_character(&conn, "a2", "Ada", Some("a"));
        let proposal = Assisted {
            primary: vec![w("truth-above-all", 0.4), w("nurturing", 0.2)],
            shadow: vec![w("wrath", 0.15)],
            holds_to: vec![holds("lie to a passenger", &[w("truth-above-all", 0.6), w("nurturing", 0.4)], "pending"), holds("  ", &[], "written")],
            notes: serde_json::json!({"nurturing": {"manifestation": "feeds the crew"}}),
            method: serde_json::json!({"lane": "utility", "model": "m", "prompt_version": "kyma-read-1"}),
        };
        assert!(save_assisted(&conn, "a", &proposal, false).unwrap());
        let r = get_reading(&conn, "a").unwrap().unwrap();
        assert_eq!((r.how.as_str(), r.status.as_str()), ("assisted", "pending"));
        assert_eq!(reading_label(Some(&r)), "unreviewed");
        assert_eq!(r.primary[0].weight, 0.6667);
        assert_eq!(r.holds_to.len(), 1, "blank phrases dropped");
        assert_eq!(r.notes["nurturing"]["manifestation"], "feeds the crew");
        // Pending "holds to" primitives count in scoring, folded into the
        // primaries they restate.
        let ec = engine_character("k".into(), "Ada".into(), &r.primary, &r.shadow, &r.holds_to);
        assert_eq!(ec.primary.len(), 2);
        // Perception words each primitive by Kyma's note, else the catalog,
        // and hears "holds to" lines in the author's phrase.
        let m = mind_of(&r);
        let text = |pid: &str| m.primary.iter().find(|c| c.primitive_id == pid).unwrap().text.clone();
        assert_eq!(text("nurturing"), "feeds the crew");
        assert_eq!(text("truth-above-all"), pack().primitive("truth-above-all").unwrap().description);
        assert!(m.primary.iter().any(|c| c.text.starts_with("lie to a passenger")));
        assert_eq!(m.shadow[0].primitive_id, "wrath");
        let lie = crate::archetypes::perception::activation(&m, "Would you lie to a passenger?");
        assert!(lie.score > 0.0);
        assert!((ec.primary[0].weight - (0.6667 + 0.6)).abs() < 1e-9);
        // The child version inherits it, so a background read leaves it alone…
        assert!(!save_assisted(&conn, "a2", &proposal, false).unwrap());
        // …and so does a pending one, unless someone asked for a new read.
        assert!(!save_assisted(&conn, "a", &proposal, false).unwrap());
        assert!(save_assisted(&conn, "a", &proposal, true).unwrap());
        // Review accepts it and keeps it assisted; read lines become accepted.
        let r = save_reviewed(&conn, "a", &r.primary, &r.shadow, Some(&r.holds_to)).unwrap();
        assert_eq!((r.how.as_str(), r.status.as_str()), ("assisted", "accepted"));
        assert_eq!(r.holds_to[0].state, "accepted");
        assert_eq!(reading_label(Some(&r)), "assisted");
        // Once a person stands behind it, Kyma never replaces it.
        assert!(!save_assisted(&conn, "a", &proposal, true).unwrap());
        assert!(validate_holds_to(&[holds("x", &[w("honesty", 1.0)], "pending")]).is_err());
    }

    #[test]
    fn cast_mixes_sample_and_library_and_lists_unread() {
        let conn = db();
        add_character(&conn, "m", "Maud", None);
        add_character(&conn, "q", "Quill", None);
        save_reviewed(&conn, "m", &[w("truth-above-all", 0.6), w("nurturing", 0.4)], &[], None).unwrap();
        let cast = [
            MemberRef { kind: MemberKind::Sample, id: "the-thief-canonical".into() },
            MemberRef { kind: MemberKind::Library, id: "m".into() },
            MemberRef { kind: MemberKind::Library, id: "q".into() },
        ];
        let m = cast_matrix(&conn, &cast).unwrap();
        assert_eq!(m.members.len(), 3);
        assert_eq!(m.unread, vec!["library:q".to_string()]);
        assert_eq!(m.pairs.len(), 1);
        assert_eq!(m.pairs[0].a, "sample:the-thief-canonical");
        assert_eq!(m.members[1].reading, "authored");
        // The sample cast scores the same here as in the engine goldens.
        let engine = compute_pair_scores(&sample_cast()[0], &sample_cast()[1], Scales::default());
        let two = [
            MemberRef { kind: MemberKind::Sample, id: sample_cast()[0].id.clone() },
            MemberRef { kind: MemberKind::Sample, id: sample_cast()[1].id.clone() },
        ];
        let m2 = cast_matrix(&conn, &two).unwrap();
        assert_eq!((m2.pairs[0].t, m2.pairs[0].c, m2.pairs[0].v), (engine.t, engine.c, engine.v));
        assert!(cast_matrix(&conn, &vec![cast[0].clone(); 7]).is_err());
    }

    #[test]
    fn suggestions_rank_by_the_wanted_axis() {
        let conn = db();
        let cast = [
            MemberRef { kind: MemberKind::Sample, id: "the-healer-canonical".into() },
            MemberRef { kind: MemberKind::Sample, id: "the-host-canonical".into() },
        ];
        for want in [Want::Tension, Want::Complement, Want::Volatile] {
            let s = suggest(&conn, &cast, want, 3).unwrap();
            assert_eq!(s.len(), 3);
            assert!(s.iter().all(|x| !x.member.key.contains("healer") && !x.member.key.contains("host-canonical")));
            let k = |x: &Suggestion| match want {
                Want::Tension => x.t,
                Want::Complement => x.c,
                Want::Volatile => x.v,
            };
            assert!(k(&s[0]) >= k(&s[1]) && k(&s[1]) >= k(&s[2]));
        }
    }

    #[test]
    fn catalog_lists_all_88() {
        let c = catalog();
        assert_eq!(c.primitives.len(), 88);
        assert_eq!(c.primitives.iter().filter(|p| p.body == "scoring-only").count(), 8);
        assert_eq!(sample_list().len(), 15);
        assert!(sample_list().iter().all(|s| !s.source.is_empty()));
    }
}

