//! A character's details (Erah 10-21, D-189): the fields a card fills in
//! beside its description, in three layers.
//!
//! - **Canonical** fields every character has (`canonical`): age, which a
//!   card must state (D-188), and optional species, gender, pronouns, height,
//!   weight and build.
//! - **Pack** fields: a pack declares the fields its mechanics read, each
//!   label verbatim, and Create shows them only while the pack is loaded. A
//!   field in a gated family is `gated`: it needs gated content on and a
//!   stated age of 18 or over, and it reaches a prompt only where the scene
//!   declares its family.
//! - **Your own** fields, any label, kept as written.
//!
//! Answers are the person's words, verbatim. A mechanic reads a field by its
//! id and falls back to reading the card's text, the way age does. Kyma keeps
//! them in `character_detail`; export writes them under
//! `data.extensions.kyma.details`, so other engines reading the same card
//! can find them.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub const SCHEMA_V29: &str = r#"
CREATE TABLE IF NOT EXISTS character_detail (
    character_id TEXT PRIMARY KEY,
    details TEXT NOT NULL DEFAULT '[]'
);
PRAGMA user_version = 29;
"#;

/// The adult line (D-188): a stated age of 18 or over.
pub const ADULT_AGE: u32 = 18;

/// The parts a card's answers say its body has: each field that puts a part
/// on the body (a part, no attribute) answered with anything but none.
pub fn parts_present(defs: &[FieldDef], details: &[Detail]) -> Vec<String> {
    let none = |v: &str| matches!(v.trim().to_lowercase().as_str(), "" | "0" | "no" | "none" | "absent");
    defs.iter()
        .filter(|f| f.attr.is_none())
        .filter_map(|f| f.part.as_ref().filter(|_| details.iter().any(|d| d.id == f.id && !none(&d.value))))
        .cloned()
        .collect()
}

/// Whether a field applies to a body with these parts: one about a part (its
/// attribute, or `requires`) only where the part is there. A character without
/// the anatomy doesn't see its fields; answers already given are kept.
pub fn applies(f: &FieldDef, present: &[String]) -> bool {
    let has = |p: &String| present.contains(p);
    (f.attr.is_none() || f.part.as_ref().is_none_or(has)) && (f.requires.is_empty() || f.requires.iter().any(has))
}

/// The canonical Age field's id.
pub const AGE: &str = "age";

/// One field a card can fill in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldDef {
    pub id: String,
    /// Shown verbatim; the answer goes beside it.
    pub label: String,
    /// `number`, `word` (one of `values`, or free) or `text`.
    pub kind: String,
    pub unit: Option<String>,
    pub values: Vec<String>,
    pub help: Option<String>,
    pub required: bool,
    /// The family the field belongs to (a pack's), if any.
    pub family: Option<String>,
    /// Set from the family's tier when the pack is loaded, never by the pack.
    #[serde(skip_deserializing)]
    pub gated: bool,
    /// A body part the answer puts on the body (a count, or yes), and the
    /// part's attribute the answer sets, if any.
    pub part: Option<String>,
    pub attr: Option<String>,
    /// Parts the field is about (Lab follow-up item 7): it shows only on a
    /// card that has one of them. A field setting a part's attribute needs
    /// that part without saying so.
    pub requires: Vec<String>,
    /// Where the field comes from: `kyma`, a pack's name, or `own`.
    #[serde(skip_deserializing)]
    pub source: String,
}

/// One answered field, as the card keeps it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    pub id: String,
    pub label: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attr: Option<String>,
}

fn def(id: &str, label: &str, kind: &str, unit: Option<&str>, help: &str) -> FieldDef {
    FieldDef {
        id: id.into(),
        label: label.into(),
        kind: kind.into(),
        unit: unit.map(str::to_string),
        help: (!help.is_empty()).then(|| help.to_string()),
        required: id == AGE,
        source: "kyma".into(),
        ..Default::default()
    }
}

/// The fields every character has.
pub fn canonical() -> Vec<FieldDef> {
    vec![
        def(AGE, "Age", "number", Some("years"), "Required. Adult means 18 or over."),
        def("species", "Species", "word", None, ""),
        def("gender", "Gender", "word", None, ""),
        def("pronouns", "Pronouns", "word", None, ""),
        def("height", "Height", "text", None, "As you'd say it: 180 cm, 5'11\"."),
        def("weight", "Weight", "text", None, ""),
        def("build", "Build", "word", None, ""),
    ]
}

/// An id for a field you name yourself.
pub fn own_id(label: &str) -> String {
    let slug: String = label.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let slug = slug.split('_').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("_");
    format!("own.{slug}")
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// A character version's details: Kyma's record, else what the card itself
/// carries (a card made by another Kyma, or a Kyma-like engine).
pub fn details_of(conn: &Connection, character_id: &str) -> Vec<Detail> {
    let kept: Option<String> = conn
        .query_row("SELECT details FROM character_detail WHERE character_id = ?1", params![character_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    if let Some(d) = kept.and_then(|t| serde_json::from_str(&t).ok()) {
        return d;
    }
    let json: Option<String> = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![character_id], |r| r.get(0)).optional().ok().flatten();
    json.map(|j| card_details(&j)).unwrap_or_default()
}

/// The details a card's JSON carries (`extensions.kyma.details`).
pub fn card_details(card_json: &str) -> Vec<Detail> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(card_json) else { return vec![] };
    ["/data/extensions/kyma/details", "/extensions/kyma/details"]
        .iter()
        .find_map(|p| v.pointer(p).and_then(|d| serde_json::from_value::<Vec<Detail>>(d.clone()).ok()))
        .unwrap_or_default()
}

/// Keep a version's details (blank answers dropped).
pub fn set_details(conn: &Connection, character_id: &str, details: &[Detail]) -> Result<(), String> {
    let kept: Vec<&Detail> = details.iter().filter(|d| !d.value.trim().is_empty()).collect();
    conn.execute(
        "INSERT INTO character_detail (character_id, details) VALUES (?1, ?2)
         ON CONFLICT(character_id) DO UPDATE SET details = excluded.details",
        params![character_id, serde_json::to_string(&kept).map_err(err)?],
    )
    .map(|_| ())
    .map_err(err)
}

/// The age an Age detail states, if the card answered one. "30", "30 years"
/// and "about 30" read as 30; an answer with no number ("ageless") is no age,
/// with a note saying what it says.
pub fn age_in_details(details: &[Detail]) -> Option<Age> {
    let d = details.iter().find(|d| d.id == AGE && !d.value.trim().is_empty())?;
    let nums: Vec<u32> = d.value.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty() && s.len() <= 4).filter_map(|s| s.parse().ok()).collect();
    Some(match nums.as_slice() {
        [y] => Age { years: Some(*y), note: None },
        _ => Age { years: None, note: Some(format!("the card's Age says \u{201c}{}\u{201d}", d.value.trim())) },
    })
}

/// The age a character version states: its Age detail, else its card.
pub fn character_age(conn: &Connection, character_id: &str) -> Age {
    if let Some(a) = age_in_details(&details_of(conn, character_id)) {
        return a;
    }
    let json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![character_id], |r| r.get(0)).optional().ok().flatten().unwrap_or_default();
    let text = crate::chat::card(conn, character_id).ok().flatten().map(|c| format!("{}\n{}", c.description, c.personality)).unwrap_or_default();
    age_of(&json, &text)
}

/// The details line in a character's prompt: the ungated ones, verbatim.
/// Gated details reach a prompt only through the mod that gates their family.
pub fn prompt_line(details: &[Detail]) -> String {
    let shown: Vec<String> = details.iter().filter(|d| !d.gated && !d.value.trim().is_empty()).map(|d| format!("{}: {}", d.label.trim(), d.value.trim())).collect();
    shown.join("; ")
}

/// What a card says about age: one age, or none (not stated, or stated two ways).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Age {
    pub years: Option<u32>,
    /// Why there is none: "not stated", or the ages that disagree.
    pub note: Option<String>,
}

fn years(v: &serde_json::Value) -> Option<u32> {
    match v {
        serde_json::Value::Number(n) => n.as_u64().map(|x| x as u32),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// The age a card states. The card's own fields win: its Age detail
/// (`extensions.kyma.details`), then `extensions.kyma.age` (or `.body.age`). Else the words: a labelled age ("Age: 24",
/// `Age("24")`, "age 24") counts; "24 years old" counts only when it is the
/// only age the card mentions, since a card also describes other people.
/// Ages that disagree give none, so nothing is assumed.
pub fn age_of(card_json: &str, text: &str) -> Age {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(card_json) {
        for p in ["/data/extensions/kyma/details", "/extensions/kyma/details"] {
            let list: Vec<Detail> = v.pointer(p).and_then(|d| serde_json::from_value(d.clone()).ok()).unwrap_or_default();
            if let Some(a) = age_in_details(&list) {
                return a;
            }
        }
        for p in ["/data/extensions/kyma/body/age", "/data/extensions/kyma/age", "/extensions/kyma/body/age", "/extensions/kyma/age"] {
            if let Some(y) = v.pointer(p).and_then(years) {
                return Age { years: Some(y), note: None };
            }
        }
    }
    let (labelled, loose) = ages_in(text);
    let pick = |xs: &[u32]| -> Age {
        let mut d: Vec<u32> = xs.to_vec();
        d.sort();
        d.dedup();
        match d.as_slice() {
            [one] => Age { years: Some(*one), note: None },
            [] => Age { years: None, note: Some("not stated".into()) },
            many => Age { years: None, note: Some(format!("the card states more than one age ({})", many.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "))) },
        }
    };
    if !labelled.is_empty() {
        let a = pick(&labelled);
        // A labelled adult age with an under-18 age elsewhere: say so, assume nothing.
        if let (Some(y), Some(young)) = (a.years, loose.iter().find(|x| **x < ADULT_AGE)) {
            if y >= ADULT_AGE {
                return Age { years: None, note: Some(format!("the card states {y} and also {young}")) };
            }
        }
        return a;
    }
    pick(&loose)
}

/// An age stated as a decade of someone's life (read from play, never to fill a card's Age): "in her 40s", "mid-thirties",
/// "late 50s". Only a person's own life counts ("the 80s" is not an age), only
/// 20 and over (nothing here can read as under 18), and only when the text
/// gives exactly one. Early/plain reads as the decade, mid +5, late +8.
pub fn decade_age(text: &str) -> Option<u32> {
    const WORDS: [(&str, u32); 8] = [("twenties", 20), ("thirties", 30), ("forties", 40), ("fifties", 50), ("sixties", 60), ("seventies", 70), ("eighties", 80), ("nineties", 90)];
    let t = text.to_lowercase().replace('-', " ");
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<u32> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let base = WORDS.iter().find(|(n, _)| n == w).map(|(_, y)| *y).or_else(|| {
            let n = w.strip_suffix('s')?;
            (n.len() == 2 && n.ends_with('0')).then(|| n.parse::<u32>().ok()).flatten().filter(|y| (20..=90).contains(y))
        });
        let Some(base) = base else { continue };
        let prev = |k: usize| i.checked_sub(k).map(|j| words[j]);
        let qualifier = matches!(prev(1), Some("early" | "mid" | "late"));
        let shift = match prev(1) {
            Some("mid") => 5,
            Some("late") => 8,
            _ => 0,
        };
        let possessive = matches!(prev(1), Some("her" | "his" | "their")) || (qualifier && matches!(prev(2), Some("her" | "his" | "their")));
        // "the 80s", "the early 80s" are a decade of history; "mid-20s" and "in her 40s" are a life.
        let history = prev(1) == Some("the") || (qualifier && prev(2) == Some("the"));
        if !history && (possessive || qualifier) {
            found.push(base + shift);
        }
    }
    found.dedup();
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// The age a short statement gives: a decade ("mid-20s"), one number, or a
/// range ("20 to 25", "20-25"), whose lower end counts, since a range is adult
/// only if all of it is.
pub fn stated_age(text: &str) -> Option<u32> {
    if let Some(y) = decade_age(text) {
        return Some(y);
    }
    let nums: Vec<u32> = text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty() && s.len() <= 3).filter_map(|s| s.parse().ok()).collect();
    match nums.as_slice() {
        [y] if *y <= 150 => Some(*y),
        [a, b] if a < b && *b <= 150 => Some(*a),
        _ => None,
    }
}

/// Labelled ages and loose "N years old" ages in a text.
fn ages_in(text: &str) -> (Vec<u32>, Vec<u32>) {
    let t = text.to_lowercase();
    let b = t.as_bytes();
    let mut labelled = Vec::new();
    let mut loose = Vec::new();
    let num_at = |mut i: usize| -> Option<(u32, usize)> {
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        (i > start && i - start <= 4).then(|| (t[start..i].parse().ok(), i)).and_then(|(n, e)| n.map(|n| (n, e)))
    };
    // "age" as a word, then up to a few separators, then a number.
    let mut i = 0;
    while let Some(k) = t[i..].find("age") {
        let at = i + k;
        i = at + 3;
        let before_ok = at == 0 || !b[at - 1].is_ascii_alphanumeric();
        if !before_ok {
            continue;
        }
        let mut j = at + 3;
        let mut seps = 0;
        while j < b.len() && seps < 4 && matches!(b[j], b' ' | b':' | b'=' | b'(' | b'"' | b'\'' | b'[' | b'-' | b'\t') {
            j += 1;
            seps += 1;
        }
        if let Some((n, _)) = num_at(j) {
            labelled.push(n);
        }
    }
    // "24 years old", "24-year-old", "24 yo".
    let mut j = 0;
    while j < b.len() {
        if b[j].is_ascii_digit() && (j == 0 || !b[j - 1].is_ascii_alphanumeric()) {
            if let Some((n, e)) = num_at(j) {
                let rest = t[e..].trim_start_matches([' ', '-']);
                if rest.starts_with("years old") || rest.starts_with("year old") || rest.starts_with("year-old") || rest.starts_with("years-old") || rest.starts_with("yo ") || rest == "yo" || rest.starts_with("y/o") {
                    loose.push(n);
                }
                j = e;
                continue;
            }
        }
        j += 1;
    }
    (labelled, loose)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(id: &str, label: &str, value: &str) -> Detail {
        Detail { id: id.into(), label: label.into(), value: value.into(), ..Default::default() }
    }

    #[test]
    fn age_is_read_from_the_details_first() {
        assert_eq!(age_in_details(&[d("age", "Age", "30 years")]).unwrap().years, Some(30));
        assert_eq!(age_in_details(&[d("age", "Age", "about 41")]).unwrap().years, Some(41));
        let a = age_in_details(&[d("age", "Age", "ageless")]).unwrap();
        assert!(a.years.is_none() && a.note.unwrap().contains("ageless"));
        assert!(age_in_details(&[d("height", "Height", "180 cm")]).is_none(), "no Age detail, nothing said");
        let card = r#"{"data":{"extensions":{"kyma":{"details":[{"id":"age","label":"Age","value":"44"}],"age":"20"}}}}"#;
        assert_eq!(age_of(card, "Age: 9").years, Some(44), "the card's Age detail wins over its other fields and its words");
        assert_eq!(card_details(card).len(), 1);
    }

    #[test]
    fn a_decade_of_life_is_an_age_but_only_when_it_is_one_and_the_persons_own() {
        assert_eq!(decade_age("A woman in her 40s with a scar"), Some(40));
        assert_eq!(decade_age("he is in his mid-fifties"), Some(55));
        assert_eq!(decade_age("late thirties, tired"), Some(38));
        assert_eq!(decade_age("She grew up in the 80s"), None, "a decade of history is no age");
        assert_eq!(decade_age("in her 20s, her mother in her 50s"), None, "two ages, assume nothing");
        assert_eq!(decade_age("a teen in her 10s"), None, "nothing under 20 is read loosely");
        assert_eq!(decade_age("no age here"), None);
        assert_eq!(decade_age("she loves seventies rock"), None, "a bare decade is not an age");
    }

    #[test]
    fn details_keep_the_words_and_the_prompt_leaves_gated_ones_out() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_V29).unwrap();
        conn.execute_batch("CREATE TABLE character (id TEXT, card_json TEXT);").unwrap();
        let mut g = d("fam_x.field_a", "Field A", "value a");
        g.gated = true;
        g.family = Some("fam_x".into());
        set_details(&conn, "kit", &[d("age", "Age", "30"), d("height", "Height", "5'11\""), d(&own_id("Favourite tea!"), "Favourite tea!", "smoky"), d("build", "Build", "  "), g]).unwrap();
        let back = details_of(&conn, "kit");
        assert_eq!(back.len(), 4, "the blank answer is dropped");
        assert_eq!(back[2].id, "own.favourite_tea");
        assert_eq!(prompt_line(&back), "Age: 30; Height: 5'11\"; Favourite tea!: smoky");
        assert!(canonical().iter().filter(|f| f.required).map(|f| f.id.as_str()).eq(["age"]), "only age is required");
    }
}
