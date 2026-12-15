//! What the powers look like from outside the gate: the block the model reads
//! (what the speaker can do, what it costs, what they have left, what just
//! happened), and the view the screens draw (the sheet, with "grew in this
//! session" marked, and a history).

use rusqlite::Connection;
use serde::Serialize;

use super::state::{self, Event, State};
use super::types::{self, Registry};
use crate::chat::{self, ChatMessage};
use crate::claims::Claim;

const RECENT: usize = 6;

fn kind_label(a: &types::Ability) -> String {
    a.kind.word().to_string()
}

fn rank_text(a: &types::Ability, rank: i64) -> String {
    if !a.rated() {
        return String::new();
    }
    let w = a.rank_word(rank);
    if a.rating.as_ref().is_some_and(|r| r.steps.is_empty()) {
        format!("rank {rank} of {}", a.top())
    } else {
        format!("{w} ({rank} of {})", a.top())
    }
}

fn limit_text(a: &types::Ability) -> String {
    a.limit.as_ref().map(|l| format!("{} per {}", l.uses, l.per.word())).unwrap_or_default()
}

fn costs_text(conn: &Connection, session_id: &str, a: &types::Ability, who: &str) -> Vec<String> {
    a.cost.iter().map(|c| super::cost_words(c, conn, session_id, who)).collect()
}

/// The turn a line belongs to: how many of the player's lines are at or before it.
fn turn_of(msgs: &[ChatMessage], message_id: &Option<String>) -> i64 {
    let Some(id) = message_id else { return 0 };
    let Some(at) = msgs.iter().position(|m| &m.id == id) else { return 0 };
    msgs[..=at].iter().filter(|m| m.kind == "pc").count() as i64
}

fn outcome_words(o: &str) -> &'static str {
    match o {
        "critical" => "and it went better than hoped",
        "success" => "and it worked",
        "cost" => "and it worked, at a cost or with a complication",
        "failure" => "and it failed",
        "fumble" => "and it failed, badly",
        _ => "",
    }
}

fn event_text(reg: &Registry, e: &Event) -> Option<(&'static str, String, String)> {
    let label = |id: &str| reg.get(id).map(|a| a.label.clone()).unwrap_or_else(|| id.to_string());
    Some(match e {
        Event::Use { name, ability, target, outcome, roll, spent, why, .. } => {
            let t = if target.is_empty() { String::new() } else { format!(" on {target}") };
            let r = roll.as_ref().map(|r| format!(" (d20 {} + {} vs {} = {})", r.die, r.modifier, r.dc, r.total)).unwrap_or_default();
            let paid = if spent.is_empty() { String::new() } else { format!(", paid {}", spent.join(" and ")) };
            let ow = outcome_words(outcome);
            ("use", format!("{name} used {}{t}{r}{paid}{}", label(ability), if ow.is_empty() { String::new() } else { format!(" {ow}") }), why.clone())
        }
        Event::Counted { name, ability, source, label: l, why, .. } => ("counted", format!("{name}: {} counts toward {}{}", source, label(ability), if l.is_empty() { String::new() } else { format!(" ({l})") }), why.clone()),
        Event::Grew { name, ability, from, to, source, note, .. } => {
            let ab = reg.get(ability);
            let (f, t) = ab.map(|a| (a.rank_word(*from), a.rank_word(*to))).unwrap_or_default();
            (
                if to > from { "grew" } else { "fell" },
                format!("{name}'s {} {} from {} to {} ({source})", label(ability), if to > from { "rose" } else { "fell" }, if f.is_empty() { from.to_string() } else { f }, if t.is_empty() { to.to_string() } else { t }),
                note.clone(),
            )
        }
        Event::Learned { name, ability, note, .. } => ("learned", format!("{name} learned {}", label(ability)), note.clone()),
        Event::Lost { name, ability, note, .. } => ("lost", format!("{name} lost {}", label(ability)), note.clone()),
        Event::Rested { who, per } => ("rest", if who.is_empty() { format!("a new {per}: everyone's per-{per} uses are back") } else { format!("{who} rested: per-{per} uses are back") }, String::new()),
        Event::Refused { name, ability, say, .. } => ("refused", format!("{name}: {} was turned back. {say}", label(ability)), String::new()),
    })
}

/// One event as a kind and a line (tests and the digest read it).
#[cfg(test)]
pub fn event_pairs(reg: &Registry, e: &Event) -> Option<(&'static str, String)> {
    event_text(reg, e).map(|(k, t, _)| (k, t))
}

/// The block in the model's lane (the speaker's) or Kyma's (everyone's).
pub fn block(conn: &Connection, session_id: &str, history: &[ChatMessage], speaker: Option<&str>) -> String {
    let reg = types::loaded();
    let used = super::used_ids(conn, session_id, &reg);
    if used.is_empty() {
        return String::new();
    }
    let Ok(st) = super::state_of(conn, session_id) else { return String::new() };
    let people: Vec<&state::Person> = match speaker {
        Some(s) => st.find(s).into_iter().collect(),
        None => st.people.iter().collect(),
    };
    let mut lines = Vec::new();
    for p in people {
        let mut mine = Vec::new();
        for h in &p.have {
            let Some(a) = reg.get(&h.id).filter(|a| used.contains(&a.id)) else { continue };
            let needs: Vec<String> = a.needs.iter().map(super::need_words).collect();
            let mut bits = vec![format!("{} ({}{})", a.label, kind_label(a), if a.rated() { format!(", {}", rank_text(a, h.rank)) } else { String::new() })];
            bits.push(a.meaning.trim().to_string());
            if !needs.is_empty() {
                bits.push(format!("Needs {}.", needs.join(", ")));
            }
            let costs = costs_text(conn, session_id, a, &p.name);
            if !costs.is_empty() {
                bits.push(format!("Costs {}.", costs.join(" and ")));
            }
            if let Some(l) = &a.limit {
                let n = match l.per {
                    types::Per::Scene => h.used_scene,
                    types::Per::Rest => h.used_rest,
                };
                bits.push(format!("Limit {} per {}; {} left.", l.uses, l.per.word(), l.uses.saturating_sub(n)));
            }
            mine.push(format!("  - [{}] {}", a.id, bits.join(" ")));
        }
        if mine.is_empty() {
            continue;
        }
        lines.push(format!("- {} can do:\n{}", p.name, mine.join("\n")));
    }
    // What just happened (the last few lines of the log), worked into the scene in the model's words.
    let recent: Vec<&str> = history.iter().rev().take(RECENT).map(|m| m.id.as_str()).collect();
    let happened: Vec<String> = st
        .log
        .iter()
        .filter(|l| l.message_id.as_deref().is_some_and(|m| recent.contains(&m)))
        .filter(|l| matches!(l.event, Event::Use { .. } | Event::Grew { .. } | Event::Learned { .. } | Event::Lost { .. }))
        .filter_map(|l| event_text(&reg, &l.event).map(|(_, t, _)| t))
        .collect();
    if lines.is_empty() && happened.is_empty() {
        return String::new();
    }
    let head = if speaker.is_none() {
        "\n\nPOWERS: the block below is your record, as Kyma, of what each person here can do. Kyma may have anyone use an ability when the player says so, through the same gate."
    } else {
        "\n\nPOWERS: what you can do, kept by Kyma. It is true: you can only do these things, at these costs, and nothing else. Anything you try beyond them simply doesn't work."
    };
    let mut out = format!("{head}\n{}", lines.join("\n"));
    if !happened.is_empty() {
        out.push_str(&format!("\nJust happened (work it into the scene, in your own words, and never contradict it): {}.", happened.join("; ")));
    }
    let first = used.first().map(String::as_str).unwrap_or("swordwork");
    out.push_str(&format!(
        "\nWhen the story has someone use one of these, end your reply with an <ACTIONS> block, one claim per line, naming only abilities listed above, like:\n<ACTIONS>\nName: use({first}, why=the reason)\n</ACTIONS>\n{}\nIf a use can't happen (not enough to pay, a limit, a missing need) it is turned back once with the reason: let the attempt fall short in the story. Leave the block out if nobody used an ability.",
        super::VERBS
    ));
    out
}

// ------------------------------------------------------------------ the view

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub rule: String,
    pub words: String,
    pub have: u32,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct AbilityRow {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub rated: bool,
    pub rank: i64,
    pub top: i64,
    /// "skilled (2 of 4)" or "rank 2 of 5"; empty for an unrated ability.
    pub rank_text: String,
    pub meaning: String,
    pub needs: Vec<String>,
    pub costs: Vec<String>,
    pub limit: String,
    /// Uses left under its limit, if it has one.
    pub left: Option<u32>,
    /// Rank it had on the card, when it was on the card.
    pub card_rank: Option<i64>,
    /// Rose, was learned or fell in this session.
    pub grew: bool,
    pub learned_here: bool,
    pub progress: Vec<Progress>,
    pub usable: bool,
    pub why_not: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PersonRow {
    pub key: String,
    pub name: String,
    pub abilities: Vec<AbilityRow>,
    pub lost: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryLine {
    pub n: i64,
    pub turn: i64,
    pub kind: &'static str,
    pub text: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub on: bool,
    pub people: Vec<PersonRow>,
    pub history: Vec<HistoryLine>,
    pub problems: Vec<String>,
}

fn progress_for(reg: &Registry, st: &State, who: &str, a: &types::Ability) -> Vec<Progress> {
    reg.growth()
        .into_iter()
        .filter(|g| g.ability == a.id && g.step > 0 && g.on != types::Source::Loss)
        .map(|g| {
            let counts = super::counts_for(g.on, g);
            Progress {
                rule: g.id(),
                words: match g.on {
                    types::Source::Use => format!("{} use{}{}", g.count, if g.count == 1 { "" } else { "s" }, if g.when == types::When::Any { String::new() } else { format!(" ({})", g.when.word()) }),
                    other => format!("{} {}{}", g.count, other.word(), if g.label.is_empty() { String::new() } else { format!(": {}", g.label) }),
                },
                have: st.progress(who, &a.id, &g.id(), &counts).min(g.count),
                count: g.count,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn row_of(conn: &Connection, session_id: &str, reg: &Registry, st: &State, used: &[String], p: &state::Person, h: &state::Have, a: &types::Ability) -> AbilityRow {
    let claim = Claim { actor: p.name.clone(), verb: "use".into(), args: vec![a.id.clone()], raw: format!("{}: use({})", p.name, a.id) };
    let why = if used.contains(&a.id) { super::plan_use(conn, session_id, reg, st, used, &claim).err().map(|r| r.say) } else { Some(format!("{} isn't switched on in this story.", a.label)) };
    AbilityRow {
        id: a.id.clone(),
        label: a.label.clone(),
        kind: kind_label(a),
        rated: a.rated(),
        rank: h.rank,
        top: a.top(),
        rank_text: rank_text(a, h.rank),
        meaning: a.meaning.clone(),
        needs: a.needs.iter().map(super::need_words).collect(),
        costs: costs_text(conn, session_id, a, &p.name),
        limit: limit_text(a),
        left: a.limit.as_ref().map(|l| {
            l.uses.saturating_sub(match l.per {
                types::Per::Scene => h.used_scene,
                types::Per::Rest => h.used_rest,
            })
        }),
        card_rank: h.from_card,
        grew: h.changed,
        learned_here: h.from_card.is_none(),
        progress: progress_for(reg, st, &p.key, a),
        usable: why.is_none(),
        why_not: why.unwrap_or_default(),
    }
}

pub fn view_of(conn: &Connection, session_id: &str) -> Result<View, String> {
    let reg = types::loaded();
    let used = super::used_ids(conn, session_id, &reg);
    let st = super::state_of(conn, session_id)?;
    let msgs = chat::messages(conn, session_id).unwrap_or_default();
    let mut people = Vec::new();
    for p in &st.people {
        let mut abilities: Vec<AbilityRow> = p.have.iter().filter_map(|h| reg.get(&h.id).map(|a| row_of(conn, session_id, &reg, &st, &used, p, h, a))).collect();
        abilities.sort_by_key(|r| (reg.get(&r.id).map(|a| super::kind_order(a.kind)).unwrap_or(9), r.label.clone()));
        let lost: Vec<String> = p.lost.iter().map(|i| reg.get(i).map(|a| a.label.clone()).unwrap_or_else(|| i.clone())).collect();
        if abilities.is_empty() && lost.is_empty() {
            continue;
        }
        people.push(PersonRow { key: p.key.clone(), name: p.name.clone(), abilities, lost });
    }
    let history = st
        .log
        .iter()
        .rev()
        .filter_map(|l| event_text(&reg, &l.event).map(|(kind, text, why)| HistoryLine { n: l.n, turn: turn_of(&msgs, &l.message_id), kind, text, why }))
        .collect();
    Ok(View { on: !used.is_empty(), people, history, problems: reg.warnings() })
}

/// One card's abilities for the Reader (no session): what the card carries.
#[derive(Debug, Clone, Serialize)]
pub struct CardAbility {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub rank: i64,
    pub rank_text: String,
    pub meaning: String,
    pub needs: Vec<String>,
    pub costs: Vec<String>,
    pub limit: String,
    /// The pack that holds the ability isn't loaded: the card still carries it.
    pub known: bool,
}

pub fn card_sheet(card_json: &str) -> Vec<CardAbility> {
    let reg = types::loaded();
    state::card_powers(card_json)
        .into_iter()
        .map(|h| match reg.get(&h.id) {
            Some(a) => CardAbility {
                id: a.id.clone(),
                label: a.label.clone(),
                kind: kind_label(a),
                rank: h.rank,
                rank_text: rank_text(a, h.rank),
                meaning: a.meaning.clone(),
                needs: a.needs.iter().map(super::need_words).collect(),
                costs: a.cost.iter().map(|c| format!("{} {}", c.verb().1, c.tracker)).collect(),
                limit: limit_text(a),
                known: true,
            },
            None => CardAbility { id: h.id.clone(), label: h.id.clone(), kind: String::new(), rank: h.rank, rank_text: String::new(), meaning: "Its pack isn't loaded here, so Kyma can't say what it is.".into(), needs: vec![], costs: vec![], limit: String::new(), known: false },
        })
        .collect()
}
