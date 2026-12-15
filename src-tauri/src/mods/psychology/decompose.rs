//! Kyma proposes a reading from a card (SCENE-ENGINE r4 §3.2, §3.3; build
//! step S2). The decomposition pipeline cut to what Kyma needs: pick the
//! primaries, then the shadows, then read each *Won't do* phrase into
//! "holds to" primitives. Steps 4-5 of the Python pipeline (cultural flavor,
//! synthesis) are skipped: the card's own prose already does that.
//!
//! This module is pure: prompts in, parsed and validated proposals out. The
//! queue in `reading_queue` makes the calls. The model proposes; the engine
//! checks every id against the catalog, drops what doesn't fit, and
//! normalizes. Primitives without a card body (D-049) are never offered.

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::archetypes::{pack, round_to, Weighted};
use crate::library::CardView;
use crate::readings::{HoldsTo, MAX_PRIMARY};

/// Stored with each assisted reading, so a later prompt change is visible.
pub const PROMPT_VERSION: &str = "kyma-read-1";

/// Per-field cap on card text sent to the model, in characters.
const FIELD_CAP: usize = 6000;
const GREETING_CAP: usize = 1500;
const GREETINGS: usize = 2;
const MAX_SHADOW_PROPOSED: usize = 2;
const MAX_HOLDS_PRIMITIVES: usize = 3;

pub const SYSTEM: &str = "You are an expert in archetypal psychology and behavioral decomposition. \
You read characters for their underlying behavioral primitives: universal psychological building blocks \
like 'justice-seeking', 'strategic-deception' or 'joyful-optimism'. You use only the primitive ids you are given. \
Always respond with valid JSON matching the requested shape. No markdown, no explanation outside the JSON.";

fn cap(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n).collect();
    out.push_str(" […]");
    out
}

/// The card's voice layer (ARCHETYPAL-LENS §1): who they are and how they talk.
pub fn card_context(card: &CardView) -> String {
    let mut out = format!("Name: {}\n", card.name.trim());
    for (label, text) in [
        ("Description", &card.description),
        ("Personality", &card.personality),
        ("Scenario", &card.scenario),
        ("Example dialogue", &card.mes_example),
    ] {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n{label}:\n{}\n", cap(text, FIELD_CAP)));
        }
    }
    let greetings: Vec<&String> = std::iter::once(&card.first_mes)
        .chain(card.alternate_greetings.iter())
        .filter(|g| !g.trim().is_empty())
        .take(GREETINGS)
        .collect();
    for (i, g) in greetings.iter().enumerate() {
        out.push_str(&format!("\nGreeting {} (voice evidence):\n{}\n", i + 1, cap(g, GREETING_CAP)));
    }
    out
}

/// True when the card has enough to read (more than a name).
pub fn readable(card: &CardView) -> bool {
    [&card.description, &card.personality, &card.scenario, &card.mes_example, &card.first_mes]
        .iter()
        .any(|t| !t.trim().is_empty())
}

/// The primitives a reading may use: those with a card body (D-049).
fn offered(id: &str) -> bool {
    pack().primitive(id).is_some_and(|p| p.body != "scoring-only")
}

/// The catalog as the model sees it: by category, `id — Name: description`.
pub fn catalog_text() -> String {
    let p = pack();
    let mut cats: Vec<&str> = p.primitives.iter().map(|x| x.category.as_str()).collect();
    cats.sort();
    cats.dedup();
    let mut out = String::new();
    for cat in cats {
        out.push_str(&format!("### {cat}\n"));
        for x in p.primitives.iter().filter(|x| x.category == cat && x.body != "scoring-only") {
            out.push_str(&format!("- {} — {}: {}\n", x.id, x.name, x.description.trim()));
        }
        out.push('\n');
    }
    out
}

pub fn primaries_prompt(card: &CardView) -> String {
    format!(
        r#"Read this roleplay character and select the behavioral primitives that best describe them.

## Character
{context}
## Available primitives
{catalog}
## Task
Select 4 to 7 primary primitives from the list above that best capture this character's psychology. For each:
- use only an id that appears in the list
- give a weight between 0.05 and 0.50 for how dominant it is; the weights should sum to about 1.0
- write a one-line rationale: why it fits
- write a one-line manifestation: how it shows in this character's behavior, specific to them

Respond with a JSON array only:
[
  {{"primitive_id": "exact-id-from-the-list", "weight": 0.30, "rationale": "Why this fits", "manifestation": "How it shows in them"}}
]"#,
        context = card_context(card),
        catalog = catalog_text()
    )
}

fn selection_lines(primary: &[Weighted]) -> String {
    let p = pack();
    primary
        .iter()
        .map(|w| {
            let name = p.primitive(&w.primitive_id).map(|x| x.name.as_str()).unwrap_or("");
            format!("- {} ({name}), weight {}", w.primitive_id, w.weight)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn shadows_prompt(card: &CardView, primary: &[Weighted]) -> String {
    format!(
        r#"Identify the shadow of this roleplay character: the darker patterns that surface under stress, threat, or when their values are challenged.

## Character
{context}
## Their primaries (already chosen)
{chosen}

## Available primitives
{catalog}
## Task
Choose 1 or 2 shadow primitives from the list (the growth-shadow category if one fits). Do not repeat a primary. For each:
- weight between 0.05 and 0.25: how prominent the shadow is
- trigger: the situations that wake it, in one line
- manifestation: how it shows in this character when it wakes, in one line

Respond with a JSON array only:
[
  {{"primitive_id": "exact-id-from-the-list", "weight": 0.15, "trigger": "When X happens", "manifestation": "They become Y"}}
]"#,
        context = card_context(card),
        chosen = selection_lines(primary),
        catalog = catalog_text()
    )
}

/// *Won't do* phrases read as "holds to" lines (§3.3): 1-3 primitives each.
pub fn holds_to_prompt(card: &CardView, primary: &[Weighted], phrases: &[String]) -> String {
    let numbered = phrases.iter().enumerate().map(|(i, p)| format!("{}. {}", i + 1, p.trim())).collect::<Vec<_>>().join("\n");
    format!(
        r#"This roleplay character's author listed things the character won't do. Read each one as the behavioral primitives it expresses, so the commitment generalizes beyond its literal wording.

## Character
Name: {name}
Their primaries:
{chosen}

## Won't do
{numbered}

## Available primitives
{catalog}
## Task
For each numbered line, choose 1 to 3 primitives from the list that the commitment expresses, with weights that sum to 1.0. If no primitive fits exactly (there is no plain "honesty", for example), pick the nearest and say why in one line.

Respond with a JSON array only, one entry per line:
[
  {{"line": 1, "primitives": [{{"primitive_id": "exact-id-from-the-list", "weight": 0.6}}], "why": "Which you picked and why"}}
]"#,
        name = card.name.trim(),
        chosen = selection_lines(primary),
        catalog = catalog_text()
    )
}

// ───────────────────────── parsing ─────────────────────────

/// The first JSON array or object in a reply, ignoring any thinking block,
/// code fences, or prose around it.
pub fn extract_json(raw: &str) -> Option<Value> {
    let mut text = raw;
    if let Some(end) = text.rfind("</think>") {
        text = &text[end + "</think>".len()..];
    }
    for (i, ch) in text.char_indices() {
        if ch != '[' && ch != '{' {
            continue;
        }
        let mut it = serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>();
        if let Some(Ok(v)) = it.next() {
            if v.is_array() || v.is_object() {
                return Some(v);
            }
        }
    }
    None
}

/// An array reply, or the first array inside an object reply
/// (`{"primaries": [...]}`), or a lone object as a one-item array.
fn as_items(v: Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a,
        Value::Object(o) => match o.values().find(|x| x.is_array()) {
            Some(Value::Array(a)) => a.clone(),
            _ => vec![Value::Object(o)],
        },
        _ => vec![],
    }
}

#[derive(Deserialize)]
struct Pick {
    #[serde(alias = "id", alias = "primitive")]
    primitive_id: String,
    #[serde(default)]
    weight: Value,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    manifestation: String,
    #[serde(default, alias = "trigger_conditions")]
    trigger: String,
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('%').parse::<f64>().ok().map(|x| if s.contains('%') { x / 100.0 } else { x }),
        _ => None,
    }
    .filter(|x| x.is_finite() && *x > 0.0)
}

/// What the model proposed, after the engine's checks. `dropped` names what
/// was thrown out and why, for the log and for a retry's feedback.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Proposal {
    pub picks: Vec<Weighted>,
    /// Per primitive: `{"rationale"|"trigger": …, "manifestation": …}`.
    pub notes: Map<String, Value>,
    pub dropped: Vec<String>,
}

fn clean_picks(items: Vec<Value>, exclude: &[Weighted], max: usize, w_range: (f64, f64)) -> Proposal {
    let mut out = Proposal::default();
    for item in items {
        let Ok(p) = serde_json::from_value::<Pick>(item) else {
            out.dropped.push("an entry without a primitive_id".into());
            continue;
        };
        let id = p.primitive_id.trim().to_lowercase().replace(' ', "-");
        if pack().primitive(&id).is_none() {
            out.dropped.push(format!("“{id}” isn't in the list"));
            continue;
        }
        if !offered(&id) {
            out.dropped.push(format!("“{id}” isn't offered yet"));
            continue;
        }
        if out.picks.iter().chain(exclude).any(|w| w.primitive_id == id) {
            out.dropped.push(format!("“{id}” is repeated"));
            continue;
        }
        let Some(weight) = number(&p.weight) else {
            out.dropped.push(format!("“{id}” has no usable weight"));
            continue;
        };
        let weight = weight.clamp(w_range.0, w_range.1);
        let mut note = Map::new();
        if !p.rationale.trim().is_empty() {
            note.insert("rationale".into(), json!(p.rationale.trim()));
        }
        if !p.trigger.trim().is_empty() {
            note.insert("trigger".into(), json!(p.trigger.trim()));
        }
        if !p.manifestation.trim().is_empty() {
            note.insert("manifestation".into(), json!(p.manifestation.trim()));
        }
        if !note.is_empty() {
            out.notes.insert(id.clone(), Value::Object(note));
        }
        out.picks.push(Weighted { primitive_id: id, weight });
    }
    if out.picks.len() > max {
        out.picks.sort_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap_or(std::cmp::Ordering::Equal));
        for w in out.picks.drain(max..) {
            out.dropped.push(format!("“{}” is past the limit of {max}", w.primitive_id));
            out.notes.remove(&w.primitive_id);
        }
    }
    out
}

/// Primaries: at most 7, weights clamped to 0.05-0.50 (normalized on save).
pub fn parse_primaries(raw: &str) -> Result<Proposal, String> {
    let v = extract_json(raw).ok_or("The reply had no JSON in it")?;
    let p = clean_picks(as_items(v), &[], MAX_PRIMARY, (0.05, 0.50));
    if p.picks.is_empty() {
        return Err(if p.dropped.is_empty() {
            "The reply listed no primitives".to_string()
        } else {
            format!("None of the primitives could be used: {}", p.dropped.join("; "))
        });
    }
    Ok(p)
}

/// Shadows: at most 2, none repeating a primary, weights 0.05-0.25.
pub fn parse_shadows(raw: &str, primary: &[Weighted]) -> Result<Proposal, String> {
    let v = extract_json(raw).ok_or("The reply had no JSON in it")?;
    Ok(clean_picks(as_items(v), primary, MAX_SHADOW_PROPOSED, (0.05, 0.25)))
}

#[derive(Deserialize)]
struct HoldsLine {
    #[serde(alias = "index", alias = "phrase_index")]
    line: Value,
    #[serde(default)]
    primitives: Vec<Value>,
    #[serde(default, alias = "rationale")]
    why: String,
}

/// One "holds to" line per phrase, in the author's words. A phrase the model
/// didn't read (or read into nothing usable) stays `written`.
pub fn parse_holds_to(raw: &str, phrases: &[String]) -> Result<Vec<HoldsTo>, String> {
    let v = extract_json(raw).ok_or("The reply had no JSON in it")?;
    let mut read: Vec<Option<(Vec<Weighted>, String)>> = vec![None; phrases.len()];
    for (pos, item) in as_items(v).into_iter().enumerate() {
        let Ok(h) = serde_json::from_value::<HoldsLine>(item) else { continue };
        let idx = number(&h.line).map(|n| n as usize).filter(|n| (1..=phrases.len()).contains(n)).map(|n| n - 1).unwrap_or(pos);
        if idx >= phrases.len() || read[idx].is_some() {
            continue;
        }
        // Normalized below, so any positive scale is fine.
        let p = clean_picks(h.primitives, &[], MAX_HOLDS_PRIMITIVES, (1e-6, f64::MAX));
        if p.picks.is_empty() {
            continue;
        }
        let total: f64 = p.picks.iter().map(|w| w.weight).sum();
        let picks = p.picks.into_iter().map(|w| Weighted { weight: round_to(w.weight / total, 4), ..w }).collect();
        read[idx] = Some((picks, h.why.trim().to_string()));
    }
    Ok(phrases
        .iter()
        .zip(read)
        .map(|(phrase, r)| match r {
            Some((primitives, why)) => HoldsTo { phrase: phrase.clone(), primitives, toward: json!("all"), state: "pending".into(), why },
            None => written(phrase),
        })
        .collect())
}

/// A phrase stored verbatim, not yet read into primitives.
pub fn written(phrase: &str) -> HoldsTo {
    HoldsTo { phrase: phrase.to_string(), primitives: vec![], toward: json!("all"), state: "written".into(), why: String::new() }
}

/// The follow-up turn when a reply couldn't be used.
pub fn retry_note(problem: &str) -> String {
    format!("That reply couldn't be used: {problem}. Answer again with only the JSON, using ids exactly as they appear in the list.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> CardView {
        crate::library::view_of(
            "x".into(),
            "chara_card_v2".into(),
            r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Maud","description":"A ferry pilot who never lies to a passenger.","first_mes":"Mind the gap, love."}}"#,
        )
        .unwrap()
    }

    #[test]
    fn catalog_leaves_out_bodiless_primitives() {
        let t = catalog_text();
        assert!(t.contains("- justice-seeking — "));
        for id in ["despair", "grief", "paranoia", "witnessed-recognition"] {
            assert!(!t.contains(&format!("- {id} — ")), "{id} offered");
        }
        assert_eq!(t.lines().filter(|l| l.starts_with("- ")).count(), 80);
    }

    #[test]
    fn prompts_carry_the_card() {
        let p = primaries_prompt(&card());
        assert!(p.contains("Name: Maud") && p.contains("never lies to a passenger") && p.contains("Mind the gap"));
        assert!(!p.contains("Personality:"), "empty fields are left out");
        assert!(readable(&card()));
    }

    #[test]
    fn extract_json_finds_the_payload() {
        let raw = "<think>maybe [1,2]</think>Sure! ```json\n[{\"primitive_id\": \"wrath\", \"weight\": 0.2}]\n``` hope that helps";
        assert_eq!(extract_json(raw).unwrap()[0]["primitive_id"], "wrath");
        assert_eq!(extract_json("Here: {\"a\": [1]} done").unwrap()["a"][0], 1);
        assert!(extract_json("no json [here").is_none());
    }

    #[test]
    fn primaries_are_checked_and_capped() {
        let raw = r#"{"primaries": [
            {"primitive_id": "Justice Seeking", "weight": 0.4, "rationale": "r", "manifestation": "m"},
            {"primitive_id": "honesty", "weight": 0.3},
            {"primitive_id": "grief", "weight": 0.2},
            {"primitive_id": "nurturing", "weight": "30%"},
            {"primitive_id": "justice-seeking", "weight": 0.1},
            {"primitive_id": "wrath", "weight": 0.9}
        ]}"#;
        let p = parse_primaries(raw).unwrap();
        let ids: Vec<&str> = p.picks.iter().map(|w| w.primitive_id.as_str()).collect();
        assert_eq!(ids, ["justice-seeking", "nurturing", "wrath"]);
        assert_eq!(p.picks[1].weight, 0.3);
        assert_eq!(p.picks[2].weight, 0.5, "clamped");
        assert_eq!(p.notes["justice-seeking"]["manifestation"], "m");
        assert_eq!(p.dropped.len(), 3);
        assert!(parse_primaries(r#"[{"primitive_id": "honesty", "weight": 1}]"#).unwrap_err().contains("honesty"));
    }

    #[test]
    fn shadows_skip_primaries() {
        let prim = [Weighted { primitive_id: "wrath".into(), weight: 1.0 }];
        let p = parse_shadows(
            r#"[{"primitive_id": "wrath", "weight": 0.2}, {"primitive_id": "pride", "weight": 0.1, "trigger_conditions": "when mocked"}]"#,
            &prim,
        )
        .unwrap();
        assert_eq!(p.picks, [Weighted { primitive_id: "pride".into(), weight: 0.1 }]);
        assert_eq!(p.notes["pride"]["trigger"], "when mocked");
    }

    #[test]
    fn holds_to_keeps_the_authors_words() {
        let phrases = vec!["lie to a passenger".to_string(), "betray the crew".to_string()];
        let h = parse_holds_to(
            r#"[{"line": 1, "primitives": [{"primitive_id": "truth-above-all", "weight": 3}, {"primitive_id": "nurturing", "weight": 2}], "why": "no honesty primitive"}]"#,
            &phrases,
        )
        .unwrap();
        assert_eq!(h[0].phrase, "lie to a passenger");
        assert_eq!(h[0].state, "pending");
        assert_eq!(h[0].primitives[0].weight, 0.6);
        assert_eq!(h[0].why, "no honesty primitive");
        assert_eq!(h[1].state, "written");
        assert!(h[1].primitives.is_empty());
    }
}
