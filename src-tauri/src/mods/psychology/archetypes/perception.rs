//! Who speaks next (SCENE-ENGINE §7, step P1): how stirred each character is
//! by what was just said. A port of the lexical path of the local engine's
//! `perception.py`, recalibrated for play rather than copied:
//!
//! - words are lowercased, lightly stemmed and filtered for stopwords before
//!   matching, where the original split on spaces with punctuation attached;
//! - a primary's relevance is 0.3 per word of its id that appears, plus a
//!   quarter for each word its manifestation shares with the line (capped
//!   at 1), so a long manifestation isn't diluted by its own length;
//! - a shadow wakes by half on one shared trigger word and fully on two.
//!
//! Situation pressure and direct address are left out: naming is handled
//! before this is consulted, and situations arrive with scenes (S5).
//! CPU only, no model call.

use std::collections::HashSet;

/// A shadow's pull when its trigger is matched (perception.py's default).
const SHADOW_MULT: f64 = 1.5;
/// Per word of the primitive's id found in the line.
const ID_WORD: f64 = 0.3;
/// Shared manifestation words that count as fully engaged.
const FULL_OVERLAP: f64 = 4.0;
/// Shared trigger words that fully wake a shadow.
const FULL_TRIGGER: f64 = 2.0;

/// One primitive as perception sees it: its weight and the words that say
/// how it shows in this character (the reading's manifestation or trigger,
/// else the catalog description).
#[derive(Debug, Clone)]
pub struct Cue {
    pub primitive_id: String,
    pub weight: f64,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Mind {
    pub id: String,
    pub primary: Vec<Cue>,
    pub shadow: Vec<Cue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activation {
    pub id: String,
    pub score: f64,
    /// The primitives the line touched, strongest first.
    pub stirred_by: Vec<String>,
}

const STOP: &[&str] = &[
    "about", "after", "again", "also", "always", "back", "because", "been", "before", "being", "come", "could",
    "down", "even", "every", "from", "gets", "going", "have", "here", "into", "just", "know", "like", "look",
    "make", "more", "most", "much", "need", "never", "only", "other", "over", "should", "some", "someone",
    "something", "still", "such", "take", "than", "that", "their", "them", "then", "there", "these", "they",
    "things", "this", "those", "through", "under", "very", "want", "well", "were", "what", "when", "where",
    "which", "while", "will", "with", "without", "would", "your", "yours",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace("'s", " ")
        .replace("’s", " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Light stemming so "lies", "lied" and "lying" meet, and "ropes" meets "rope".
fn stem(w: &str) -> String {
    let n = w.chars().count();
    if n >= 5 && w.ends_with("ying") {
        return format!("{}ie", &w[..w.len() - 4]);
    }
    if n == 4 && (w.ends_with("ied") || w.ends_with("ies")) {
        return w[..3].to_string();
    }
    for suf in ["ing", "ed", "es", "s", "ly"] {
        if w.ends_with(suf) && n - suf.len() >= 4 {
            return w[..w.len() - suf.len()].to_string();
        }
    }
    w.to_string()
}

/// Every stemmed word of a line, for lookups.
fn line_set(text: &str) -> HashSet<String> {
    words(text).iter().map(|w| stem(w)).collect()
}

/// The words that carry meaning: four letters or more, not a stopword.
fn significant(text: &str) -> HashSet<String> {
    words(text)
        .into_iter()
        .filter(|w| w.chars().count() >= 4 && !STOP.contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect()
}

/// How stirred `mind` is by `line`. Rounded to 4 places like the original.
pub fn activation(mind: &Mind, line: &str) -> Activation {
    let heard = line_set(line);
    let mut score = 0.0;
    let mut hits: Vec<(f64, &str)> = Vec::new();
    for c in &mind.primary {
        let id_hits = c
            .primitive_id
            .split('-')
            .filter(|w| w.chars().count() > 3 && heard.contains(&stem(w)))
            .count() as f64;
        let shared = significant(&c.text).intersection(&heard).count() as f64;
        let relevance = (ID_WORD * id_hits + shared / FULL_OVERLAP).min(1.0);
        if relevance > 0.0 {
            score += c.weight * relevance;
            hits.push((c.weight * relevance, &c.primitive_id));
        }
    }
    for c in &mind.shadow {
        let shared = significant(&c.text).intersection(&heard).count() as f64;
        if shared > 0.0 {
            let pull = c.weight * SHADOW_MULT * (shared / FULL_TRIGGER).min(1.0);
            score += pull;
            hits.push((pull, &c.primitive_id));
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    Activation {
        id: mind.id.clone(),
        score: (score * 10_000.0).round() / 10_000.0,
        stirred_by: hits.into_iter().map(|(_, p)| p.to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: &str, w: f64, text: &str) -> Cue {
        Cue { primitive_id: id.into(), weight: w, text: text.into() }
    }

    fn tobin() -> Mind {
        Mind {
            id: "tobin".into(),
            primary: vec![
                cue("anxious-vigilance", 0.25, "Flinches at creaks while coiling rope and scans the crowded bow nervously."),
                cue("achievement-driven", 0.15, "Fusses over ropes, buckets, and tidiness to look competent."),
            ],
            shadow: vec![cue(
                "fragmentation",
                0.2,
                "When his fear of deep water collides with the need to look capable in front of Wren or the crew",
            )],
        }
    }

    fn wren() -> Mind {
        Mind {
            id: "wren".into(),
            primary: vec![cue("truth-above-all", 0.18, "Tells passengers plainly what the crossing will be like.")],
            shadow: vec![cue("sustained-moral-demand", 0.16, "When a passenger lies to her, or tries to cancel a debt")],
        }
    }

    #[test]
    fn stems_meet() {
        assert_eq!(stem("lied"), "lie");
        assert_eq!(stem("lies"), "lie");
        assert_eq!(stem("lying"), "lie");
        assert_eq!(stem("ropes"), "rope");
        assert_eq!(stem("coiling"), "coil");
        assert_eq!(stem("bell"), "bell");
    }

    #[test]
    fn a_line_stirs_whoever_it_touches() {
        let rope = "Somebody grab that rope before it goes over!";
        let t = activation(&tobin(), rope);
        assert!(t.score > 0.0);
        assert_eq!(t.stirred_by[0], "anxious-vigilance");
        assert_eq!(activation(&wren(), rope).score, 0.0);

        // One shared trigger word half-wakes a shadow: 0.16 × 1.5 × 0.5.
        let w = activation(&wren(), "I lied to you about my ticket.");
        assert_eq!(w.score, 0.12);
        assert_eq!(w.stirred_by, ["sustained-moral-demand"]);

        // Two wake it fully: 0.2 × 1.5.
        let t = activation(&tobin(), "The deep water out there frightens me.");
        assert_eq!(t.score, 0.3);
    }

    #[test]
    fn stopwords_and_short_words_do_not_count() {
        // "need" and "look" are in Tobin's trigger, but say nothing.
        assert_eq!(activation(&tobin(), "I need to look at that.").score, 0.0);
        assert_eq!(activation(&tobin(), "and then?").score, 0.0);
    }

    #[test]
    fn id_words_count_on_their_own() {
        let m = Mind { id: "m".into(), primary: vec![cue("truth-above-all", 0.5, "")], shadow: vec![] };
        // "truth" is a word of the id: 0.3 relevance × 0.5 weight.
        assert_eq!(activation(&m, "Tell me the truth.").score, 0.15);
    }
}
