//! Turn beats: the player's line read into what their character says, does
//! and thinks, in order (TURN-BEATS r1-r2; Erah 10-18: direction C).
//!
//! The player's markup is read first, with no model: `"speech"`, `*action*`,
//! `{thought}` and `((out of character))`. A one-word `*word*` inside a
//! sentence is emphasis, not an action. Plain text is what's left: in a line
//! with actions but no quotes it is speech (the asterisk dialect); otherwise
//! it is prose, which may mix actions and thoughts (the literary dialect).
//! Only prose goes to the utility model, sentence by sentence, and the
//! player's own markup always wins.
//!
//! The stored line never changes. A model's (or, later, the player's) reading
//! is kept beside it in `chat_message.turn`; editing the line clears it.
//!
//! Thoughts are the character's alone. The cast hears them as subtext, marked
//! private, or not at all (Settings); the room, rolls, cues, the Recorder and
//! summaries never hear them.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::chat::{self, ChatMessage};

/// library.db v24: a player line's reading, when it is more than its markup.
pub const SCHEMA_V24: &str = "ALTER TABLE chat_message ADD COLUMN turn TEXT;";

/// Stored with each model reading, so a later prompt change is visible.
pub const PROMPT_VERSION: &str = "kyma-turn-1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Say,
    Do,
    Think,
    Ooc,
    /// Unmarked narration not yet read: actions and thoughts may be mixed.
    Prose,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    pub kind: Kind,
    pub text: String,
}

/// A reading kept beside the line: who made it, and the beats.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reading {
    /// `model` (the utility pass) or `player` (a correction).
    pub source: String,
    #[serde(default)]
    pub version: String,
    pub beats: Vec<Beat>,
}

/// How the cast hears the player's thoughts (Settings › Play).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Thoughts {
    /// Sent, marked private: the reply may use them as subtext only.
    #[default]
    Subtext,
    /// Left out; the cast is told only that there were some.
    Hidden,
}

// ───────────────────────── markup ─────────────────────────

fn push(out: &mut Vec<Beat>, kind: Kind, text: &str) {
    let t = text.trim();
    // Joining punctuation between marked runs is not a beat.
    if !t.chars().any(char::is_alphanumeric) {
        return;
    }
    match out.last_mut() {
        Some(prev) if prev.kind == kind && kind != Kind::Say => {
            prev.text.push(' ');
            prev.text.push_str(t);
        }
        _ => out.push(Beat { kind, text: t.to_string() }),
    }
}

/// The closing marker's index, or the end of the text when it never closes
/// (a half-typed line still reads well).
fn close_at(chars: &[char], from: usize, close: &[char]) -> usize {
    (from..chars.len()).find(|&j| close.contains(&chars[j])).unwrap_or(chars.len())
}

/// The player's markup, read in order. No model.
pub fn parse(text: &str) -> Vec<Beat> {
    let text = chat::model_text(text);
    let c: Vec<char> = text.chars().collect();
    let mut out: Vec<Beat> = Vec::new();
    let mut plain = String::new();
    let flush = |out: &mut Vec<Beat>, plain: &mut String| {
        push(out, Kind::Prose, plain);
        plain.clear();
    };
    let s = |a: usize, b: usize| c[a..b.min(c.len())].iter().collect::<String>();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '(' && c.get(i + 1) == Some(&'(') {
            if let Some(end) = text_find(&c, i + 2, "))") {
                flush(&mut out, &mut plain);
                out.push(Beat { kind: Kind::Ooc, text: s(i, end + 2) });
                i = end + 2;
                continue;
            }
        }
        match ch {
            '{' => {
                flush(&mut out, &mut plain);
                let end = close_at(&c, i + 1, &['}']);
                push(&mut out, Kind::Think, &s(i + 1, end));
                i = end + 1;
            }
            '"' | '“' => {
                flush(&mut out, &mut plain);
                let end = close_at(&c, i + 1, &['"', '”']);
                let quoted = s(i, end + 1);
                if quoted.chars().any(char::is_alphanumeric) {
                    out.push(Beat { kind: Kind::Say, text: quoted });
                }
                i = end + 1;
            }
            '*' if c.get(i + 1) == Some(&'*') => {
                // **strong** is emphasis wherever it is.
                let end = text_find(&c, i + 2, "**").unwrap_or(c.len());
                plain.push_str(&s(i + 2, end));
                i = end + 2;
            }
            '*' => {
                let end = close_at(&c, i + 1, &['*']);
                let inner = s(i + 1, end);
                // One word mid-sentence is stress ("my desire to *attempt* to"); one
                // word at a sentence's edge is an action ("*grins*").
                let before = c[..i].iter().rev().find(|ch| !ch.is_whitespace());
                let after = c.get(end + 1..).and_then(|r| r.iter().find(|ch| !ch.is_whitespace()));
                let mid = before.is_some_and(|b| b.is_alphanumeric() || *b == ',') && after.is_some_and(|a| *a != '*' && *a != '"' && *a != '“');
                if end < c.len() && !inner.trim().is_empty() && !inner.contains(char::is_whitespace) && mid {
                    // *attempt* inside a sentence: a stressed word.
                    plain.push_str(&inner);
                } else {
                    flush(&mut out, &mut plain);
                    push(&mut out, Kind::Do, &inner);
                }
                i = end + 1;
            }
            _ => {
                plain.push(ch);
                i += 1;
            }
        }
    }
    flush(&mut out, &mut plain);
    // Asterisk dialect: with actions marked and no quotes, plain text is speech.
    let has_do = out.iter().any(|b| b.kind == Kind::Do);
    let has_say = out.iter().any(|b| b.kind == Kind::Say);
    if has_do && !has_say {
        for b in out.iter_mut().filter(|b| b.kind == Kind::Prose) {
            b.kind = Kind::Say;
        }
    }
    out
}

fn text_find(c: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    (from..c.len().saturating_sub(p.len() - 1)).find(|&j| c[j..j + p.len()] == p[..])
}

// ───────────────────────── the model's reading ─────────────────────────

/// Prose waiting for a reading: the turn has unmarked narration.
pub fn needs_reading(beats: &[Beat]) -> bool {
    beats.iter().any(|b| b.kind == Kind::Prose)
}

/// Prose into sentences, so each can be labelled whole.
pub fn sentences(prose: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let c: Vec<char> = prose.chars().collect();
    for (i, ch) in c.iter().enumerate() {
        cur.push(*ch);
        let ends = matches!(ch, '.' | '!' | '?' | '…');
        let next_space = c.get(i + 1).is_none_or(|n| n.is_whitespace());
        if ends && next_space && cur.chars().any(char::is_alphanumeric) {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if cur.chars().any(char::is_alphanumeric) {
        out.push(cur.trim().to_string());
    }
    out
}

/// The utility pass's prompt: every prose sentence of the turn, numbered.
/// Marked beats are shown for context but are not asked about.
pub fn reading_prompt(beats: &[Beat], who: &str) -> (String, usize) {
    let mut p = format!(
        "A player wrote this turn for their character, {who}, in a role-play story. Label each numbered sentence:\n\
- do: something {who} visibly does, or how {who} looks or sounds: anything another person in the scene could see or hear\n\
- say: words {who} speaks aloud\n\
- think: {who}'s private thoughts, feelings or reflections, which nobody else can perceive\n\n\
Lines without a number are already marked by the player; they are only there for context.\n\n"
    );
    let mut n = 0;
    for b in beats {
        match b.kind {
            Kind::Prose => {
                for s in sentences(&b.text) {
                    n += 1;
                    p.push_str(&format!("{n}. {s}\n"));
                }
            }
            k => p.push_str(&format!("({}) {}\n", label(k), b.text)),
        }
    }
    p.push_str(&format!(
        "\nAnswer with only a fenced block holding exactly {n} labels, in order:\n```labels\n[\"do\", \"think\"]\n```"
    ));
    (p, n)
}

fn label(k: Kind) -> &'static str {
    match k {
        Kind::Say => "says",
        Kind::Do => "does",
        Kind::Think => "thinks",
        Kind::Ooc => "out of character",
        Kind::Prose => "narrates",
    }
}

/// The labels from the model's answer. Exactly `n`, each one known, or an error.
pub fn parse_labels(text: &str, n: usize) -> Result<Vec<Kind>, String> {
    let start = text.find('[').ok_or("The reading had no list.")?;
    let end = text.rfind(']').filter(|&e| e > start).ok_or("The reading's list never closed.")?;
    let raw: Vec<String> = serde_json::from_str(&text[start..=end]).map_err(|e| format!("The reading's list didn't parse: {e}"))?;
    if raw.len() != n {
        return Err(format!("The reading labelled {} sentences, not {n}.", raw.len()));
    }
    raw.iter()
        .map(|l| match l.trim().to_lowercase().as_str() {
            "do" | "does" | "action" => Ok(Kind::Do),
            "say" | "says" | "speech" => Ok(Kind::Say),
            "think" | "thinks" | "thought" => Ok(Kind::Think),
            other => Err(format!("The reading used an unknown label: {other}")),
        })
        .collect()
}

/// The beats with each prose sentence given its label. Marked beats stay
/// as the player wrote them.
pub fn apply_labels(beats: &[Beat], labels: &[Kind]) -> Vec<Beat> {
    let mut out = Vec::new();
    let mut next = labels.iter();
    for b in beats {
        if b.kind == Kind::Prose {
            for s in sentences(&b.text) {
                push(&mut out, *next.next().unwrap_or(&Kind::Prose), &s);
            }
        } else {
            out.push(b.clone());
        }
    }
    out
}

/// Keep a reading beside its line.
pub fn store(conn: &Connection, message_id: &str, beats: &[Beat], source: &str) -> Result<(), String> {
    let r = Reading { source: source.into(), version: PROMPT_VERSION.into(), beats: beats.to_vec() };
    let json = serde_json::to_string(&r).map_err(|e| e.to_string())?;
    conn.execute("UPDATE chat_message SET turn = ?2 WHERE id = ?1", params![message_id, json]).map_err(|e| e.to_string())?;
    Ok(())
}

/// The player's fix: the same beats (same words, same order), kinds changed.
/// Only said, done and thought can be chosen; out-of-character stays as typed.
pub fn set_by_player(conn: &Connection, m: &ChatMessage, beats: Vec<Beat>) -> Result<(), String> {
    if m.kind != "pc" {
        return Err("Only your own lines are read into beats.".into());
    }
    let now = beats_of(m);
    let same_words = now.len() == beats.len() && now.iter().zip(&beats).all(|(a, b)| a.text == b.text);
    let kinds_ok = now.iter().zip(&beats).all(|(a, b)| (a.kind == Kind::Ooc) == (b.kind == Kind::Ooc) && b.kind != Kind::Prose);
    if !same_words || !kinds_ok {
        return Err("That reading doesn't match the line any more. Open it again.".into());
    }
    store(conn, &m.id, &beats, "player")
}

// ───────────────────────── what each listener gets ─────────────────────────

/// A line's beats: its stored reading, else its markup.
pub fn beats_of(m: &ChatMessage) -> Vec<Beat> {
    m.turn
        .as_deref()
        .and_then(|t| serde_json::from_str::<Reading>(t).ok())
        .map(|r| r.beats)
        .unwrap_or_else(|| parse(&m.content))
}

/// What anyone in the scene could perceive of a player's line: thoughts
/// removed. For the room, rolls, cues, the Recorder and summaries.
pub fn heard_text(beats: &[Beat]) -> String {
    beats.iter().filter(|b| b.kind != Kind::Think).map(|b| b.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// `heard_text` for any log line; other kinds pass through `model_text`.
pub fn heard(m: &ChatMessage) -> String {
    if m.kind == "pc" {
        heard_text(&beats_of(m))
    } else {
        chat::model_text(&m.content)
    }
}

/// A player line as the voicing model sees it. A line of one plain beat is
/// sent as written; anything richer is laid out beat by beat, in order, with
/// thoughts marked private (or left out).
pub fn for_cast(m: &ChatMessage, who: &str, thoughts: Thoughts) -> String {
    if m.kind != "pc" {
        return chat::model_text(&m.content);
    }
    let beats = beats_of(m);
    let thinks = beats.iter().any(|b| b.kind == Kind::Think);
    if beats.len() <= 1 && !thinks {
        return chat::model_text(&m.content);
    }
    let who = if who.trim().is_empty() { "The player's character" } else { who.trim() };
    let mut s = format!("({who}'s turn, in order.");
    match (thinks, thoughts) {
        (true, Thoughts::Subtext) => s.push_str(&format!(
            " Lines marked \"thinks\" are {who}'s private thoughts: nobody else can hear or see them. Let them shape subtext only; no one answers or quotes them as if spoken."
        )),
        (true, Thoughts::Hidden) => s.push_str(&format!(" {who} also had private thoughts here; nobody can perceive them.")),
        _ => {}
    }
    s.push(')');
    for b in &beats {
        if b.kind == Kind::Think && thoughts == Thoughts::Hidden {
            continue;
        }
        s.push_str(&format!("\n- {}: {}", label(b.kind), b.text));
    }
    s
}

/// Standing rule for unread prose (light mode, or before a reading lands):
/// narration can carry thoughts, and characters react to what they perceive.
pub const PERCEIVE_RULE: &str = "\n\nThe player's narration may include their character's private thoughts, and text in {curly braces} is always a thought. Characters react only to what they can see and hear: never to a thought, and never as if a thought had been said aloud.";

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(b: &[Beat]) -> Vec<Kind> {
        b.iter().map(|b| b.kind).collect()
    }

    /// Erah's turn from the Struggle session (10-18), cut down.
    const XERAH: &str = "I squint at her, my grin fighting my desire to *attempt* to be serious. It isn't about me. Do I enjoy it? Sure. “Deal!” I say, sticking my hand out to shake hers.";

    #[test]
    fn a_stressed_word_is_not_an_action_and_quotes_split_the_prose() {
        let b = parse(XERAH);
        assert_eq!(kinds(&b), [Kind::Prose, Kind::Say, Kind::Prose]);
        assert!(b[0].text.contains("desire to attempt to be serious"));
        assert_eq!(b[1].text, "“Deal!”");
        assert!(needs_reading(&b));
    }

    #[test]
    fn marked_lines_need_no_model() {
        let b = parse("*walks to the stream and sits* \"It's colder than it looks.\" {He'll follow. He always does.} *skips a stone* ((let's move this along))");
        assert_eq!(kinds(&b), [Kind::Do, Kind::Say, Kind::Think, Kind::Do, Kind::Ooc]);
        assert_eq!(b[2].text, "He'll follow. He always does.");
        assert_eq!(b[4].text, "((let's move this along))");
        assert!(!needs_reading(&b));
    }

    #[test]
    fn asterisk_dialect_plain_text_is_speech() {
        assert_eq!(kinds(&parse("*waves* Hi there! *grins*")), [Kind::Do, Kind::Say, Kind::Do]);
        assert_eq!(kinds(&parse("Fine. *nods* Let's go.")), [Kind::Say, Kind::Do, Kind::Say]);
        assert_eq!(kinds(&parse("I *really* mean it.")), [Kind::Prose]);
    }

    #[test]
    fn unclosed_markers_run_to_the_end_and_strong_is_emphasis() {
        assert_eq!(kinds(&parse("\"Wait, I")), [Kind::Say]);
        assert_eq!(kinds(&parse("{and if she knows")), [Kind::Think]);
        let b = parse("I **really** mean it.");
        assert_eq!((kinds(&b), b[0].text.as_str()), (vec![Kind::Prose], "I really mean it."));
        assert_eq!(kinds(&parse("/ooc slower please")), [Kind::Ooc]);
    }

    #[test]
    fn the_model_labels_prose_sentences_and_never_touches_markup() {
        let b = parse(XERAH);
        let (prompt, n) = reading_prompt(&b, "Xerah");
        assert_eq!(n, 5);
        assert!(prompt.contains("1. I squint at her") && prompt.contains("(says) “Deal!”") && prompt.contains("5. I say, sticking"));
        let labels = parse_labels("```labels\n[\"do\",\"think\",\"think\",\"think\",\"do\"]\n```", n).unwrap();
        let read = apply_labels(&b, &labels);
        assert_eq!(kinds(&read), [Kind::Do, Kind::Think, Kind::Say, Kind::Do]);
        assert_eq!(read[1].text, "It isn't about me. Do I enjoy it? Sure.");
        assert!(parse_labels("[\"do\"]", 2).is_err());
        assert!(parse_labels("[\"dance\"]", 1).is_err());
    }

    fn pc(content: &str, turn: Option<String>) -> ChatMessage {
        ChatMessage {
            id: "m".into(), seq: 1, kind: "pc".into(), character_id: None, content: content.into(), created_at: "t".into(),
            event_seq: None, edited: false, beat: None, test: false, turn,
        }
    }

    #[test]
    fn the_cast_hears_thoughts_as_subtext_or_not_at_all_and_the_room_never() {
        let m = pc("*sits* {Mara knows.} \"Hello.\"", None);
        let sub = for_cast(&m, "Iris", Thoughts::Subtext);
        assert!(sub.starts_with("(Iris's turn, in order.") && sub.contains("- thinks: Mara knows.") && sub.contains("- says: \"Hello.\""));
        let hid = for_cast(&m, "Iris", Thoughts::Hidden);
        assert!(!hid.contains("Mara knows") && hid.contains("private thoughts here"));
        assert_eq!(heard(&m), "sits \"Hello.\"");
        // A plain one-beat line goes as written.
        assert_eq!(for_cast(&pc("Hello there.", None), "Iris", Thoughts::Subtext), "Hello there.");
    }

    #[test]
    fn the_player_fix_changes_kinds_but_never_words() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let cs = &conn;
        cs.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', '', 'Kit', 't', 't')", []).unwrap();
        let m = crate::chat::append(cs, "s", "pc", None, "*sits* I wonder if she knows.").unwrap();
        let mut b = beats_of(&m);
        assert_eq!(kinds(&b), [Kind::Do, Kind::Say]);
        b[1].kind = Kind::Think;
        set_by_player(cs, &m, b.clone()).unwrap();
        let m = crate::chat::messages(cs, "s").unwrap().pop().unwrap();
        assert_eq!(kinds(&beats_of(&m)), [Kind::Do, Kind::Think]);
        assert_eq!(heard(&m), "sits");
        b[1].text = "Something else.".into();
        assert!(set_by_player(cs, &m, b).is_err(), "words can't change through a fix");
    }

    #[test]
    fn a_stored_reading_wins_over_markup() {
        let b = apply_labels(&parse(XERAH), &[Kind::Do, Kind::Think, Kind::Think, Kind::Think, Kind::Do]);
        let json = serde_json::to_string(&Reading { source: "model".into(), version: PROMPT_VERSION.into(), beats: b }).unwrap();
        let m = pc(XERAH, Some(json));
        assert!(!heard(&m).contains("Do I enjoy it"));
        assert!(for_cast(&m, "Xerah", Thoughts::Subtext).contains("- thinks: It isn't about me."));
    }
}
