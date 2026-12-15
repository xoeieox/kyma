//! The commit gate and the mod hook (D-175, D-182). Claims come in from a
//! character's reply, the player's line, or the table; each goes to the mod
//! that owns its verb, which judges it against its state. A reply's refusals
//! go back to the model once, together; then what passes is committed.
//!
//! The engine runs this one pipeline; mods bring the rules, never the
//! pipeline. Which mods are loaded is the host's call: it passes the list in
//! (`crate::mods::ALL` for the Kyma app), so the engine never names a mod.

use rusqlite::Connection;

use crate::chat::ChatMessage;
pub use crate::claims::Claim;

/// The player's own character, whatever it is called, as a speaker id.
pub const PLAYER: &str = "pc";

/// The table's own reach, passed where a speaker id goes: claims for any
/// body (the GM's panel, Kyma's asides, the player's dictated prose; NOTE-06a).
/// Authority is this argument, chosen by each caller, so a later control
/// dial can pass something narrower; the hard gates hold under it all.
/// Reach is not table authority: a claim at the table's reach still passes
/// the gate, and only a `Seat` holding authority can `force` one past it.
pub const TABLE: &str = "table";

/// A seat at the table (D-177): who the host says is acting. Table authority
/// (forcing a claim the gate refused) is the host's to grant, to a person's
/// seat, never to a model: no model's turn holds a `Seat`, and the narrator's
/// claims go through the gate like anyone's.
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub id: String,
    pub name: String,
    pub table_authority: bool,
}

/// A forced claim, as the record keeps it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Overridden {
    pub n: i64,
    pub message_id: Option<String>,
    /// The seat that forced it, and its name then.
    pub by: String,
    pub by_name: String,
    /// The mod whose rules were set aside.
    pub mod_id: String,
    pub claim: String,
    /// What the gate had said, when it refused; empty when the claim would have stood.
    pub reason: String,
    pub say: String,
    pub created_at: String,
}

pub const SCHEMA_V32: &str = "
CREATE TABLE IF NOT EXISTS table_override (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    message_id TEXT,
    by_seat TEXT NOT NULL,
    by_name TEXT NOT NULL,
    mod_id TEXT NOT NULL,
    claim TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    say TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS table_override_session ON table_override(session_id, n);
";

/// Why the gate turned a claim down: a reason code, and words the narrator can use.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub reason: String,
    pub say: String,
}

/// What one gate pass did: claims committed, and claims refused.
#[derive(Debug, Clone, Default)]
pub struct Pass {
    pub done: Vec<String>,
    pub refused: Vec<(String, Refusal)>,
    /// Waiting claims this pass made possible, now applied.
    pub landed: Vec<String>,
    /// Claims a mod hands back for the other mods to judge (a power's
    /// effects): `commit` routes them once, after the mod's own claims, and
    /// whatever they refuse is recorded by the mod that refused it.
    pub follow: Vec<Claim>,
}

impl Pass {
    fn join(&mut self, other: Pass) {
        self.done.extend(other.done);
        self.refused.extend(other.refused);
        self.landed.extend(other.landed);
        self.follow.extend(other.follow);
    }
}

/// A Utility-lane reading a mod asks for: the prompt, and whose claims come back.
pub struct Reader {
    pub system: &'static str,
    pub prompt: String,
    /// The same ask with its standing rules first and the changing data last, so a server that
    /// keeps the front of a prompt (a prefix cache) keeps all of the rules. Same words, same
    /// answer; sent when Speed › lean prompts is on. A mod that has no such layout leaves it out.
    pub lean: Option<String>,
    pub actor: String,
}

impl Reader {
    /// The prompt to send: the lean layout when asked for and the mod made one.
    pub fn prompt_for(&self, lean: bool) -> &str {
        match (&self.lean, lean) {
            (Some(l), true) => l,
            _ => &self.prompt,
        }
    }
}

/// What the model hears of a line a mod wrote to the log.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The mod can't read it as one of its lines.
    Unread,
    /// Not an event (a declaration, a hand-over): it isn't told.
    Untold,
    /// Told to the model in these words.
    Told(String),
}

/// A mod: rules loaded into the engine, behind the gate (D-168). Every hook
/// has a default that does nothing, so a mod writes only what it uses.
pub trait Mod: Sync {
    fn id(&self) -> &'static str;
    /// The mods this one builds on; optional ones it uses only when loaded.
    /// Read by the boundary test; the loader reads it with packs (split r1 S5).
    #[allow(dead_code)]
    fn needs(&self) -> &'static [&'static str] {
        &[]
    }
    /// Is it running in this session (a mod may be switched off per session).
    fn on(&self, _conn: &Connection, _session_id: &str) -> bool {
        true
    }
    /// Its own tables (split S8): the host hands every loaded mod's schema to
    /// `library::migrate` after the engine's.
    fn schema(&self) -> Option<&'static crate::schema::Schema> {
        None
    }
    /// Does it take claims at all, so the readers run for it.
    fn takes_claims(&self) -> bool {
        false
    }
    /// Does this mod judge claims with this verb.
    fn owns(&self, _verb: &str) -> bool {
        false
    }
    /// Before anyone speaks: make its state cover everyone present.
    fn prepare(&self, _conn: &Connection, _session_id: &str) -> Result<(), String> {
        Ok(())
    }
    /// A new line from `source` (the player, "pc"): what the last one left waiting lapses.
    fn new_line(&self, _conn: &Connection, _session_id: &str, _source: &str, _line_id: &str) -> Result<(), String> {
        Ok(())
    }
    /// Its part of the speaker's state lane.
    fn state_block(&self, _conn: &Connection, _session_id: &str, _speaker_id: &str, _speaker_name: &str, _history: &[ChatMessage]) -> String {
        String::new()
    }
    /// Judge a reply's claims without writing: the refusals a repair round should fix.
    /// The mod's state for the table itself (Kyma's asides): its record, and
    /// how to claim for anyone. Empty when the mod has nothing to say.
    fn table_block(&self, _conn: &Connection, _session_id: &str, _history: &[ChatMessage]) -> String {
        String::new()
    }
    fn judge(&self, _conn: &Connection, _session_id: &str, _speaker_id: &str, _claims: &[Claim]) -> Result<Vec<(String, Refusal)>, String> {
        Ok(Vec::new())
    }
    /// What the model is told about its refused claims in the repair round.
    fn repair_note(&self, _refused: &[(String, Refusal)]) -> String {
        String::new()
    }
    /// Run claims through its rules and write what passes; `waiting` keeps a refusal for the table.
    #[allow(clippy::too_many_arguments)]
    fn commit(&self, _conn: &Connection, _session_id: &str, _source: &str, _message_id: Option<&str>, _speaker_id: Option<&str>, _claims: &[Claim], _waiting: bool) -> Result<Pass, String> {
        Ok(Pass::default())
    }
    /// Keep a refusal from a first try that the repair round replaced.
    fn keep_refusal(&self, _conn: &Connection, _session_id: &str, _message_id: &str, _speaker_id: &str, _claim: &str, _r: &Refusal) -> Result<(), String> {
        Ok(())
    }
    /// The reading of the player's deeds (`done`) into its claims.
    fn line_reader(&self, _conn: &Connection, _session_id: &str, _done: &str, _last_reply: Option<&str>) -> Result<Option<Reader>, String> {
        Ok(None)
    }
    /// As `line_reader`, sharing one call with the turn reading (`reading` is its prompt).
    fn joint_reader(&self, _conn: &Connection, _session_id: &str, _reading: &str, _last_reply: Option<&str>) -> Result<Option<Reader>, String> {
        Ok(None)
    }
    /// The reading of a reply that came without claims, for its speaker.
    fn reply_reader(&self, _conn: &Connection, _session_id: &str, _speaker_id: &str, _speaker_name: &str, _reply: &str) -> Result<Option<Reader>, String> {
        Ok(None)
    }
    /// Apply a claim whatever its rules say, for a seat holding table
    /// authority (`gate::force` checked that). Returns what the rules had
    /// refused, if anything; an error when even authority can't (a hard gate).
    fn force(&self, _conn: &Connection, _session_id: &str, _message_id: Option<&str>, _claim: &Claim) -> Result<Option<Refusal>, String> {
        Err(format!("The {} mod's claims can't be forced.", self.id()))
    }
    /// The session is gone: drop its rows.
    fn delete_session(&self, _conn: &Connection, _session_id: &str) -> Result<(), String> {
        Ok(())
    }
    /// A branch was made (`branch::branch_session`): copy the rows true at
    /// its line into the new session, each line's rows through `b.ids`.
    fn branch_session(&self, _conn: &Connection, _b: &crate::branch::BranchMap) -> Result<(), String> {
        Ok(())
    }
    /// Its events in a session's digest (R2.1): one JSON object each, in
    /// order, with `line` naming the log line it belongs to when it has one,
    /// so a witnessed digest can keep only what its character perceived.
    fn digest_events(&self, _conn: &Connection, _session_id: &str) -> Result<Vec<serde_json::Value>, String> {
        Ok(Vec::new())
    }
    /// The kind of log line it writes (`ChatMessage::kind`), if it writes any.
    fn log_kind(&self) -> Option<&'static str> {
        None
    }
    /// What the model hears of one of its log lines.
    fn heard(&self, _m: &ChatMessage) -> Heard {
        Heard::Unread
    }
    /// Words added to the end of the history the speaker reads (a fight's
    /// "what comes next has not happened yet").
    fn turn_note(&self, _history: &[ChatMessage]) -> Option<String> {
        None
    }
    /// It runs the turns now (a fight): the engine's free rolls are off (D-151).
    fn holds_turns(&self, _history: &[ChatMessage]) -> bool {
        false
    }
    /// Its slot on a monster kind (`kinds`, r3 §1), if it reads one.
    fn facet(&self) -> Option<crate::kinds::Facet> {
        None
    }
    /// One section of its slot as written (by hand, by Kyma or by a pack),
    /// checked and tidied; a variant's section may hold only the fields it changes.
    fn check_facet(&self, _section: &str, v: &serde_json::Value) -> Result<serde_json::Value, String> {
        Ok(v.clone())
    }
    /// Speaker weights (split S7): how much a line stirs each of `cast`, for
    /// the responder rule. None when it has nothing to weigh with.
    fn speaker_weights(&self, _conn: &Connection, _session_id: &str, _cast: &[crate::library::CardView], _history: &[ChatMessage]) -> Option<Box<dyn crate::chat::Weigher>> {
        None
    }
    /// The catalog scenes are written against (situations, wants, the sample cast).
    fn scene_catalog(&self) -> Option<&'static dyn crate::scenes::Catalog> {
        None
    }
    /// Its own default packs, compiled in with it (D-178).
    fn builtin_packs(&self) -> Vec<crate::packs::Found> {
        Vec::new()
    }
    /// Read the packs that are for it (built-in and found, switched on,
    /// needing nothing missing). Gated packs wait for `gated_on`.
    fn take_packs(&self, _packs: &[&crate::packs::Found], _gated_on: bool) -> crate::packs::Taken {
        crate::packs::Taken::default()
    }
    /// A section read out of a model's reply to the section's `ask`.
    fn read_facet(&self, _section: &str, _reply: &str) -> Option<serde_json::Value> {
        None
    }
}

/// The mods running in a session, in load order.
pub fn running<'a>(mods: &'a [&'a dyn Mod], conn: &Connection, session_id: &str) -> Vec<&'a dyn Mod> {
    mods.iter().copied().filter(|m| m.on(conn, session_id)).collect()
}

/// Is any mod that takes claims running in this session.
pub fn any_on(mods: &[&dyn Mod], conn: &Connection, session_id: &str) -> bool {
    mods.iter().any(|m| m.takes_claims() && m.on(conn, session_id))
}

/// The claims each running mod owns, in their order. A claim goes to the
/// first mod in load order that owns its verb; a claim no mod owns is dropped.
fn routed<'a>(running: &[&'a dyn Mod], claims: &[Claim]) -> Vec<(&'a dyn Mod, Vec<Claim>)> {
    let owner = |c: &Claim| running.iter().position(|m| m.owns(&c.verb));
    running
        .iter()
        .enumerate()
        .map(|(i, m)| (*m, claims.iter().filter(|c| owner(c) == Some(i)).cloned().collect::<Vec<_>>()))
        .filter(|(_, cs)| !cs.is_empty())
        .collect()
}

pub fn prepare(mods: &[&dyn Mod], conn: &Connection, session_id: &str) -> Result<(), String> {
    running(mods, conn, session_id).iter().try_for_each(|m| m.prepare(conn, session_id))
}

pub fn new_line(mods: &[&dyn Mod], conn: &Connection, session_id: &str, source: &str, line_id: &str) -> Result<(), String> {
    running(mods, conn, session_id).iter().try_for_each(|m| m.new_line(conn, session_id, source, line_id))
}

pub fn state_blocks(mods: &[&dyn Mod], conn: &Connection, session_id: &str, speaker_id: &str, speaker_name: &str, history: &[ChatMessage]) -> String {
    running(mods, conn, session_id).iter().map(|m| m.state_block(conn, session_id, speaker_id, speaker_name, history)).collect()
}

pub fn table_blocks(mods: &[&dyn Mod], conn: &Connection, session_id: &str, history: &[ChatMessage]) -> String {
    running(mods, conn, session_id).iter().map(|m| m.table_block(conn, session_id, history)).collect()
}

/// A reply's refusals, by the mod that refused them.
pub type Refused = Vec<(&'static str, String, Refusal)>;

pub fn judge(mods: &[&dyn Mod], conn: &Connection, session_id: &str, speaker_id: &str, claims: &[Claim]) -> Result<Refused, String> {
    let mut out = Vec::new();
    for (m, cs) in routed(&running(mods, conn, session_id), claims) {
        out.extend(m.judge(conn, session_id, speaker_id, &cs)?.into_iter().map(|(c, r)| (m.id(), c, r)));
    }
    Ok(out)
}

/// The one repair note for a reply: each mod speaks for its own refusals.
pub fn repair_note(mods: &[&dyn Mod], refused: &Refused) -> String {
    mods.iter()
        .filter_map(|m| {
            let mine: Vec<(String, Refusal)> = refused.iter().filter(|(id, _, _)| *id == m.id()).map(|(_, c, r)| (c.clone(), r.clone())).collect();
            (!mine.is_empty()).then(|| m.repair_note(&mine))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Keep a first try's refusals once the repair round replaced it.
pub fn keep_refusals(mods: &[&dyn Mod], conn: &Connection, session_id: &str, message_id: &str, speaker_id: &str, refused: &Refused) -> Result<(), String> {
    for (id, c, r) in refused {
        if let Some(m) = mods.iter().find(|m| m.id() == *id) {
            m.keep_refusal(conn, session_id, message_id, speaker_id, c, r)?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn commit(mods: &[&dyn Mod], conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker_id: Option<&str>, claims: &[Claim], waiting: bool) -> Result<Pass, String> {
    let mut pass = Pass::default();
    for (m, cs) in routed(&running(mods, conn, session_id), claims) {
        pass.join(m.commit(conn, session_id, source, message_id, speaker_id, &cs, waiting)?);
    }
    // What a mod handed back goes through the gate like anyone's claim, up to
    // three hops (an effect that has an effect), never in a loop.
    for _ in 0..3 {
        let next = std::mem::take(&mut pass.follow);
        if next.is_empty() {
            break;
        }
        for (m, cs) in routed(&running(mods, conn, session_id), &next) {
            pass.join(m.commit(conn, session_id, source, message_id, speaker_id, &cs, waiting)?);
        }
    }
    pass.follow.clear();
    Ok(pass)
}

/// The first running mod that wants to read the player's deeds.
pub fn line_reader(mods: &[&dyn Mod], conn: &Connection, session_id: &str, done: &str, last_reply: Option<&str>) -> Result<Option<Reader>, String> {
    for m in running(mods, conn, session_id) {
        if let Some(r) = m.line_reader(conn, session_id, done, last_reply)? {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// The first running mod that reads the player's line in the turn reading's call.
pub fn joint_reader(mods: &[&dyn Mod], conn: &Connection, session_id: &str, reading: &str, last_reply: Option<&str>) -> Result<Option<Reader>, String> {
    for m in running(mods, conn, session_id) {
        if let Some(r) = m.joint_reader(conn, session_id, reading, last_reply)? {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// Every running mod's reading of a reply that came without claims.
pub fn reply_readers(mods: &[&dyn Mod], conn: &Connection, session_id: &str, speaker_id: &str, speaker_name: &str, reply: &str) -> Result<Vec<Reader>, String> {
    let mut out = Vec::new();
    for m in running(mods, conn, session_id) {
        out.extend(m.reply_reader(conn, session_id, speaker_id, speaker_name, reply)?);
    }
    Ok(out)
}

/// Does a loaded mod write log lines of this kind.
pub fn writes(mods: &[&dyn Mod], kind: &str) -> bool {
    mods.iter().any(|m| m.log_kind() == Some(kind))
}

/// What the model hears of a mod's log line; `Unread` when no loaded mod writes its kind.
pub fn heard(mods: &[&dyn Mod], m: &ChatMessage) -> Heard {
    mods.iter().find(|x| x.log_kind() == Some(m.kind.as_str())).map_or(Heard::Unread, |x| x.heard(m))
}

/// Each mod's note for the end of the history, in load order.
pub fn turn_notes(mods: &[&dyn Mod], history: &[ChatMessage]) -> Vec<String> {
    mods.iter().filter_map(|m| m.turn_note(history)).collect()
}

/// The first running mod's speaker weights for this cast, if any mod has them.
pub fn speaker_weights(mods: &[&dyn Mod], conn: &Connection, session_id: &str, cast: &[crate::library::CardView], history: &[ChatMessage]) -> Option<Box<dyn crate::chat::Weigher>> {
    running(mods, conn, session_id).into_iter().find_map(|m| m.speaker_weights(conn, session_id, cast, history))
}

/// The scene catalog a loaded mod gives, if any.
pub fn scene_catalog(mods: &[&dyn Mod]) -> Option<&'static dyn crate::scenes::Catalog> {
    mods.iter().find_map(|m| m.scene_catalog())
}

/// Is a mod running the turns (so the engine's free rolls are off).
pub fn turns_held(mods: &[&dyn Mod], history: &[ChatMessage]) -> bool {
    mods.iter().any(|m| m.holds_turns(history))
}

pub fn branch_session(mods: &[&dyn Mod], conn: &Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
    mods.iter().try_for_each(|m| m.branch_session(conn, b))
}

pub fn delete_session(mods: &[&dyn Mod], conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM table_override WHERE session_id = ?1", rusqlite::params![session_id]).map_err(|e| e.to_string())?;
    mods.iter().try_for_each(|m| m.delete_session(conn, session_id))
}

/// Table authority (D-177): `seat` forces `claim` past the gate. Only a seat
/// the host granted authority may; the owning mod applies it, and the
/// override is recorded with who made it and what the gate had said.
pub fn force(mods: &[&dyn Mod], conn: &Connection, session_id: &str, message_id: Option<&str>, seat: &Seat, claim: &Claim) -> Result<Option<Refusal>, String> {
    if !seat.table_authority {
        return Err(format!("{} doesn't hold table authority, so the gate's word stands.", seat.name));
    }
    let m = running(mods, conn, session_id).into_iter().find(|m| m.owns(&claim.verb)).ok_or_else(|| format!("No mod running here takes {}.", claim.verb))?;
    let was = m.force(conn, session_id, message_id, claim)?;
    let (reason, say) = was.as_ref().map(|r| (r.reason.as_str(), r.say.as_str())).unwrap_or(("", ""));
    conn.execute(
        "INSERT INTO table_override (session_id, message_id, by_seat, by_name, mod_id, claim, reason, say, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![session_id, message_id, seat.id, seat.name, m.id(), claim.raw, reason, say, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|e| e.to_string())?;
    log::info!("[gate] {session_id}: {} forced {:?}{}", seat.name, claim.raw, if reason.is_empty() { String::new() } else { format!(" (was refused: {reason})") });
    Ok(was)
}

/// Every claim forced in a session, newest first.
pub fn overrides(conn: &Connection, session_id: &str) -> Result<Vec<Overridden>, String> {
    let mut stmt = conn
        .prepare("SELECT n, message_id, by_seat, by_name, mod_id, claim, reason, say, created_at FROM table_override WHERE session_id = ?1 ORDER BY n DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![session_id], |r| {
            Ok(Overridden { n: r.get(0)?, message_id: r.get(1)?, by: r.get(2)?, by_name: r.get(3)?, mod_id: r.get(4)?, claim: r.get(5)?, reason: r.get(6)?, say: r.get(7)?, created_at: r.get(8)? })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice;
    impl Mod for Dice {
        fn id(&self) -> &'static str {
            "dice"
        }
        fn owns(&self, verb: &str) -> bool {
            verb == "roll"
        }
        fn judge(&self, _: &Connection, _: &str, _: &str, claims: &[Claim]) -> Result<Vec<(String, Refusal)>, String> {
            Ok(claims.iter().map(|c| (c.raw.clone(), Refusal { reason: "no-dice".into(), say: "no dice here".into() })).collect())
        }
        fn repair_note(&self, refused: &[(String, Refusal)]) -> String {
            format!("dice: {}", refused.len())
        }
    }

    #[test]
    fn claims_go_to_the_mod_that_owns_their_verb() {
        let conn = Connection::open_in_memory().unwrap();
        let (_, claims) = crate::claims::take("x\n<ACTIONS>\nMara: roll(d20)\nMara: step(toward=Bram)\n</ACTIONS>");
        let mods: [&dyn Mod; 1] = [&Dice];
        let refused = judge(&mods, &conn, "s", "mara", &claims).unwrap();
        assert_eq!(refused.len(), 1, "step belongs to no loaded mod, so only the roll is judged");
        assert_eq!(refused[0].0, "dice");
        assert_eq!(repair_note(&mods, &refused), "dice: 1");
    }
}
