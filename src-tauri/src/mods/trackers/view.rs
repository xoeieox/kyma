//! What the trackers look like from outside the gate: the block the model
//! reads (values, one-line meanings, the frame lines of thresholds just
//! crossed), and the view the session screen draws (the player's strip, the
//! GM's view of everything, a history per tracker).

use rusqlite::Connection;
use serde::Serialize;

use super::state::{self, Event, Logged, State};
use super::types::{self, Registry, Shape, Shown, TrackerType};
use crate::chat::{self, ChatMessage};

/// How far back a threshold's frame line is still "just happened": the last
/// few lines of the log.
const RECENT: usize = 6;

/// Who is in the story: the cast, the player and the player's character, as slugs. A pack's
/// starting value for two people or a character is only listed when they are all here.
fn participants(conn: &Connection, session_id: &str) -> Vec<String> {
    let Ok(v) = chat::get_session(conn, session_id) else { return Vec::new() };
    let mut names: Vec<String> = v.cast.iter().map(|c| c.name.clone()).collect();
    names.push(v.user_name.clone());
    if let Some(p) = &v.pc {
        names.push(p.name.clone());
    }
    names.iter().map(|n| super::slug(n)).filter(|n| !n.is_empty()).collect()
}

/// Every tracker that exists in a session right now: the single-owner ones in
/// play, every one that was touched, and the owners a pack gives a start (when
/// the people it names are in the story).
fn instances(reg: &Registry, st: &State, used: &[String], here: &[String]) -> Vec<(TrackerType, String, String)> {
    let mut out: Vec<(TrackerType, String, String)> = Vec::new();
    for t in reg.types().into_iter().filter(|t| used.contains(&t.id)) {
        if t.owner.single() {
            out.push((t.clone(), String::new(), String::new()));
            continue;
        }
        for i in st.inst.iter().filter(|i| i.t == t.id) {
            out.push((t.clone(), i.owner.clone(), i.name.clone()));
        }
        for p in &reg.packs {
            for s in p.starts.iter().filter(|s| s.tracker == t.id && !s.owner.is_empty()) {
                let Ok((k, n)) = super::owner_key(t, &s.owner) else { continue };
                let people_here = match t.owner {
                    types::Owner::Pair | types::Owner::Character => k.split('+').all(|p| here.iter().any(|h| h == p)),
                    _ => true,
                };
                if people_here && !out.iter().any(|(x, o, _)| x.id == t.id && *o == k) {
                    out.push((t.clone(), k, n));
                }
            }
        }
    }
    out
}

fn who(t: &TrackerType, name: &str) -> String {
    if name.is_empty() {
        t.label.clone()
    } else {
        format!("{} ({name})", t.label)
    }
}

/// The turn a line belongs to: how many of the player's lines are at or before it.
fn turn_of(msgs: &[ChatMessage], message_id: &Option<String>) -> i64 {
    let Some(id) = message_id else { return 0 };
    let Some(at) = msgs.iter().position(|m| &m.id == id) else { return 0 };
    msgs[..=at].iter().filter(|m| m.kind == "pc").count() as i64
}

/// The block in the model's lane (or Kyma's, at the table).
pub fn block(conn: &Connection, session_id: &str, history: &[ChatMessage], table: bool) -> String {
    let reg = types::loaded();
    let used = super::used_ids(conn, session_id, &reg);
    if used.is_empty() {
        return String::new();
    }
    let Ok(st) = state::state_of(conn, session_id) else { return String::new() };
    let mut lines = Vec::new();
    for (t, owner, name) in instances(&reg, &st, &used, &participants(conn, session_id)) {
        if t.shown == Shown::Hidden {
            continue;
        }
        let v = st.value(&reg, &t, &owner);
        let band = t.band(v).filter(|b| t.shape != Shape::Steps || !t.show(v).eq_ignore_ascii_case(b)).map(|b| format!(", {b}")).unwrap_or_default();
        let moves = if t.may(super::Mover::Model) { "" } else { " [moves by Kyma's rules alone]" };
        lines.push(format!("- {}: {}{band}{moves}. {}", who(&t, &name), t.show(v), t.meaning.trim()));
    }
    // Frame lines: thresholds crossed in the last few lines of the log, hidden trackers' included.
    let recent: Vec<&str> = history.iter().rev().take(RECENT).map(|m| m.id.as_str()).collect();
    let frames: Vec<String> = st
        .log
        .iter()
        .filter_map(|l| match &l.event {
            Event::Cross { t, name, line, .. } if !line.is_empty() && l.message_id.as_deref().is_some_and(|m| recent.contains(&m)) => {
                let ty = reg.get(t);
                // A hidden tracker's line stands alone: its name would give it away.
                if ty.is_some_and(|x| x.shown == Shown::Hidden) {
                    return Some(line.clone());
                }
                let label = ty.map(|x| x.label.clone()).unwrap_or_else(|| t.clone());
                Some(format!("{line} ({})", if name.is_empty() { label } else { format!("{label}, {name}") }))
            }
            _ => None,
        })
        .collect();
    if lines.is_empty() && frames.is_empty() {
        return String::new();
    }
    let head = if table {
        "\n\nTRACKERS: the block below is your record, as Kyma, of the story's running numbers. Kyma may set any of them when the player says so, through the same gate."
    } else {
        "\n\nTRACKERS: the story's running numbers, kept by Kyma. They are true; let them show in what happens and never contradict them."
    };
    let mut out = format!("{head}\n{}", lines.join("\n"));
    if !frames.is_empty() {
        out.push_str(&format!("\nJust happened (work it into the scene, in your own words): {}", frames.join(" ")));
    }
    out.push_str(&format!(
        "\nWhen the story changes one of these, end your reply with an <ACTIONS> block, one claim per line, naming only trackers listed above, like:\n<ACTIONS>\nName: lower({}, 5, why=the levy angers the guilds)\n</ACTIONS>\n{}\nA claim that would break a tracker's limits is turned back once with the reason; a tracker marked as moving by Kyma's rules alone is changed by those rules, so just narrate it. Leave the block out if no number should change.",
        used.first().map(String::as_str).unwrap_or("popularity"),
        super::VERBS
    ));
    out
}

// ------------------------------------------------------------------ the view

#[derive(Debug, Clone, Serialize)]
pub struct HistoryLine {
    pub n: i64,
    pub turn: i64,
    /// move | caused | cross | refused
    pub kind: &'static str,
    pub by: String,
    pub text: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub owner: String,
    pub who: String,
    pub shape: Shape,
    pub value: i64,
    /// The value in words: "35 of 100", "120 loads", "wary".
    pub show: String,
    pub band: Option<String>,
    pub lo: i64,
    pub hi: Option<i64>,
    pub steps: Vec<String>,
    pub unit: String,
    pub shown: Shown,
    pub meaning: String,
    /// The player may move it by a click (the gate still checks).
    pub player_may: bool,
    pub history: Vec<HistoryLine>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TypeInfo {
    pub id: String,
    pub label: String,
    pub shape: Shape,
    pub owner: types::Owner,
    pub shown: Shown,
    pub meaning: String,
    pub in_play: bool,
    pub thresholds: usize,
    pub steps: Vec<String>,
    pub unit: String,
    pub lo: i64,
    pub hi: Option<i64>,
    pub start: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub on: bool,
    /// Every tracker in play, the GM's view. The player's strip is the rows with `shown == player`.
    pub rows: Vec<Row>,
    pub types: Vec<TypeInfo>,
    pub warnings: Vec<String>,
}

fn describe(reg: &Registry, l: &Logged) -> Option<(&'static str, String, String, String)> {
    let label = |t: &str| reg.get(t).cloned();
    match &l.event {
        Event::Move { t, from, to, by, actor, why, link, wanted, forced, .. } => {
            let ty = label(t)?;
            let mut text = format!("{} → {}", ty.show(*from), ty.show(*to));
            if let Some(w) = wanted {
                text.push_str(&format!(" (wanted {}, held at the limit)", ty.show(*w)));
            }
            let by_word = match by.as_str() {
                "link" => format!("caused ({link})"),
                "drift" => "drift".to_string(),
                "model" if !actor.is_empty() => actor.to_string(),
                other => other.to_string(),
            };
            if *forced {
                text.push_str(" — set by table authority");
            }
            let kind = if by == "link" { "caused" } else { "move" };
            Some((kind, by_word, text, why.clone()))
        }
        Event::Cross { value, label: lab, line, t, .. } => {
            let ty = label(t)?;
            Some(("cross", "threshold".into(), format!("crossed {} at {}", if lab.is_empty() { "a threshold".to_string() } else { format!("“{lab}”") }, ty.show(*value)), line.clone()))
        }
        Event::Refused { claim, reason, say, by, .. } => Some(("refused", by.clone(), format!("refused ({reason}): {claim}"), say.clone())),
    }
}

pub fn view_of(conn: &Connection, session_id: &str) -> Result<View, String> {
    let reg = types::loaded();
    let used = super::used_ids(conn, session_id, &reg);
    let st = state::state_of(conn, session_id)?;
    let msgs = chat::messages(conn, session_id).unwrap_or_default();
    let rows = instances(&reg, &st, &used, &participants(conn, session_id))
        .into_iter()
        .map(|(t, owner, name)| {
            let v = st.value(&reg, &t, &owner);
            let history = st
                .history(&t.id, &owner)
                .into_iter()
                .take(20)
                .filter_map(|l| describe(&reg, l).map(|(kind, by, text, why)| HistoryLine { n: l.n, turn: turn_of(&msgs, &l.message_id), kind, by, text, why }))
                .collect();
            Row {
                id: t.id.clone(),
                label: t.label.clone(),
                owner,
                who: name,
                shape: t.shape,
                value: v,
                show: t.show(v),
                band: t.band(v),
                lo: t.lo(),
                hi: t.hi(),
                steps: t.steps.clone(),
                unit: t.unit.clone(),
                shown: t.shown,
                meaning: t.meaning.clone(),
                player_may: t.may(super::Mover::Player),
                history,
            }
        })
        .collect();
    let types = reg
        .types()
        .into_iter()
        .map(|t| TypeInfo {
            id: t.id.clone(),
            label: t.label.clone(),
            shape: t.shape,
            owner: t.owner,
            shown: t.shown,
            meaning: t.meaning.clone(),
            in_play: used.contains(&t.id),
            thresholds: t.thresholds.len(),
            steps: t.steps.clone(),
            unit: t.unit.clone(),
            lo: t.lo(),
            hi: t.hi(),
            start: t.show(t.start_value()),
        })
        .collect();
    Ok(View { on: !used.is_empty(), rows, types, warnings: reg.warnings() })
}

impl View {
    #[cfg_attr(not(test), allow(dead_code))]
    /// What the player sees in the fixed spot: only trackers shown to the player.
    pub fn strip(&self) -> Vec<&Row> {
        self.rows.iter().filter(|r| r.shown == Shown::Player).collect()
    }
}

/// A row in one line, for logs and the strip's plain text.
#[cfg_attr(not(test), allow(dead_code))]
pub fn line(r: &Row) -> String {
    let who = if r.who.is_empty() { r.label.clone() } else { format!("{} ({})", r.label, r.who) };
    format!("{who}: {}{}", r.show, r.band.as_ref().filter(|b| r.shape != Shape::Steps || !r.show.eq_ignore_ascii_case(b)).map(|b| format!(" [{b}]")).unwrap_or_default())
}
