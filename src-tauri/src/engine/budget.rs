//! The budget view (slice 6, scope item 10): what each turn cost the player's wait, read from
//! the model-call log (D-183). Per turn: the calls that were in the wait and the ones that ran
//! after it, the time each took, the characters sent and the reply budget asked. Per stage: the
//! same, with the median call. Pure: it reads the log's text and writes nothing.
//!
//! "In the wait" is a call whose line says `background: false`. A reply's put-off reading
//! (Speed › reply reading) and the canon and summary passes say `true`.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

/// One turn, as the Tester tools list it.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TurnRow {
    pub turn: String,
    pub session: String,
    /// send | retry | continue | fight.say | ...
    pub kind: String,
    pub at: String,
    /// The turn's whole time, from its own line (the player's wait).
    pub wall_ms: u64,
    /// Calls inside the wait, and the time they took end to end if run one after another.
    pub calls: usize,
    pub call_ms: u64,
    /// Calls that ran after the turn ended (put-off readings, canon, summaries).
    pub background_calls: usize,
    pub background_ms: u64,
    /// Characters sent (system and prompt) and replies written, over every call of the turn.
    pub chars_in: usize,
    pub chars_out: usize,
    /// Calls that were asked again (a repair, an empty reply, a thinking-off retry).
    pub retries: usize,
    pub stages: Vec<StageRow>,
}

/// One stage of the pipeline (`reply.voice`, `read.body`, ...), over a turn or the whole log.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct StageRow {
    pub stage: String,
    /// chat | utility | decision | player | judge | "" when the call did not say.
    pub kind: String,
    pub background: bool,
    pub calls: usize,
    pub median_ms: u64,
    pub total_ms: u64,
    pub chars_in: usize,
    /// The largest reply budget asked, and the longest reply it got (characters): a stage that asks
    /// for 16 384 tokens and writes 600 characters is over-asking.
    pub max_tokens: u64,
    pub chars_out: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Budget {
    /// Newest first.
    pub turns: Vec<TurnRow>,
    /// Over every turn counted, in the wait first, then after it; the longest first.
    pub stages: Vec<StageRow>,
    pub median_wall_ms: u64,
    pub median_calls: usize,
}

fn med(v: &mut [u64]) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

fn stage_rows(calls: &[&Value]) -> Vec<StageRow> {
    let mut by: BTreeMap<(String, String, bool), Vec<&Value>> = BTreeMap::new();
    for c in calls {
        by.entry((s(c, "stage"), s(c, "kind"), c["background"].as_bool().unwrap_or(false))).or_default().push(c);
    }
    let mut out: Vec<StageRow> = by
        .into_iter()
        .map(|((stage, kind, background), v)| {
            let mut ms: Vec<u64> = v.iter().map(|c| c["wall_ms"].as_u64().unwrap_or(0)).collect();
            StageRow {
                stage,
                kind,
                background,
                calls: v.len(),
                total_ms: ms.iter().sum(),
                median_ms: med(&mut ms),
                chars_in: v.iter().map(|c| c["system_chars"].as_u64().unwrap_or(0) as usize + c["prompt_chars"].as_u64().unwrap_or(0) as usize).sum(),
                max_tokens: v.iter().map(|c| c["max_tokens"].as_u64().unwrap_or(0)).max().unwrap_or(0),
                chars_out: v.iter().map(|c| c["reply_chars"].as_u64().unwrap_or(0) as usize).max().unwrap_or(0),
            }
        })
        .collect();
    out.sort_by(|a, b| a.background.cmp(&b.background).then(b.total_ms.cmp(&a.total_ms)));
    out
}

/// The budget from the log's text. `session`: only that session's turns; `last`: at most this
/// many turns, newest first. Lines that are not JSON, and calls with no turn (a Create assistant),
/// are left out.
pub fn from_log(text: &str, session: Option<&str>, last: usize) -> Budget {
    let mut calls: Vec<Value> = Vec::new();
    let mut turns: Vec<Value> = Vec::new();
    for l in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        match v["line"].as_str() {
            Some("call") => calls.push(v),
            Some("turn") => turns.push(v),
            _ => {}
        }
    }
    let mut rows: Vec<TurnRow> = Vec::new();
    for t in turns.iter().filter(|t| session.is_none_or(|s| t["session"].as_str() == Some(s))) {
        let id = s(t, "turn");
        let mine: Vec<&Value> = calls.iter().filter(|c| c["turn"].as_str() == Some(id.as_str())).collect();
        let wait: Vec<&&Value> = mine.iter().filter(|c| !c["background"].as_bool().unwrap_or(false)).collect();
        let after: Vec<&&Value> = mine.iter().filter(|c| c["background"].as_bool().unwrap_or(false)).collect();
        let ms = |v: &[&&Value]| v.iter().map(|c| c["wall_ms"].as_u64().unwrap_or(0)).sum::<u64>();
        rows.push(TurnRow {
            turn: id,
            session: s(t, "session"),
            kind: s(t, "turn_kind"),
            at: s(t, "at"),
            wall_ms: t["wall_ms"].as_u64().unwrap_or(0),
            calls: wait.len(),
            call_ms: ms(&wait),
            background_calls: after.len(),
            background_ms: ms(&after),
            chars_in: mine.iter().map(|c| c["system_chars"].as_u64().unwrap_or(0) as usize + c["prompt_chars"].as_u64().unwrap_or(0) as usize).sum(),
            chars_out: mine.iter().map(|c| c["reply_chars"].as_u64().unwrap_or(0) as usize).sum(),
            retries: mine.iter().filter(|c| !c["retry"].is_null()).count(),
            stages: stage_rows(&mine),
        });
    }
    rows.sort_by(|a, b| b.at.cmp(&a.at));
    rows.truncate(last.max(1));
    let counted: Vec<&Value> = calls.iter().filter(|c| rows.iter().any(|r| c["turn"].as_str() == Some(r.turn.as_str()))).collect();
    let mut walls: Vec<u64> = rows.iter().map(|r| r.wall_ms).collect();
    let mut ncalls: Vec<u64> = rows.iter().map(|r| r.calls as u64).collect();
    Budget { stages: stage_rows(&counted), median_wall_ms: med(&mut walls), median_calls: med(&mut ncalls) as usize, turns: rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn call(turn: &str, stage: &str, kind: &str, bg: bool, ms: u64, sys: u64, prompt: u64, max: u64, out: u64) -> String {
        format!(r#"{{"line":"call","at":"t","session":"s1","turn":"{turn}","turn_kind":"send","stage":"{stage}","kind":"{kind}","retry":null,"background":{bg},"wall_ms":{ms},"system_chars":{sys},"prompt_chars":{prompt},"max_tokens":{max},"reply_chars":{out}}}"#)
    }

    fn log() -> String {
        [
            call("a", "read.body", "decision", false, 7000, 85, 5000, 768, 90),
            call("a", "reply.voice", "chat", false, 12000, 13000, 4000, 16384, 1800),
            call("a", "read.reply", "decision", true, 7500, 85, 5200, 768, 80),
            r#"{"line":"turn","at":"2026-11-06T10:00:00Z","session":"s1","turn":"a","turn_kind":"send","wall_ms":19500}"#.to_string(),
            call("b", "reply.voice", "chat", false, 11000, 13000, 4000, 16384, 1500),
            r#"{"line":"turn","at":"2026-11-06T10:01:00Z","session":"s2","turn":"b","turn_kind":"send","wall_ms":11200}"#.to_string(),
            "not json".to_string(),
        ]
        .join("\n")
    }

    #[test]
    fn a_turn_counts_the_wait_and_what_ran_after_it() {
        let b = from_log(&log(), Some("s1"), 10);
        assert_eq!(b.turns.len(), 1);
        let t = &b.turns[0];
        assert_eq!((t.calls, t.call_ms, t.wall_ms), (2, 19000, 19500));
        assert_eq!((t.background_calls, t.background_ms), (1, 7500));
        assert_eq!(t.chars_in, 85 + 5000 + 13000 + 4000 + 85 + 5200);
        assert_eq!(t.chars_out, 90 + 1800 + 80);
    }

    #[test]
    fn stages_say_what_they_asked_and_what_they_used() {
        let b = from_log(&log(), None, 10);
        let voice = b.stages.iter().find(|s| s.stage == "reply.voice").unwrap();
        assert_eq!((voice.calls, voice.max_tokens, voice.chars_out), (2, 16384, 1800));
        let read = b.stages.iter().find(|s| s.stage == "read.reply").unwrap();
        assert!(read.background, "the put-off reading is listed after the wait");
        assert!(b.stages.iter().position(|s| s.stage == "read.reply") > b.stages.iter().position(|s| s.stage == "read.body"), "background stages sort last");
    }

    #[test]
    fn newest_first_limited_and_medians() {
        let b = from_log(&log(), None, 1);
        assert_eq!(b.turns.len(), 1);
        assert_eq!(b.turns[0].turn, "b", "newest first");
        let all = from_log(&log(), None, 10);
        assert_eq!(all.median_wall_ms, 19500);
        assert!(from_log("", None, 5).turns.is_empty());
    }
}
