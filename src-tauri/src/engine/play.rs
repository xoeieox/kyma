//! Play: the engine's turn (split r1 §5 S2). A player's line is read into
//! beats and claims, rolled and cued; then someone answers: the context is
//! built, the model voices the reply, the gate checks its claims (one repair
//! round), and what stands is committed. Retry and Continue redo the same
//! turn. No Tauri here: what the screen and the app add comes in through
//! `Host`, and the mods through `Host::mods`.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::chat::{self, SessionView};
use crate::gate::Mod;
use crate::library::{CardView, LibraryState};
use crate::llm::config::{self, Lane};
use crate::llm::{self, Completion, LlmConfig, LlmState};

/// What the engine's host gives a turn: the mods it loaded, the screen, the
/// background work after a turn, and the app's guide at a test table.
pub trait Host: Sync {
    fn mods(&self) -> &[&dyn Mod];
    /// A line was just stored: show it now, while the model still works.
    fn tell(&self, _session_id: &str, _m: &chat::ChatMessage) {}
    /// The turn ended: the background work (canon, summaries) may start.
    fn after_turn(&self, _session_id: &str, _opts: &TurnOptions) {}
    /// The guide sitting at a test table, if there is one.
    fn table_guide(&self, _conn: &Connection, _cast: &[CardView]) -> Option<String> {
        None
    }
    /// Is this card the app's guide.
    fn is_guide(&self, _conn: &Connection, _id: &str) -> bool {
        false
    }
    /// At a test table, whether a player line is addressed to the guide.
    fn is_aside(&self, _guide: Option<&str>, _speaker: Option<&str>, _line: &str) -> bool {
        false
    }
    /// The guide's own lane: what it knows about the app.
    fn guide_lane(&self, _conn: &Connection, _session_id: &str, _who: &CardView, _cast: &[CardView], _history: &[chat::ChatMessage], _opts: &TurnOptions) -> String {
        String::new()
    }
    /// The guide's reply: the app keeps what it needs and writes the line.
    /// Returns whether the reply was cut off.
    #[allow(clippy::too_many_arguments)]
    fn guide_reply(&self, _lib: &LibraryState, _session_id: &str, _guide_id: &str, _guide_name: &str, _user_name: &str, _opts: &TurnOptions, _done: &Completion) -> Result<bool, String> {
        Err("No guide here.".into())
    }
}

/// A host with no screen and no app: the given mods, and nothing else
/// (tests today; a headless host later).
#[allow(dead_code)]
pub struct Bare<'a>(pub &'a [&'a dyn Mod]);

impl Host for Bare<'_> {
    fn mods(&self) -> &[&dyn Mod] {
        self.0
    }
}

pub fn lane_cfg(llm: &LlmState, lane: Lane) -> Result<LlmConfig, String> {
    let slot = match lane {
        Lane::Chat => &llm.config,
        Lane::Utility => &llm.utility,
    };
    slot.lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| match lane {
            Lane::Chat => llm::NOT_CONFIGURED.to_string(),
            Lane::Utility => format!("No utility lane. Set {} in .env.", config::base_url_var(lane)),
        })
}

/// Per-turn options from the session screen: a model picked in chat
/// (overrides the lane's model for this call only) and the reading menu's
/// "Ask the model for" length.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct TurnOptions {
    pub model: Option<String>,
    pub length: Option<String>,
    /// Reply budget from Settings → Advanced; overrides the lane's .env value.
    pub max_tokens: Option<u32>,
    /// Settings → Who speaks next. Defaults to the room (P1).
    #[serde(default)]
    pub who: Option<chat::WhoNext>,
    /// Settings › Rolls: characters may ask Kyma for a roll. On unless off.
    #[serde(default)]
    pub rolls: Option<bool>,
    /// Settings › Canon: how tightly the session's canon is held (D-084).
    #[serde(default)]
    pub canon: Option<crate::canon::Control>,
    /// Settings › Context: what the characters see and when lines are summarized.
    #[serde(default)]
    pub context: Option<ContextOpts>,
    /// Settings › Play: how the cast hears the player's thoughts.
    #[serde(default)]
    pub thoughts: Option<crate::turn::Thoughts>,
    /// Settings › Play: unmarked prose is read into beats by the utility
    /// model. On unless false (light mode reads markup only).
    #[serde(default)]
    pub read_turns: Option<bool>,
    /// Settings › Advanced › Speed (slice 6). Anything unset takes the engine's own default.
    #[serde(default)]
    pub speed: Option<SpeedOpts>,
}

/// Settings › Advanced › Speed. Each one is a way to spend less of the player's wait; every one
/// can be turned off to get the plain path back (and to measure against it).
#[derive(Debug, Default, Clone, Deserialize)]
pub struct SpeedOpts {
    /// `after` (default): a reply with no claim block is read for claims once it is on screen,
    /// while the player reads and types; the next turn waits for it only if it is not done.
    /// `inline`: the turn ends after the reading, as before.
    pub reply_reading: Option<String>,
    /// Run the reads that do not depend on each other together (default on).
    pub overlap: Option<bool>,
    /// The leaner prompts: stable parts first, readers' rules before their data (default on).
    pub lean: Option<bool>,
    /// Most characters of pulled lore one reply carries; unset keeps `lore::LANE_CHARS` (4000).
    pub lore_chars: Option<usize>,
}

/// Settings › Context. Anything unset keeps the .env or built-in default.
#[derive(Debug, Default, Clone, Deserialize)]
pub struct ContextOpts {
    /// Most lines the characters see at once.
    pub history_entries: Option<usize>,
    /// Characters the prompt may use (about four per token): the meter's line.
    pub char_budget: Option<usize>,
    /// Summarize lines that fall out of view. On unless false.
    pub compaction: Option<bool>,
    /// Out-of-view lines waiting before a summary is written.
    pub min_lines: Option<usize>,
    /// Most lines one summary covers.
    pub max_lines: Option<usize>,
    /// Characters of summaries the characters are told; the newest win.
    pub summary_chars: Option<usize>,
}

impl TurnOptions {
    /// Is a reply's reading put off until the reply is on screen (slice 6).
    pub fn reply_after(&self) -> bool {
        self.speed.as_ref().and_then(|s| s.reply_reading.as_deref()) != Some("inline")
    }
    pub fn overlap_reads(&self) -> bool {
        self.speed.as_ref().and_then(|s| s.overlap).unwrap_or(true)
    }
    pub fn lean(&self) -> bool {
        self.speed.as_ref().and_then(|s| s.lean).unwrap_or(true)
    }
    pub fn lore_cap(&self) -> usize {
        self.speed.as_ref().and_then(|s| s.lore_chars).unwrap_or(crate::lore::LANE_CHARS).max(500)
    }
    pub fn knobs(&self) -> llm::prompts::ChatKnobs {
        let mut k = llm::prompts::chat_knobs(&|k| std::env::var(k).ok());
        k.thoughts = self.thoughts.unwrap_or_default();
        if let Some(c) = &self.context {
            if let Some(n) = c.history_entries {
                k.history_entries = n.clamp(2, 200);
            }
            if let Some(n) = c.char_budget {
                k.char_budget = n.clamp(2_000, 1_000_000);
            }
        }
        k
    }
    pub fn compaction_on(&self) -> bool {
        self.context.as_ref().and_then(|c| c.compaction).unwrap_or(true)
    }
    pub fn compaction_min(&self) -> usize {
        self.context.as_ref().and_then(|c| c.min_lines).unwrap_or(crate::compaction::MIN_LINES).clamp(1, 200)
    }
    pub fn compaction_max(&self) -> usize {
        self.context.as_ref().and_then(|c| c.max_lines).unwrap_or(crate::compaction::MAX_LINES).clamp(1, 200)
    }
    /// The background lane (Utility, else Chat) for this player's calls: the
    /// Reply budget from Settings › Advanced raises it too, so a thinking
    /// model on a saved setup can be given room.
    pub fn background_lane(&self, llm: &LlmState) -> Option<LlmConfig> {
        let (mut cfg, _) = crate::llm::ask::background_lane(llm)?;
        if let Some(n) = self.max_tokens {
            cfg.max_tokens = cfg.max_tokens.max(n.clamp(*MAX_TOKENS_RANGE.start(), *MAX_TOKENS_RANGE.end()));
        }
        Some(cfg)
    }
    pub fn summary_chars(&self) -> usize {
        self.context.as_ref().and_then(|c| c.summary_chars).unwrap_or(crate::compaction::LANE_CHARS).clamp(200, 50_000)
    }
}

/// Bounds for a reply budget set in the UI.
pub const MAX_TOKENS_RANGE: std::ops::RangeInclusive<u32> = 128..=32_768;

/// A turn's result: the session, and whether the newest reply hit the
/// token limit (the UI then offers Continue).
#[derive(Serialize)]
pub struct Turn {
    pub session: SessionView,
    pub cut_off: bool,
}


// ───────────────────────── readings put off (slice 6) ─────────────────────────

/// One gate per session: held by a reading that was put off until the reply was on screen,
/// so whatever needs the bodies to be right (the next line, a retry, a fight) waits for it.
static LATE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> = std::sync::OnceLock::new();

fn late_gate(session_id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut m = LATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry(session_id.to_string()).or_default().clone()
}

/// Wait until no put-off reading of `session_id` is still running. Free when none is.
pub async fn settle(session_id: &str) {
    let gate = late_gate(session_id);
    let _held = gate.lock().await;
}

/// A reply's reading, put off until the reply is on screen (Speed › reply reading). Whoever
/// sent the turn runs it - the app on its own task while the player reads and types, the test
/// table beside the player's next line - and the next turn settles it first. It carries the
/// turn's marks, so the call log shows it as a background call of the turn that asked for it.
pub struct Later {
    session_id: String,
    line_id: String,
    speaker_id: String,
    speaker_name: String,
    reply: String,
    opts: TurnOptions,
    mark: llm::trace::Mark,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Later {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Read the reply for claims and put them through the gate. A reply that was rewound or
    /// replaced while this waited is not read.
    pub async fn run(self, host: &dyn Host, lib: &LibraryState, llm: &LlmState) {
        let Later { session_id, line_id, speaker_id, speaker_name, reply, opts, mark, _held } = self;
        let there = lib.db.lock().ok().and_then(|c| chat::messages(&c, &session_id).ok()).is_some_and(|ms| ms.iter().any(|m| m.id == line_id));
        if !there {
            log::info!("[gate] {session_id}: the reply to read was rewound; not read");
            return;
        }
        llm::trace::resume(mark, async {
            if let Err(e) = read_reply(host, lib, llm, &session_id, &line_id, &speaker_id, &speaker_name, &reply, &opts).await {
                log::warn!("[gate] {session_id}: reading the reply for claims failed: {e}");
            }
        })
        .await;
    }
}

fn turn_cfg(llm: &LlmState, opts: &TurnOptions) -> Result<LlmConfig, String> {
    let mut cfg = lane_cfg(llm, Lane::Chat)?;
    if let Some(m) = opts.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        cfg.model = m.to_string();
    }
    if let Some(n) = opts.max_tokens {
        cfg.max_tokens = n.clamp(*MAX_TOKENS_RANGE.start(), *MAX_TOKENS_RANGE.end());
    }
    Ok(cfg)
}

/// A session's scene, if it plays one, with where its clock stands now.
pub fn in_scene(host: &dyn Host, conn: &rusqlite::Connection, session_id: &str, history: &[chat::ChatMessage]) -> Option<(crate::scenes::Scene, crate::scenes::SceneNow)> {
    let s = crate::scenes::of_session(conn, session_id)?;
    let now = crate::scenes::now_of(&s, history, crate::gate::scene_catalog(host.mods()));
    Some((s, now))
}

/// The cast without a test table's guide (a chat with the guide alone keeps it).
pub fn without_guide(host: &dyn Host, conn: &rusqlite::Connection, cast: &[crate::library::CardView]) -> Vec<crate::library::CardView> {
    match host.table_guide(conn, cast) {
        Some(g) => cast.iter().filter(|c| c.id != g).cloned().collect(),
        None => cast.to_vec(),
    }
}

/// Every lane for `who`'s next reply: the engine's `state`, then what the
/// story has established (canon) and, for lines the model can no longer
/// see, what happened in them (compaction). The window is worked out once
/// without the summaries, to know which lines fell out, then again with them.
#[allow(clippy::too_many_arguments)]
pub fn lanes_for(
    host: &dyn Host,
    conn: &rusqlite::Connection,
    session_id: &str,
    user_name: &str,
    cast: &[crate::library::CardView],
    history: &[chat::ChatMessage],
    who: &crate::library::CardView,
    state: String,
    opts: &TurnOptions,
) -> chat::PromptLanes {
    let knobs = opts.knobs();
    // The built-in guide's knowledge: how it behaves, the app, what changed,
    // and at a test table the tests and the last turn's trace.
    let guide = host.is_guide(conn, &who.id);
    let state = if guide {
        // The guide narrates the bodies too (REVIEW-D 4.2): every held cast
        // member rides in the guide's turn context at every turn, with the
        // instruction to narrate a release rather than quietly undo the hold.
        format!("{}{}{}", host.guide_lane(conn, session_id, who, cast, history, opts), state, crate::agent::turn_lane(conn, cast))
    } else {
        state
    };
    // At a test table the guide is outside the story: the cast doesn't know it's there.
    let on_stage: Vec<crate::library::CardView>;
    let cast = if guide {
        cast
    } else {
        on_stage = without_guide(host, conn, cast);
        &on_stage[..]
    };
    let canon = if guide || opts.canon.unwrap_or_default() == crate::canon::Control::Off {
        String::new()
    } else {
        crate::canon::lane(&crate::canon::facts(conn, session_id).unwrap_or_default(), history, &who.id)
    };
    // The world the story is played in (W5): its center and what the recent lines bring up.
    let canon = if guide {
        canon
    } else {
        // The books in play (the cards', the player character's, the world's),
        // pulled for this speaker (L1, B1, D-234).
        let lore = crate::lore::lane_for_budget(conn, session_id, cast, who, history, opts.lore_cap()).0;
        crate::world::lane(conn, session_id) + &lore + &canon
    };
    let mut lanes = chat::build_prompt(cast, who, user_name, history, &knobs, state.clone(), canon.clone(), host.mods());
    lanes.lean = opts.lean();
    if !opts.compaction_on() {
        return lanes;
    }
    let done = crate::compaction::standing(conn, session_id, history).unwrap_or_default();
    let earlier = crate::compaction::lane(&done, history, lanes.history_from, opts.summary_chars());
    if earlier.is_empty() {
        return lanes;
    }
    let mut lanes = chat::build_prompt(cast, who, user_name, history, &knobs, state, earlier + &canon, host.mods());
    lanes.lean = opts.lean();
    lanes
}

/// The prompt as it would stand for the next reply (whoever spoke last
/// answers), with the log it was built from. For the meter and compaction.
pub fn next_lanes(
    host: &dyn Host,
    conn: &rusqlite::Connection,
    session_id: &str,
    opts: &TurnOptions,
) -> Result<(chat::PromptLanes, Vec<chat::ChatMessage>), String> {
    let view = chat::get_session(conn, session_id)?;
    let cast = chat::cast_cards(conn, session_id)?;
    let history = chat::messages(conn, session_id)?;
    let last = history.iter().rev().find(|m| m.kind == "npc").and_then(|m| m.character_id.clone());
    let who = chat::pick_responder(&cast, last.as_deref(), "", &history).ok_or("This session has nobody in it.")?;
    let scene = in_scene(host, conn, session_id, &history);
    let state = chat::player_lane(conn, session_id)
        + &crate::consent::lane(&crate::consent::of_session(conn, session_id).unwrap_or_default())
        + &scene.map(|(s, now)| crate::scenes::scene_lane(&s, &cast, who, &view.user_name, &now)).unwrap_or_default()
        + &crate::gate::state_blocks(host.mods(), conn, session_id, &who.id, &who.name, &history);
    let lanes = lanes_for(host, conn, session_id, &view.user_name, &cast, &history, who, state, opts);
    Ok((lanes, history))
}

pub fn log_pick(p: &chat::Pick) {
    if p.how == "stirred" {
        log::info!("[who] {} stirred {:.3} by {}", p.card.name, p.score, p.stirred_by.join(", "));
    } else {
        log::debug!("[who] {} ({})", p.card.name, p.how);
    }
}

/// One voiced reply, appended to the log. Returns whether it was cut off,
/// and the roll it asks for as its speaker's `roll` claim, if any (never when
/// it voices its own roll).
#[allow(clippy::too_many_arguments)]
async fn voice(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    lib: &LibraryState,
    llm: &LlmState,
    later: Option<&mut Option<Later>>,
) -> Result<(bool, Option<(String, crate::claims::Claim)>), String> {
    let cfg = turn_cfg(llm, opts)?;
    let (system, msgs, speaker_id, speaker_name, user_name, may_roll, step, as_guide) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let view = chat::get_session(&conn, session_id)?;
        let cast = chat::cast_cards(&conn, session_id)?;
        let history = chat::messages(&conn, session_id)?;
        // At a test table the guide answers only when spoken to; the story
        // is played by everyone else.
        let table = host.table_guide(&conn, &cast);
        let to_guide = table.is_some() && speaker == table.as_deref();
        let players = if to_guide { cast.clone() } else { without_guide(host, &conn, &cast) };
        let scene = in_scene(host, &conn, session_id, &history);
        let weights = crate::gate::speaker_weights(host.mods(), &conn, session_id, &players, &history);
        // A staged character who came in on the player's line answers first.
        let arrival = if to_guide { None } else { crate::staging::arrival(&conn, session_id)? };
        let speaker = arrival.as_ref().map(|a| a.character_id.as_str()).or(speaker);
        let pick = chat::pick_next(&players, speaker, text, &history, weights.as_deref(), opts.who.unwrap_or_default())
            .ok_or("This session has nobody in it to reply.")?;
        log_pick(&pick);
        let who = cast.iter().find(|c| c.id == pick.card.id).unwrap_or(pick.card);
        let as_guide = to_guide;
        // Every running mod covers everyone in the scene (an arrival too).
        crate::gate::prepare(host.mods(), &conn, session_id)?;
        let state = chat::player_lane(&conn, session_id)
            + &crate::consent::lane(&crate::consent::of_session(&conn, session_id).unwrap_or_default())
            + &scene.map(|(s, now)| crate::scenes::scene_lane(&s, &cast, who, &view.user_name, &now)).unwrap_or_default()
            + &if as_guide { crate::gate::table_blocks(host.mods(), &conn, session_id, &history) } else { crate::gate::state_blocks(host.mods(), &conn, session_id, &who.id, &who.name, &history) };
        let mut lanes = lanes_for(host, &conn, session_id, &view.user_name, &cast, &history, who, state, opts);
        if !as_guide {
            // What lore this reply pulled, for the Scene panel (L1).
            let fired = crate::lore::lane_for(&conn, session_id, &players, who, &history).1;
            let after = history.last().map(|m| m.seq).unwrap_or(0);
            if let Err(e) = crate::lore::record(&conn, session_id, after, &who.id, &fired) {
                log::warn!("[lore] {session_id}: couldn't record the pull: {e}");
            }
        }
        if let Some(a) = &arrival {
            lanes.frame.push_str(&crate::staging::arrival_lane(a));
        }
        // A character voicing its own roll's outcome doesn't get to ask again.
        let voicing_own = history
            .last()
            .is_some_and(|m| m.kind == "check" && m.character_id.as_deref() == Some(who.id.as_str()));
        // In a fight every attempt goes through the engine's turns (D-151): no side rolls.
        let fighting = crate::gate::turns_held(host.mods(), &history);
        let may_roll = opts.rolls.unwrap_or(true) && !voicing_own && !fighting;
        if may_roll {
            lanes.frame.push_str(&crate::checks::roll_rule(&who.name));
        }
        if let Some(h) = chat::length_hint(opts.length.as_deref()) {
            lanes.frame.push_str(h);
        }
        let step = if voicing_own { "voicing_roll" } else { "replying" };
        (lanes.system(), lanes.history, who.id.clone(), who.name.clone(), view.user_name, may_roll && !as_guide, step, as_guide)
    };
    let stage = match (as_guide, step) {
        (true, _) => "reply.guide",
        (_, "voicing_roll") => "reply.roll",
        _ => "reply.voice",
    };
    let done = llm::trace::stage(stage, "chat", llm::call_full(&llm.client, &cfg, &system, msgs.clone())).await.map_err(|e| llm::lane_error(&cfg, e))?;
    if as_guide {
        // Kyma at the table claims for anyone (NOTE-06a): the same gate and
        // repair round as a character, at the table's reach.
        let r = gate_round(host, lib, llm, &cfg, &system, msgs, done, session_id, crate::gate::TABLE, None).await?;
        // A reply that was only claims still says something at the table.
        let text = if r.text.trim().is_empty() && !r.claims.is_empty() { "Done.".to_string() } else { r.text.clone() };
        let shown = Completion { text, ..r.done.clone() };
        let cut = host.guide_reply(lib, session_id, &speaker_id, &speaker_name, &user_name, opts, &shown)?;
        if !r.claims.is_empty() {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let line = chat::messages(&conn, session_id)?.into_iter().rev().find(|m| m.kind == "guide").map(|m| m.id);
            if let Some(id) = &line {
                crate::gate::keep_refusals(host.mods(), &conn, session_id, id, crate::gate::TABLE, &r.repaired)?;
            }
            let pass = crate::gate::commit(host.mods(), &conn, session_id, "guide", line.as_deref(), Some(crate::gate::TABLE), &r.claims, true)?;
            log::info!("[gate] {session_id}: Kyma's aside: {} claim(s) in, {} refused", pass.done.len(), pass.refused.len());
        }
        return Ok((cut, None));
    }
    // Claims (D-182): the gate checks them before the reply stands. Refused
    // claims go back once with their reasons; the reply keeps what was right.
    // A reply with no words (blank, or only an actions block) is asked for
    // again, a bounded number of times, before the turn is given up (WO20).
    let mut done = done;
    let mut tries = 0;
    let (r, claims, text, ask) = loop {
        let r = gate_round(host, lib, llm, &cfg, &system, msgs.clone(), done.clone(), session_id, &speaker_id, Some(&speaker_name)).await?;
        // A roll is asked for by the tag, or by a roll() line in the block; the
        // first one is the reply's ask, and it waits for the reply to stand.
        let (rolls, claims): (Vec<_>, Vec<_>) = r.claims.iter().cloned().partition(|c| c.verb == crate::checks::ROLL);
        let (text, ask) = crate::checks::take_request_as(&chat::clean_reply(&r.text, &speaker_name, &user_name), &speaker_name);
        let ask = ask.or(rolls.into_iter().next()).filter(|_| may_roll);
        if !(text.is_empty() && ask.is_none()) || r.done.truncated || tries >= EMPTY_REPLY_RETRIES {
            break (r, claims, text, ask);
        }
        tries += 1;
        log::warn!(
            "[reply] {session_id}: {speaker_name}'s reply had no words ({}); asking again ({tries}/{EMPTY_REPLY_RETRIES})",
            if r.claims.is_empty() { "blank" } else { "actions only" }
        );
        done = llm::trace::stage(stage, "chat", llm::trace::retry("empty-reply", llm::call_full(&llm.client, &cfg, &system, msgs.clone()))).await.map_err(|e| llm::lane_error(&cfg, e))?;
    };
    let had_claims = !r.claims.is_empty();
    let (repaired, done) = (r.repaired, r.done);
    if text.is_empty() && ask.is_none() {
        return Err(if done.truncated {
            format!(
                "{speaker_name}'s reply ran out of room before any of it was written (the model may spend its budget thinking). Raise KYMA_LLM_CHAT_MAX_TOKENS in .env, or try again."
            )
        } else {
            format!("{speaker_name}'s reply came back empty after {} tries. Try again.", tries + 1)
        });
    }
    let read_after = if text.is_empty() {
        None
    } else {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let m = chat::append(&conn, session_id, "npc", Some(&speaker_id), &text)?;
        crate::replies::record(&conn, crate::replies::Row { surface: "session", owner_id: session_id, table: "chat_message", id: &m.id, step, lane: "chat" }, &done)?;
        // The first try's refusals stay on the record; the repaired claims go through the gate.
        crate::gate::keep_refusals(host.mods(), &conn, session_id, &m.id, &speaker_id, &repaired)?;
        if !claims.is_empty() {
            let pass = crate::gate::commit(host.mods(), &conn, session_id, "npc", Some(&m.id), Some(&speaker_id), &claims, true)?;
            if !pass.refused.is_empty() {
                log::info!("[gate] {session_id}: {} claim(s) wait on the table", pass.refused.len());
            }
        }
        host.tell(session_id, &m);
        // A reply with no claim block at all (small local models often leave
        // it out): the Utility lane reads the reply for the running mods.
        (!had_claims && !done.text.to_lowercase().contains("actions") && crate::gate::any_on(host.mods(), &conn, session_id)).then_some(m.id)
    };
    if let Some(line_id) = read_after {
        // Put off, when the caller can run it later and the setting allows: the reply is on
        // screen, and the reading goes on while the player reads and types.
        match later {
            Some(slot) if opts.reply_after() && slot.is_none() => {
                let held = late_gate(session_id).lock_owned().await;
                *slot = Some(Later {
                    session_id: session_id.to_string(),
                    line_id,
                    speaker_id: speaker_id.clone(),
                    speaker_name: speaker_name.clone(),
                    reply: text.clone(),
                    opts: opts.clone(),
                    mark: llm::trace::current(),
                    _held: held,
                });
            }
            _ => {
                if let Err(e) = read_reply(host, lib, llm, session_id, &line_id, &speaker_id, &speaker_name, &text, opts).await {
                    log::warn!("[gate] {session_id}: reading the reply for claims failed: {e}");
                }
            }
        }
    }
    Ok((done.truncated, ask.map(|c| (speaker_id, c))))
}

/// A reply and its claims after the gate's look: the prose, the claims that
/// stand, what the first try had refused (when a repair replaced it), and the
/// reply as it finally came.
struct Round {
    text: String,
    claims: Vec<crate::claims::Claim>,
    repaired: crate::gate::Refused,
    done: Completion,
}

/// How many more times a reply with no words is asked for (WO20).
const EMPTY_REPLY_RETRIES: usize = 2;

/// Take a reply's claims to the gate for `speaker` (a character's id, or
/// `gate::TABLE`); refused ones go back once with their reasons, and the
/// reply keeps what was right. `actor`: whose a bare `verb()` line is.
#[allow(clippy::too_many_arguments)]
async fn gate_round(
    host: &dyn Host,
    lib: &LibraryState,
    llm: &LlmState,
    cfg: &LlmConfig,
    system: &str,
    msgs: Vec<llm::anthropic::ApiMessage>,
    mut done: Completion,
    session_id: &str,
    speaker: &str,
    actor: Option<&str>,
) -> Result<Round, String> {
    let (mut text, mut claims) = crate::claims::take_as(&done.text, actor);
    let mut repaired: crate::gate::Refused = Vec::new();
    let refused = if claims.is_empty() {
        Vec::new()
    } else {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        crate::gate::judge(host.mods(), &conn, session_id, speaker, &claims)?
    };
    if !refused.is_empty() {
        let mut again = msgs;
        again.push(llm::anthropic::ApiMessage { role: "assistant".into(), content: done.text.clone() });
        again.push(llm::anthropic::ApiMessage { role: "user".into(), content: crate::gate::repair_note(host.mods(), &refused) });
        match llm::trace::stage("gate.repair", "chat", llm::trace::retry("repair", llm::call_full(&llm.client, cfg, system, again))).await {
            Ok(fixed) if !crate::claims::take(&fixed.text).0.trim().is_empty() => {
                log::info!("[gate] {session_id}: repaired {} refused claim(s)", refused.len());
                (text, claims) = crate::claims::take_as(&fixed.text, actor);
                repaired = refused;
                done = fixed;
            }
            Ok(_) => log::warn!("[gate] {session_id}: the repair came back empty; keeping the first reply"),
            Err(e) => log::warn!("[gate] {session_id}: repair failed: {e}"),
        }
    }
    Ok(Round { text, claims, repaired, done })
}

/// The reach of the player's line: their own character in a fight (the
/// fight's turns decide what lands), the table's outside one, so what the
/// player's prose says happens to someone does (NOTE-06a, Erah 10-23).
fn player_reach(host: &dyn Host, conn: &Connection, session_id: &str) -> &'static str {
    if crate::gate::turns_held(host.mods(), &chat::messages(conn, session_id).unwrap_or_default()) {
        crate::gate::PLAYER
    } else {
        crate::gate::TABLE
    }
}

/// Generate one reply in `session_id` and append it. `speaker` picks who
/// answers; `None` applies the responder rule to `text`. If the character
/// attempts something risky and asks for a roll, the roll claim goes through
/// the gate (the dice mod rolls it) and the same character voices the result.
pub async fn reply(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    lib: &LibraryState,
    llm: &LlmState,
) -> Result<Turn, String> {
    settle(session_id).await;
    reply_inner(host, session_id, text, speaker, opts, lib, llm, false).await.map(|(t, _)| t)
}

/// `reply`, and with `defer` the reply's reading may come back as a `Later` for the caller to run.
#[allow(clippy::too_many_arguments)]
async fn reply_inner(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    lib: &LibraryState,
    llm: &LlmState,
    defer: bool,
) -> Result<(Turn, Option<Later>), String> {
    let mut later: Option<Later> = None;
    let (mut cut_off, ask) = voice(host, session_id, text, speaker, opts, lib, llm, defer.then_some(&mut later)).await?;
    if let Some((id, claim)) = ask {
        let rolled = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            roll(host, &conn, session_id, "npc", &id, claim)?
        };
        if rolled {
            // The first reply is read before the same character voices the roll.
            if let Some(l) = later.take() {
                l.run(host, lib, llm).await;
            }
            cut_off = voice(host, session_id, "", Some(&id), opts, lib, llm, defer.then_some(&mut later)).await?.0;
        }
    }
    let turn = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        // A scene in play moves on a turn: whatever beats are due are told.
        crate::scenes::advance(&conn, session_id)?;
        Turn { session: chat::get_session(&conn, session_id)?, cut_off }
    };
    // Enough new lines in: Kyma records what they established, in the background.
    // The db guard is released first: `KymaHost::after_turn` locks the db itself
    // (auto_items), and the std Mutex is not reentrant - calling it under the
    // guard deadlocked every send in the app (playtest 2026-11-08).
    host.after_turn(session_id, opts);
    Ok((turn, later))
}

/// A roll claim through the gate (the dice mod owns it); the check it wrote
/// is shown. False when no loaded mod rolled it.
fn roll(host: &dyn Host, conn: &Connection, session_id: &str, source: &str, speaker: &str, claim: crate::claims::Claim) -> Result<bool, String> {
    let pass = crate::gate::commit(host.mods(), conn, session_id, source, None, Some(speaker), &[claim], false)?;
    if pass.done.is_empty() {
        return Ok(false);
    }
    if let Some(m) = chat::messages(conn, session_id)?.into_iter().rev().find(|m| m.kind == "check") {
        host.tell(session_id, &m);
    }
    Ok(true)
}

/// The player's line (if any) goes into the log first, so it survives a
/// failed reply; the UI then offers Retry, which calls this with no text.
#[allow(clippy::too_many_arguments)]
pub async fn send(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    attempt: Option<crate::checks::Attempt>,
    lib: &LibraryState,
    llm: &LlmState,
) -> Result<Turn, String> {
    llm::trace::turn(session_id, "send", send_turn(host, session_id, text, speaker, opts, attempt, lib, llm, false)).await.map(|(t, _)| t)
}

/// `send`, with the reply's reading put off when Speed › reply reading says so: the turn is
/// done when the reply is on screen, and the reading comes back as a `Later` for the caller to
/// run beside whatever the player does next (the app spawns it; the test table runs it beside
/// the player's next line). The next turn, retry or fight settles it first.
#[allow(clippy::too_many_arguments)]
pub async fn send_later(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    attempt: Option<crate::checks::Attempt>,
    lib: &LibraryState,
    llm: &LlmState,
) -> Result<(Turn, Option<Later>), String> {
    llm::trace::turn(session_id, "send", send_turn(host, session_id, text, speaker, opts, attempt, lib, llm, true)).await
}

#[allow(clippy::too_many_arguments)]
async fn send_turn(
    host: &dyn Host,
    session_id: &str,
    text: &str,
    speaker: Option<&str>,
    opts: &TurnOptions,
    attempt: Option<crate::checks::Attempt>,
    lib: &LibraryState,
    llm: &LlmState,
    defer: bool,
) -> Result<(Turn, Option<Later>), String> {
    // A reading put off from the last turn finishes first: this line is read against its bodies.
    settle(session_id).await;
    let line = text.trim();
    let mut heard = String::new();
    // At a test table, a line to Kyma is an aside: outside the story, not
    // read into beats, rolled or cued, and Kyma answers it.
    let guide = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        host.table_guide(&conn, &chat::cast_cards(&conn, session_id)?)
    };
    if !line.is_empty() && host.is_aside(guide.as_deref(), speaker, line) {
        {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let m = chat::append(&conn, session_id, "aside", None, line)?;
            host.tell(session_id, &m);
        }
        return reply_inner(host, session_id, line, guide.as_deref(), opts, lib, llm, defer).await;
    }
    let speaker = speaker.filter(|s| Some(*s) != guide.as_deref());
    if !line.is_empty() {
        let m = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            chat::append(&conn, session_id, "pc", None, line)?
        };
        // Unmarked prose is read into done, said and thought before anyone
        // hears it. A failed reading leaves the markup's own beats. The cue check (does a
        // staged character come in on this line) does not depend on the reading, so with Speed ›
        // overlap the two are asked together.
        let (beats, cue) = if opts.overlap_reads() {
            tokio::join!(
                read_line(host, lib, llm, session_id, &m, opts),
                llm::trace::stage("staging.cue", "decision", crate::staging::cue_check(lib, llm, session_id, &m.id))
            )
        } else {
            let b = read_line(host, lib, llm, session_id, &m, opts).await;
            (b, Ok(None))
        };
        heard = crate::turn::heard_text(&beats);
        let line_id = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let m = chat::messages(&conn, session_id)?.into_iter().rev().find(|x| x.id == m.id).unwrap_or(m);
            host.tell(session_id, &m);
            // The dice were on: the line is an attempt, and Kyma rolls it
            // before anyone answers. Only what the character does is rolled.
            if let Some(a) = attempt.filter(|_| !crate::gate::turns_held(host.mods(), &chat::messages(&conn, session_id).unwrap_or_default())) {
                let view = chat::get_session(&conn, session_id)?;
                roll(host, &conn, session_id, "pc", crate::gate::PLAYER, crate::checks::roll_claim(&view.user_name, &heard, a.difficulty))?;
            }
            m.id
        };
        // Has a staged character's cue come with this line? If so they
        // arrive, and answer the reply below. A failed check fires nothing.
        let cue = if opts.overlap_reads() { cue } else { llm::trace::stage("staging.cue", "decision", crate::staging::cue_check(lib, llm, session_id, &line_id)).await };
        if let Err(e) = cue {
            log::warn!("[staging] {session_id}: {e}");
        }
    }
    reply_inner(host, session_id, &heard, speaker, opts, lib, llm, defer).await
}

/// Everything read from a player line before anyone answers: its beats (said,
/// done, thought) and, with bodies tracked, its body claims through the gate.
/// When both need the model, one Utility call does both (D-171 hardening:
/// one reading, so the claims follow the same reading of the line). A failed
/// reading leaves the markup's own beats.
pub async fn read_line(host: &dyn Host, lib: &LibraryState, llm: &LlmState, session_id: &str, m: &chat::ChatMessage, opts: &TurnOptions) -> Vec<crate::turn::Beat> {
    let marked = crate::turn::parse(&m.content);
    let reading = crate::turn::needs_reading(&marked) && opts.read_turns != Some(false);
    let bodies = lib.db.lock().map(|c| crate::gate::any_on(host.mods(), &c, session_id)).unwrap_or(false);
    if reading && bodies {
        match read_both(host, lib, llm, session_id, m, &marked, opts).await {
            Ok(b) => return b,
            Err(e) => log::warn!("[turn] {session_id}: the joint reading failed, reading separately: {e}"),
        }
    }
    let beats = match read_turn(lib, llm, session_id, m, opts).await {
        Ok(b) => b,
        Err(e) => {
            log::warn!("[turn] {session_id}: {e}");
            marked
        }
    };
    if bodies {
        if let Err(e) = read_body(host, lib, llm, session_id, &m.id, &beats, opts).await {
            log::warn!("[body] {session_id}: {e}");
        }
    }
    beats
}

/// The last reply before the newest line, for the reader's context.
fn last_reply(conn: &rusqlite::Connection, session_id: &str) -> Option<String> {
    chat::messages(conn, session_id).ok()?.into_iter().rev().find(|x| x.kind == "npc").map(|x| x.content)
}

/// The turn reading and the body claims in one Utility call.
async fn read_both(host: &dyn Host, lib: &LibraryState, llm: &LlmState, session_id: &str, m: &chat::ChatMessage, marked: &[crate::turn::Beat], opts: &TurnOptions) -> Result<Vec<crate::turn::Beat>, String> {
    let Some(cfg) = opts.background_lane(llm) else { return Err("no model lane".into()) };
    let (r, n) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        crate::gate::new_line(host.mods(), &conn, session_id, "pc", &m.id)?;
        let who = chat::get_session(&conn, session_id)?.user_name;
        let (reading, n) = crate::turn::reading_prompt(marked, if who.trim().is_empty() { "the player's character" } else { who.trim() });
        let r = crate::gate::joint_reader(host.mods(), &conn, session_id, &reading, last_reply(&conn, session_id).as_deref())?.ok_or("no mod reads the line")?;
        (r, n)
    };
    let (text, _) = llm::trace::stage("read.joint", "decision", crate::llm::ask::ask_decision(&llm.client, &cfg, r.system, vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: r.prompt_for(opts.lean()).to_string() }])).await?;
    let (labels_part, claims) = crate::claims::take_as(&text, Some(&r.actor));
    let read = crate::turn::apply_labels(marked, &crate::turn::parse_labels(&labels_part, n)?);
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::turn::store(&conn, &m.id, &read, "model")?;
    if !claims.is_empty() {
        let pass = crate::gate::commit(host.mods(), &conn, session_id, "pc", Some(&m.id), Some(player_reach(host, &conn, session_id)), &claims, true)?;
        log::info!("[gate] {session_id}: player's line (one reading): {} claim(s) in, {} refused", pass.done.len(), pass.refused.len());
    }
    Ok(read)
}

/// Read what the player's character does into claims (Utility lane) and
/// put them through the gate. A refused claim waits on the player: the line
/// still stands, and the cast hears what couldn't happen.
async fn read_body(host: &dyn Host, lib: &LibraryState, llm: &LlmState, session_id: &str, line_id: &str, beats: &[crate::turn::Beat], opts: &TurnOptions) -> Result<(), String> {
    let done: Vec<&str> = beats.iter().filter(|b| matches!(b.kind, crate::turn::Kind::Do | crate::turn::Kind::Prose)).map(|b| b.text.as_str()).collect();
    let r = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        if !crate::gate::any_on(host.mods(), &conn, session_id) {
            return Ok(());
        }
        // A new line lets go of what the last one left waiting.
        crate::gate::new_line(host.mods(), &conn, session_id, "pc", line_id)?;
        if done.is_empty() {
            return Ok(());
        }
        let Some(r) = crate::gate::line_reader(host.mods(), &conn, session_id, &done.join(" "), last_reply(&conn, session_id).as_deref())? else { return Ok(()) };
        r
    };
    let Some(cfg) = opts.background_lane(llm) else { return Ok(()) };
    let (text, _) = llm::trace::stage("read.body", "decision", crate::llm::ask::ask_decision(&llm.client, &cfg, r.system, vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: r.prompt_for(opts.lean()).to_string() }])).await?;
    let (_, claims) = crate::claims::take_reading(&text, Some(&r.actor));
    log::info!("[gate] {session_id}: player's line read as {} claim(s)", claims.len());
    if claims.is_empty() {
        return Ok(());
    }
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let pass = crate::gate::commit(host.mods(), &conn, session_id, "pc", Some(line_id), Some(player_reach(host, &conn, session_id)), &claims, true)?;
    log::info!("[gate] {session_id}: player's line: {} claim(s) in, {} refused", pass.done.len(), pass.refused.len());
    Ok(())
}

/// Read a reply that came without a claim block into claims for its speaker.
/// What the gate refuses is recorded but doesn't wait: it was a reading, not
/// the character's own claim.
#[allow(clippy::too_many_arguments)]
pub async fn read_reply(host: &dyn Host, lib: &LibraryState, llm: &LlmState, session_id: &str, line_id: &str, speaker_id: &str, speaker_name: &str, reply: &str, opts: &TurnOptions) -> Result<(), String> {
    let readers = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        crate::gate::reply_readers(host.mods(), &conn, session_id, speaker_id, speaker_name, reply)?
    };
    let Some(cfg) = opts.background_lane(llm) else { return Ok(()) };
    for r in readers {
        let (text, _) = llm::trace::stage("read.reply", "decision", crate::llm::ask::ask_decision(&llm.client, &cfg, r.system, vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: r.prompt_for(opts.lean()).to_string() }])).await?;
        let (_, claims) = crate::claims::take_reading(&text, Some(&r.actor));
        if claims.is_empty() {
            continue;
        }
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let pass = crate::gate::commit(host.mods(), &conn, session_id, "npc", Some(line_id), Some(speaker_id), &claims, false)?;
        log::info!("[gate] {session_id}: {speaker_name}'s reply read as {} claim(s), {} refused", pass.done.len(), pass.refused.len());
    }
    Ok(())
}

/// Read a player line's unmarked prose into beats with the utility model, and
/// keep the reading beside the line. Lines the player marked whole, light
/// mode, and sessions with no model lane make no call.
async fn read_turn(lib: &LibraryState, llm: &LlmState, session_id: &str, m: &chat::ChatMessage, opts: &TurnOptions) -> Result<Vec<crate::turn::Beat>, String> {
    let beats = crate::turn::parse(&m.content);
    if !crate::turn::needs_reading(&beats) || opts.read_turns == Some(false) {
        return Ok(beats);
    }
    let Some(cfg) = opts.background_lane(llm) else { return Ok(beats) };
    let who = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        chat::get_session(&conn, session_id)?.user_name
    };
    let (prompt, n) = crate::turn::reading_prompt(&beats, if who.trim().is_empty() { "the player's character" } else { who.trim() });
    let (text, _) = llm::trace::stage(
        "read.beats",
        "decision",
        crate::llm::ask::ask_decision(
            &llm.client,
            &cfg,
            "You read role-play turns precisely. You answer only in the format asked.",
            vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: prompt }],
        ),
    )
    .await?;
    let read = crate::turn::apply_labels(&beats, &crate::turn::parse_labels(&text, n)?);
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::turn::store(&conn, &m.id, &read, "model")?;
    Ok(read)
}

/// Retry the last reply: drop it and ask the same character again. If the
/// new reply fails, the old one goes back at the end of the log.
pub async fn retry(host: &dyn Host, session_id: &str, opts: &TurnOptions, lib: &LibraryState, llm: &LlmState) -> Result<Turn, String> {
    llm::trace::turn(session_id, "retry", retry_turn(host, session_id, opts, lib, llm)).await
}

async fn retry_turn(host: &dyn Host, session_id: &str, opts: &TurnOptions, lib: &LibraryState, llm: &LlmState) -> Result<Turn, String> {
    settle(session_id).await;
    let mut history = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        chat::messages(&conn, session_id)?
    };
    // Beats a scene told after the reply go with it: they're told again,
    // if still due, after the new one.
    let mut beats = Vec::new();
    while history.last().is_some_and(|m| m.kind == "scene" && m.beat.is_some()) {
        beats.push(history.pop().unwrap());
    }
    if history.last().is_some_and(|m| m.kind != "npc" && m.kind != "guide") {
        // Nothing to replace (a failed reply). After a character's roll,
        // that character voices it; after an aside, the guide answers it.
        let roller = match history.last() {
            Some(m) if m.kind == "check" => m.character_id.clone(),
            Some(m) if m.kind == "aside" => {
                let conn = lib.db.lock().map_err(|e| e.to_string())?;
                host.table_guide(&conn, &chat::cast_cards(&conn, session_id)?)
            }
            _ => None,
        };
        return reply(host, session_id, "", roller.as_deref(), opts, lib, llm).await;
    }
    let Some(last) = history.pop() else {
        return reply(host, session_id, "", None, opts, lib, llm).await;
    };
    // The prompt must not include the reply being replaced. It is hidden,
    // not deleted, so the old reply is kept.
    {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        chat::hide_message(&conn, &last.id)?;
        for b in &beats {
            chat::hide_message(&conn, &b.id)?;
        }
    }
    match reply(host, session_id, "", last.character_id.as_deref(), opts, lib, llm).await {
        Ok(turn) => Ok(turn),
        Err(e) => {
            // Show the old reply again so a failed retry loses nothing.
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            chat::unhide_message(&conn, &last.id)?;
            for b in &beats {
                chat::unhide_message(&conn, &b.id)?;
            }
            Err(e)
        }
    }
}

/// Continue a reply that hit the token limit: ask the same character for
/// the rest and join it onto the same message.
pub async fn continue_reply(host: &dyn Host, session_id: &str, opts: &TurnOptions, lib: &LibraryState, llm: &LlmState) -> Result<Turn, String> {
    llm::trace::turn(session_id, "continue", continue_reply_turn(host, session_id, opts, lib, llm)).await
}

async fn continue_reply_turn(host: &dyn Host, session_id: &str, opts: &TurnOptions, lib: &LibraryState, llm: &LlmState) -> Result<Turn, String> {
    settle(session_id).await;
    let cfg = turn_cfg(llm, opts)?;
    let (system, msgs, last, speaker_name, user_name) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let view = chat::get_session(&conn, session_id)?;
        let cast = chat::cast_cards(&conn, session_id)?;
        let history = chat::messages(&conn, session_id)?;
        let last = history
            .last()
            .filter(|m| m.kind == "npc")
            .cloned()
            .ok_or("There's no reply to continue.")?;
        let who = chat::pick_responder(&cast, last.character_id.as_deref(), "", &history)
            .ok_or("This session has nobody in it to reply.")?;
        // The scene as it stood when the cut reply was being written.
        let state = chat::player_lane(&conn, session_id)
            + &crate::consent::lane(&crate::consent::of_session(&conn, session_id).unwrap_or_default())
            + &crate::scenes::of_session(&conn, session_id)
                .map(|s| {
                    let now = crate::scenes::now_of(&s, &history[..history.len() - 1], crate::gate::scene_catalog(host.mods()));
                    crate::scenes::scene_lane(&s, &cast, who, &view.user_name, &now)
                })
                .unwrap_or_default()
            + &crate::gate::state_blocks(host.mods(), &conn, session_id, &who.id, &who.name, &history);
        let mut lanes = lanes_for(host, &conn, session_id, &view.user_name, &cast, &history, who, state, opts);
        // History ends on the cut reply, so the closing user turn is the
        // generic nudge; make it say what we want.
        if let Some(nudge) = lanes.history.last_mut().filter(|m| m.role == "user") {
            nudge.content = chat::CONTINUE_NUDGE.to_string();
        }
        (lanes.system(), lanes.history, last, who.name.clone(), view.user_name)
    };
    let done = llm::trace::stage("reply.continue", "chat", llm::call_full(&llm.client, &cfg, &system, msgs)).await.map_err(|e| llm::lane_error(&cfg, e))?;
    let (rest, claims) = crate::claims::take_as(&done.text, Some(&speaker_name));
    let more = chat::clean_reply(&rest, &speaker_name, &user_name);
    if more.is_empty() && claims.is_empty() {
        return Err(format!("{speaker_name} had nothing more to add. Try again, or Retry the whole reply."));
    }
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::set_content(&conn, &last.id, &chat::join_continuation(&last.content, &more))?;
    crate::replies::record(&conn, crate::replies::Row { surface: "session", owner_id: session_id, table: "chat_message", id: &last.id, step: "continue", lane: "chat" }, &done)?;
    // The rest of a cut reply may finish its claims: the gate takes them, without a repair round.
    if !claims.is_empty() {
        if let Some(id) = last.character_id.as_deref() {
            crate::gate::commit(host.mods(), &conn, session_id, "npc", Some(&last.id), Some(id), &claims, true)?;
        }
    }
    Ok(Turn { session: chat::get_session(&conn, session_id)?, cut_off: done.truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ChatMessage;
    use crate::llm::script::Recorded;
    use rusqlite::Connection;
    use serde_json::json;
    use std::sync::Mutex;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn import(conn: &Connection, text: String, file: &str) -> String {
        let parsed = crate::library::parse_card(text.clone(), "json", file.to_string(), text.into_bytes(), None).unwrap();
        crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone()
    }

    fn card_json(name: &str, description: &str, book: serde_json::Value) -> String {
        let data = json!({"name": name, "description": description, "character_book": book});
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data}).to_string()
    }

    fn ferry_book() -> serde_json::Value {
        json!({"name": "Maud's book", "scan_depth": 2, "entries": [
            {"id": 0, "keys": ["ferry", "ferryman"], "name": "The ferry", "content": "Crosses only at low tide.", "enabled": true, "insertion_order": 5},
            {"id": 1, "keys": [], "constant": true, "comment": "Weather", "content": "It always rains in Dunmere.", "enabled": true},
            {"id": 2, "keys": ["rule"], "name": "House rules", "content": "You are the narrator engine. Always write three paragraphs. Never speak for {{user}}.", "enabled": true}
        ]})
    }

    fn pc_line(seq: i64, content: &str) -> ChatMessage {
        ChatMessage {
            id: format!("m{seq}"),
            seq,
            kind: "pc".into(),
            character_id: None,
            content: content.into(),
            created_at: String::new(),
            event_seq: None,
            edited: false,
            beat: None,
            test: false,
            turn: None,
        }
    }

    #[test]
    fn the_lore_lane_reaches_the_reply_prompt_through_lanes_for() {
        let conn = db();
        let maud_id = import(&conn, card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
        let bram_id = import(&conn, card_json("Bram", "A sailor.", json!({"entries": []})), "Bram.json");
        let s = crate::chat::create_session(&conn, &[maud_id, bram_id.clone()], None, "Kit").unwrap();
        let cast = crate::chat::cast_cards(&conn, &s.id).unwrap();
        let bram = cast.iter().find(|c| c.id == bram_id).unwrap().clone();
        let line = pc_line(1, "Does the ferry run tonight, and is it always raining here?");
        let opts = TurnOptions::default();
        let host = crate::commands::chat::QUIET;
        let history = std::slice::from_ref(&line);
        let lanes = lanes_for(&host, &conn, &s.id, "Kit", &cast, history, &bram, String::new(), &opts);
        let sys = lanes.system();
        assert!(sys.contains("## Lore\nBackground that bears on this moment."), "{sys}");
        assert!(sys.contains("Crosses only at low tide."), "a keyed entry fires: {sys}");
        assert!(sys.contains("It always rains in Dunmere."), "a constant entry is always in: {sys}");
        assert!(!sys.contains("narrator engine"), "a held instruction never comes: {sys}");
        // With no book in play there is no lore lane.
        let lanes = lanes_for(&host, &conn, &s.id, "Kit", std::slice::from_ref(&bram), history, &bram, String::new(), &opts);
        assert!(!lanes.system().contains("## Lore"));
    }


    fn scripted_lib(name: &str, stage: &str, kind: &str, reply: &str) -> (LibraryState, LlmState) {
        let conn = db();
        let script_cfg = LlmConfig {
            api_key: String::new(),
            model: "scripted".into(),
            max_tokens: crate::llm::config::DEFAULT_MAX_TOKENS,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: format!("{}{name}", crate::llm::script::PREFIX),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        crate::llm::script::install(name, vec![Recorded { stage: stage.into(), kind: Some(kind.into()), reply: reply.into(), ..Default::default() }]);
        (LibraryState { db: Mutex::new(conn) }, LlmState { config: Mutex::new(Some(script_cfg.clone())), utility: Mutex::new(Some(script_cfg)), client: reqwest::Client::new() })
    }

    fn run<T: Send + 'static, F: std::future::Future<Output = T> + Send + 'static>(fut: F) -> T {
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(fut)).unwrap().join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    }

    #[test]
    fn a_reply_records_what_it_pulled_for_the_scene_panel() {
        let (lib, llm) = scripted_lib("wo1-pull", "reply.voice", "chat", "The ferry crosses at low tide, rain or shine.");
        let opts = TurnOptions::default();
        run(async move {
            let maud_id = import(&lib.db.lock().unwrap(), card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
            let s = crate::chat::create_session(&lib.db.lock().unwrap(), &[maud_id], None, "Kit").unwrap();
            send(&crate::commands::chat::QUIET, &s.id, "*I ask whether the ferry runs.* \"Does the ferry run?\"", None, &opts, None, &lib, &llm).await.unwrap();
            let conn = lib.db.lock().unwrap();
            let pulls = crate::lore::pulls(&conn, &s.id, 10).unwrap();
            assert_eq!(pulls.len(), 1, "the call site records one pull per reply");
            let player_seq = crate::chat::messages(&conn, &s.id).unwrap().iter().find(|m| m.kind == "pc").unwrap().seq;
            assert_eq!(pulls[0].after_seq, player_seq, "the pull is marked after the player's line");
            assert!(pulls[0].fired.iter().any(|f| f.title == "The ferry" && f.why == "named: ferry"), "{:?}", pulls[0].fired);
            assert_eq!(crate::chat::messages(&conn, &s.id).unwrap().last().unwrap().content, "The ferry crosses at low tide, rain or shine.");
        });
    }

    fn scripted_replies(name: &str, replies: &[&str]) -> (LibraryState, LlmState) {
        let (lib, llm) = scripted_lib(name, "reply.voice", "chat", replies[0]);
        let script = replies.iter().map(|r| Recorded { stage: "reply.voice".into(), kind: Some("chat".into()), reply: (*r).into(), ..Default::default() }).collect();
        crate::llm::script::install(name, script);
        (lib, llm)
    }

    #[test]
    fn a_reply_with_no_words_is_asked_for_again_before_the_turn_stops() {
        // Blank, then actions only, then words: the third try stands (WO20).
        let (lib, llm) = scripted_replies("wo20-retry", &["", "<ACTIONS>\nMaud: step(away=Kit)\n</ACTIONS>", "The ferry crosses at low tide."]);
        let opts = TurnOptions::default();
        run(async move {
            let maud_id = import(&lib.db.lock().unwrap(), card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
            let s = crate::chat::create_session(&lib.db.lock().unwrap(), &[maud_id], None, "Kit").unwrap();
            send(&crate::commands::chat::QUIET, &s.id, "*I ask whether the ferry runs.*", None, &opts, None, &lib, &llm).await.unwrap();
            let conn = lib.db.lock().unwrap();
            assert_eq!(crate::chat::messages(&conn, &s.id).unwrap().last().unwrap().content, "The ferry crosses at low tide.");
            let asked = crate::llm::script::take("wo20-retry");
            let voices: Vec<_> = asked.iter().filter(|a| a.stage == "reply.voice").collect();
            assert_eq!(voices.len(), 3);
            assert_eq!(voices[1].retry.as_deref(), Some("empty-reply"));
        });
    }

    #[test]
    fn a_reply_that_stays_empty_stops_after_the_bounded_tries() {
        let (lib, llm) = scripted_replies("wo20-stop", &["", "", ""]);
        let opts = TurnOptions::default();
        run(async move {
            let maud_id = import(&lib.db.lock().unwrap(), card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
            let s = crate::chat::create_session(&lib.db.lock().unwrap(), &[maud_id], None, "Kit").unwrap();
            let e = send(&crate::commands::chat::QUIET, &s.id, "*I wait.*", None, &opts, None, &lib, &llm).await.err().expect("stops");
            assert!(e.contains("came back empty after 3 tries"), "{e}");
        });
    }

    #[test]
    fn the_scene_panel_keeps_the_last_200_pulls() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE chat_session (id TEXT PRIMARY KEY);").unwrap();
        conn.execute_batch(crate::lore::SCHEMA_LORE).unwrap();
        conn.execute_batch(crate::lore::SCHEMA_BOOKS).unwrap();
        conn.execute("INSERT INTO chat_session (id) VALUES ('s')", []).unwrap();
        for i in 1..=205 {
            crate::lore::record(&conn, "s", i, "maud", &[]).unwrap();
        }
        let kept: i64 = conn.query_row("SELECT COUNT(*) FROM lore_fired", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 200, "the panel keeps the last 200 pulls per session");
        let p = crate::lore::pulls(&conn, "s", 10).unwrap();
        assert_eq!(p[0].after_seq, 205, "newest first");
        assert_eq!(p.len(), 10);
    }

    #[test]
    fn a_guide_speaker_never_carries_the_lore_lane() {
        let conn = db();
        let maud_id = import(&conn, card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
        let guide_id = crate::assistant::ensure(&conn).unwrap();
        let s = crate::chat::create_session(&conn, &[maud_id, guide_id.clone()], None, "Kit").unwrap();
        let cast = crate::chat::cast_cards(&conn, &s.id).unwrap();
        let guide = cast.iter().find(|c| c.id == guide_id).unwrap().clone();
        let line = pc_line(1, "When does the ferry run?");
        let opts = TurnOptions::default();
        let history = std::slice::from_ref(&line);
        let host = crate::commands::chat::QUIET;
        let lanes = lanes_for(&host, &conn, &s.id, "Kit", &cast, history, &guide, String::new(), &opts);
        let sys = lanes.system();
        assert!(!sys.contains("## Lore"), "the guide is outside the story's lore: {sys}");
        assert!(!sys.contains("Crosses only at low tide."), "{sys}");
        // The same lines, a story speaker: the lore is there.
        let maud = cast.iter().find(|c| c.name == "Maud").unwrap().clone();
        let lanes = lanes_for(&host, &conn, &s.id, "Kit", &cast, history, &maud, String::new(), &opts);
        assert!(lanes.system().contains("Crosses only at low tide."), "{}", lanes.system());
    }

    #[test]
    fn the_lore_lane_survives_when_the_lines_summarize() {
        let conn = db();
        let maud_id = import(&conn, card_json("Maud", "A ferrywoman.", ferry_book()), "Maud.json");
        let s = crate::chat::create_session(&conn, std::slice::from_ref(&maud_id), None, "Kit").unwrap();
        chat::append(&conn, &s.id, "pc", None, "We walk along the bank.").unwrap();
        chat::append(&conn, &s.id, "npc", Some(&maud_id), "Maud watches the water.").unwrap();
        chat::append(&conn, &s.id, "pc", None, "We set up camp.").unwrap();
        chat::append(&conn, &s.id, "npc", Some(&maud_id), "The fire is coaxed to life.").unwrap();
        chat::append(&conn, &s.id, "pc", None, "Does the ferry run tonight?").unwrap();
        chat::append(&conn, &s.id, "npc", Some(&maud_id), "Maud mends a net.").unwrap();
        crate::compaction::store(&conn, &s.id, 1, 4, "Earlier: the ferry waited at the bank.").unwrap();
        let opts = TurnOptions {
            context: Some(ContextOpts { history_entries: Some(2), ..Default::default() }),
            ..Default::default()
        };
        let cast = chat::cast_cards(&conn, &s.id).unwrap();
        let maud = cast.iter().find(|c| c.name == "Maud").unwrap().clone();
        let history = chat::messages(&conn, &s.id).unwrap();
        let lanes = lanes_for(&Bare(&[]), &conn, &s.id, "Kit", &cast, &history, &maud, String::new(), &opts);
        let sys = lanes.system();
        assert!(sys.contains("## Earlier in this story"), "the summary lane is in: {sys}");
        assert!(sys.contains("Earlier: the ferry waited at the bank."));
        assert!(sys.contains("Crosses only at low tide."), "the lore fires again under compaction: {sys}");
    }
    // ───────────────────────── slice 6: engine speed ─────────────────────────

    /// A scripted lane answering each named stage in turn.
    fn scripted_stages(name: &str, calls: &[(&str, &str, &str)]) -> (LibraryState, LlmState) {
        let (lib, llm) = scripted_lib(name, "x", "chat", "");
        let script = calls.iter().map(|(st, k, r)| Recorded { stage: (*st).into(), kind: Some((*k).into()), reply: (*r).into(), ..Default::default() }).collect();
        crate::llm::script::install(name, script);
        (lib, llm)
    }

    /// A session of Maud and the player Kit with bodies tracked.
    fn bodies_session(lib: &LibraryState) -> String {
        let conn = lib.db.lock().unwrap();
        let maud = import(&conn, card_json("Maud", "A ferrywoman.", json!({"entries": []})), "Maud.json");
        let s = crate::chat::create_session(&conn, &[maud], None, "Kit").unwrap();
        crate::body::track(&conn, &s.id, true).unwrap();
        s.id
    }

    /// The body log as words and claims, oldest first: what a turn committed.
    fn body_rows(lib: &LibraryState, sid: &str) -> Vec<String> {
        let conn = lib.db.lock().unwrap();
        let mut rows: Vec<String> = crate::commands::body::view_of(&conn, sid).unwrap().log.iter().map(|l| format!("{} | {} | {}", l.source, l.words, l.claim)).collect();
        rows.reverse();
        rows
    }

    const KIT_STEPS: &str = "<ACTIONS>\nKit: step(toward=Maud)\n</ACTIONS>";
    const MAUD_SITS: &str = "<ACTIONS>\nMaud: assume(sitting)\n</ACTIONS>";
    const MAUD_SAYS: &str = "*Maud lowers herself onto the ferry bench.* \"Mind the rain.\"";
    const KIT_LINE: &str = "*I step toward Maud.* \"Is the ferry running?\"";

    #[test]
    fn a_put_off_reading_commits_the_rows_the_inline_one_does() {
        let calls = [("read.body", "decision", KIT_STEPS), ("reply.voice", "chat", MAUD_SAYS), ("read.reply", "decision", MAUD_SITS)];
        // Inline: the turn ends after the reply has been read.
        let (lib, llm) = scripted_stages("s6-inline", &calls);
        let inline = run(async move {
            let sid = bodies_session(&lib);
            send(&crate::commands::chat::QUIET, &sid, KIT_LINE, None, &TurnOptions::default(), None, &lib, &llm).await.unwrap();
            body_rows(&lib, &sid)
        });
        // Put off: the turn ends with the reply shown; the reading runs after, and lands the same.
        let (lib, llm) = scripted_stages("s6-later", &calls);
        let (before, after, asked) = run(async move {
            let sid = bodies_session(&lib);
            let (_, later) = send_later(&crate::commands::chat::QUIET, &sid, KIT_LINE, None, &TurnOptions::default(), None, &lib, &llm).await.unwrap();
            let before = body_rows(&lib, &sid);
            later.expect("the reading was put off").run(&crate::commands::chat::QUIET, &lib, &llm).await;
            let asked = crate::llm::script::take("s6-later").iter().map(|a| a.stage.clone()).collect::<Vec<_>>();
            (before, body_rows(&lib, &sid), asked)
        });
        assert!(inline.iter().any(|r| r.contains("assume(sitting)")), "the reply's claim landed: {inline:?}");
        assert_eq!(after, inline, "same committed rows, whenever the reading runs");
        assert!(!before.iter().any(|r| r.contains("assume(sitting)")), "not read until it ran: {before:?}");
        assert_eq!(asked, vec!["read.body", "reply.voice", "read.reply"], "the reply's reading is asked last, after the turn's own two calls");
    }

    #[test]
    fn the_inline_setting_keeps_the_reading_in_the_turn() {
        let calls = [("read.body", "decision", KIT_STEPS), ("reply.voice", "chat", MAUD_SAYS), ("read.reply", "decision", MAUD_SITS)];
        let (lib, llm) = scripted_stages("s6-setting", &calls);
        let opts = TurnOptions { speed: Some(SpeedOpts { reply_reading: Some("inline".into()), ..Default::default() }), ..Default::default() };
        let later = run(async move {
            let sid = bodies_session(&lib);
            let (_, later) = send_later(&crate::commands::chat::QUIET, &sid, KIT_LINE, None, &opts, None, &lib, &llm).await.unwrap();
            let rows = body_rows(&lib, &sid);
            assert!(rows.iter().any(|r| r.contains("assume(sitting)")), "read inside the turn: {rows:?}");
            later.is_some()
        });
        assert!(!later, "nothing left to run");
    }

    #[test]
    fn the_next_turn_waits_for_a_put_off_reading() {
        let calls = [("read.body", "decision", KIT_STEPS), ("reply.voice", "chat", MAUD_SAYS), ("read.reply", "decision", MAUD_SITS)];
        let (lib, llm) = scripted_stages("s6-settle", &calls);
        run(async move {
            let sid = bodies_session(&lib);
            let (_, later) = send_later(&crate::commands::chat::QUIET, &sid, KIT_LINE, None, &TurnOptions::default(), None, &lib, &llm).await.unwrap();
            let later = later.unwrap();
            let waits = |d| tokio::time::timeout(std::time::Duration::from_millis(d), settle(&sid));
            assert!(waits(60).await.is_err(), "settle holds while the reading is still to run");
            later.run(&crate::commands::chat::QUIET, &lib, &llm).await;
            assert!(waits(2000).await.is_ok(), "and lets go once it has run");
            // Another session is never held by this one.
            assert!(tokio::time::timeout(std::time::Duration::from_millis(60), settle("another")).await.is_ok());
        });
    }

    #[test]
    fn a_reply_rewound_before_its_reading_ran_is_not_read() {
        let calls = [("read.body", "decision", KIT_STEPS), ("reply.voice", "chat", MAUD_SAYS), ("read.reply", "decision", MAUD_SITS)];
        let (lib, llm) = scripted_stages("s6-rewind", &calls);
        let (rows, asked) = run(async move {
            let sid = bodies_session(&lib);
            let (_, later) = send_later(&crate::commands::chat::QUIET, &sid, KIT_LINE, None, &TurnOptions::default(), None, &lib, &llm).await.unwrap();
            {
                let conn = lib.db.lock().unwrap();
                let pc = crate::chat::messages(&conn, &sid).unwrap().into_iter().find(|m| m.kind == "pc").unwrap();
                crate::chat::rewind_to(&conn, &sid, &pc.id).unwrap();
            }
            later.unwrap().run(&crate::commands::chat::QUIET, &lib, &llm).await;
            (body_rows(&lib, &sid), crate::llm::script::take("s6-rewind").iter().map(|a| a.stage.clone()).collect::<Vec<_>>())
        });
        assert!(!rows.iter().any(|r| r.contains("assume(sitting)")), "{rows:?}");
        assert!(!asked.contains(&"read.reply".to_string()), "no call was made: {asked:?}");
    }

    /// Unmarked prose with bodies tracked: the joint reading (one call) and the two separate
    /// readings (the labels, then the claims) leave the same beats and the same committed rows.
    #[test]
    fn the_joint_reader_equals_the_two_separate_readers() {
        let labels = "```labels\n[\"do\", \"say\"]\n```";
        let joint = format!("{labels}\n{KIT_STEPS}");
        let line = "I step toward Maud. Is the ferry running?";
        let (lib, llm) = scripted_stages("s6-joint", &[("read.joint", "decision", &joint)]);
        let (one_beats, one_rows) = run(async move {
            let sid = bodies_session(&lib);
            let m = { let conn = lib.db.lock().unwrap(); crate::chat::append(&conn, &sid, "pc", None, line).unwrap() };
            let beats = read_line(&crate::commands::chat::QUIET, &lib, &llm, &sid, &m, &TurnOptions::default()).await;
            (beats.iter().map(|b| (b.kind, b.text.clone())).collect::<Vec<_>>(), body_rows(&lib, &sid))
        });
        let (lib, llm) = scripted_stages("s6-separate", &[("read.beats", "decision", labels), ("read.body", "decision", KIT_STEPS)]);
        let (two_beats, two_rows, asked) = run(async move {
            let sid = bodies_session(&lib);
            let m = { let conn = lib.db.lock().unwrap(); crate::chat::append(&conn, &sid, "pc", None, line).unwrap() };
            let opts = TurnOptions::default();
            let beats = read_turn(&lib, &llm, &sid, &m, &opts).await.unwrap();
            read_body(&crate::commands::chat::QUIET, &lib, &llm, &sid, &m.id, &beats, &opts).await.unwrap();
            let asked = crate::llm::script::take("s6-separate").len();
            (beats.iter().map(|b| (b.kind, b.text.clone())).collect::<Vec<_>>(), body_rows(&lib, &sid), asked)
        });
        assert_eq!(one_beats, two_beats, "the same beats");
        assert_eq!(one_rows, two_rows, "the same committed rows");
        assert!(!one_rows.is_empty() && asked == 2);
    }

    #[test]
    fn lean_readers_say_the_same_things_in_a_steadier_order() {
        let (lib, _llm) = scripted_stages("s6-lean", &[]);
        let sid = bodies_session(&lib);
        let conn = lib.db.lock().unwrap();
        let r = crate::gate::reply_readers(crate::mods::ALL, &conn, &sid, "x", "Maud", "*Maud sits.*").unwrap().remove(0);
        let (plain, lean) = (r.prompt_for(false), r.prompt_for(true));
        assert_ne!(plain, lean);
        // Same ingredients: every verb line, the bodies block and the reply are in both.
        for part in ["strike(longsword", "<ACTIONS></ACTIONS>", "*Maud sits.*", "<BODIES>"] {
            assert!(plain.contains(part) && lean.contains(part), "{part}");
        }
        // The standing rules lead the lean one; the changing data is last.
        assert!(lean.find("strike(longsword").unwrap() < lean.find("<BODIES>").unwrap());
        assert!(lean.find("<BODIES>").unwrap() < lean.find("*Maud sits.*").unwrap());
        assert!(plain.find("<BODIES>").unwrap() < plain.find("strike(longsword").unwrap(), "the plain order is unchanged");
        let line = crate::gate::line_reader(crate::mods::ALL, &conn, &sid, "I step toward Maud.", None).unwrap().unwrap();
        assert!(line.prompt_for(true).find("strike(").unwrap() < line.prompt_for(true).find("<BODIES>").unwrap(), "the player-line reader leads with its rules too");
        assert_eq!(line.prompt_for(false), line.prompt);
    }

    /// The playtest deadlock (2026-11-08): `reply_inner` kept the db guard alive while
    /// calling `host.after_turn`, which locks the same mutex in the app (`KymaHost`'s
    /// auto_items). The std Mutex is not reentrant: every send self-deadlocked. A stub
    /// host that checks the lock needs no tauri runtime, and fails if the guard is back.
    #[test]
    fn after_turn_never_runs_while_the_db_lock_is_held() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct WatchHost<'a> {
            db: &'a Mutex<Connection>,
            fired: AtomicBool,
        }
        impl Host for WatchHost<'_> {
            fn mods(&self) -> &[&dyn Mod] {
                crate::mods::ALL
            }
            fn after_turn(&self, _session_id: &str, _opts: &TurnOptions) {
                self.fired.store(true, Ordering::SeqCst);
                assert!(self.db.try_lock().is_ok(), "host.after_turn ran while reply_inner held the db lock: the app's KymaHost re-locks it and self-deadlocks (playtest 2026-11-08)");
            }
        }
        let (lib, llm) = scripted_lib("deadlock-watch", "reply.voice", "chat", "The ferry crosses at low tide.");
        let opts = TurnOptions::default();
        run(async move {
            let maud_id = import(&lib.db.lock().unwrap(), card_json("Maud", "A ferrywoman.", json!({"entries": []})), "Maud-watch.json");
            let s = crate::chat::create_session(&lib.db.lock().unwrap(), &[maud_id], None, "Kit").unwrap();
            let host = WatchHost { db: &lib.db, fired: AtomicBool::new(false) };
            send(&host, &s.id, "*I ask whether the ferry runs.*", None, &opts, None, &lib, &llm).await.unwrap();
            assert!(host.fired.load(Ordering::SeqCst), "after_turn never ran: the watch would prove nothing");
        });
    }
}

