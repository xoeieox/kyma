//! The card port (the lab note's ruling 5): what a character card says the
//! body has goes into the tracker, as close to the card's own words as the
//! parse allows. The card is authoritative about what the body has; the
//! scene's declaration decides what is shown. The card itself never changes.
//!
//! Two ways in, the first winning:
//! - the card's own list, `data.extensions.kyma.body` (`age`, and `parts`
//!   rows of `part`, `count`, `attrs`, `text`), which an author or a local
//!   model's reading writes;
//! - a plain scan of the card's description for the parts the loaded
//!   families name (label, id, `aka`), keeping the sentence verbatim.
//!
//! The card's details (D-189) add to either: a pack field that names a part
//! puts it on the body (its answer a count) or sets one of its attributes.
//!
//! Gated families are ported only where Kyma's settings allow them and the
//! body is an adult: a stated age of 18 or over (D-188), from the card's
//! own field or its words (`age_of`), or stated at the table. A part no pack declares comes in as family `card`,
//! gated: undeclared is never permission.

use serde::Deserialize;
use std::collections::BTreeMap;

use super::pack::{self, AttrDef, Family, PartDef};
use super::state::Part;

/// What the port found on a card.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub parts: Vec<Part>,
    /// The age the card states, if it states one plainly.
    pub age: Age,
    /// The act classes the card denies (T7): the character's consent limits,
    /// ported with the same authority as their body. Empty: no-limits
    /// authoring, and the engine says nothing about them.
    pub denies: Vec<String>,
}

pub use crate::engine::fields::{age_of, Age, ADULT_AGE};

/// One row of a card's own list (or of a local model's reading of the card).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Row {
    pub part: String,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub attrs: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Ext {
    #[serde(default)]
    parts: Vec<Row>,
    /// The act classes this card denies (T7): the same port authority as the
    /// body list, the card being authoritative for the character's limits
    /// exactly as it is for their body. Empty is no-limits authoring.
    #[serde(default)]
    denies: Vec<String>,
}

/// The family that holds parts no pack declares.
pub const CARD_FAMILY: &str = "card";

fn ext_of(card_json: &str) -> Option<Ext> {
    let v: serde_json::Value = serde_json::from_str(card_json).ok()?;
    let b = v.pointer("/data/extensions/kyma/body").or_else(|| v.pointer("/extensions/kyma/body"))?;
    serde_json::from_value(b.clone()).ok()
}

/// The families this body may draw from: ungated ones always; gated ones only
/// with Kyma's settings on and the body marked adult.
fn allowed(adult: bool, adult_ok: bool) -> Vec<&'static Family> {
    // A default family's parts are on every body already, never a card's own.
    pack::base().all_families().into_iter().filter(|f| !f.default && (f.tier.is_none() || (adult && adult_ok))).collect()
}

#[cfg(test)]
pub fn from_card(card_json: &str, text: &str, adult: bool, adult_ok: bool) -> Found {
    from_card_and_details(card_json, text, &crate::engine::fields::card_details(card_json), adult, adult_ok)
}

/// The port with the card's details (D-189): fields that name a part put it
/// on the body (the answer is a count, or yes) or set the part's attribute.
/// They add to the card's list or its scan; the scan doesn't repeat a part a
/// field already gave.
pub fn from_card_and_details(card_json: &str, text: &str, details: &[crate::engine::fields::Detail], adult: bool, adult_ok: bool) -> Found {
    let ext = ext_of(card_json).unwrap_or_default();
    // `adult` is the caller's: the table's stated age wins over the card's.
    let age = age_of(card_json, text);
    let mut parts = if !ext.parts.is_empty() { from_rows(&ext.parts, adult, adult_ok) } else { scan(text, adult, adult_ok) };
    let from_fields = from_rows(&detail_rows(details), adult, adult_ok);
    // A field's answer wins over what the list or the scan found for that part.
    parts.retain(|p| !from_fields.iter().any(|f| f.def == p.def));
    add(&mut parts, from_fields);
    companions(&mut parts, adult, adult_ok);
    Found { parts, age, denies: deny_set(ext.denies.iter().map(String::as_str)) }
}

/// The card's deny-set, as the engine reads it: canonicalized for the classes
/// the engine produces, slugified, deduplicated, and blank words dropped. A
/// card that denies nothing denies nothing — the engine says nothing about it
/// (no-limits authoring, Erah 2026-11-29).
///
/// A word naming a class the engine can enforce is stored in its canonical
/// spelling (`rules::consent_class_word`): `slugify` turns every separator
/// into `_`, so the card's `Non-Consent Touch` and the gate's
/// `non-consent-touch` would otherwise never meet and the `profile-block`
/// refusal could never fire. A word naming nothing the engine can enforce is
/// carried exactly as the card wrote it — the card stays authoritative.
pub fn deny_set<'a>(words: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let s = super::rules::consent_class_word(w);
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Details that name a part, as rows of the card's own list.
pub fn detail_rows(details: &[crate::engine::fields::Detail]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for d in details.iter().filter(|d| d.part.is_some() && !d.value.trim().is_empty()) {
        let part = d.part.clone().unwrap_or_default();
        let v = d.value.trim();
        let i = match rows.iter().position(|r| r.part == part) {
            Some(i) => i,
            None => {
                rows.push(Row { part: part.clone(), count: None, attrs: BTreeMap::new(), text: None });
                rows.len() - 1
            }
        };
        match &d.attr {
            Some(a) => {
                rows[i].attrs.insert(a.clone(), serde_json::Value::String(v.to_string()));
            }
            None => {
                let no = matches!(v.to_lowercase().as_str(), "no" | "none" | "0" | "false");
                if no {
                    rows.remove(i);
                    continue;
                }
                rows[i].count = v.parse().ok().or(rows[i].count);
            }
        }
        rows[i].text.get_or_insert_with(|| format!("{}: {}", d.label.trim(), v));
    }
    rows
}

fn find_def<'a>(fams: &[&'a Family], name: &str) -> Option<(&'a Family, &'a PartDef)> {
    let key = pack::slugify(name);
    let flat = |s: &str| pack::slugify(s);
    for f in fams {
        for d in &f.parts {
            if flat(&d.id) == key || flat(&d.label) == key || d.aka.iter().any(|a| flat(a) == key) {
                return Some((f, d));
            }
        }
    }
    None
}

/// The rows of a card's list (or a reading) as the body's parts.
pub fn from_rows(rows: &[Row], adult: bool, adult_ok: bool) -> Vec<Part> {
    let fams = allowed(adult, adult_ok);
    let mut out: Vec<Part> = Vec::new();
    for r in rows {
        let attrs: BTreeMap<String, String> = r
            .attrs
            .iter()
            .filter_map(|(k, v)| {
                let s = match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Null => return None,
                    x => x.to_string(),
                };
                (!s.trim().is_empty()).then(|| (pack::slugify(k), s))
            })
            .collect();
        if let Some((f, d)) = find_def(&fams, &r.part) {
            let attrs: BTreeMap<String, String> = attrs.into_iter().filter(|(k, _)| attr_applies(f, d, k)).collect();
            add(&mut out, instances(f, d, r.count, attrs, r.text.clone()));
            continue;
        }
        // A rig region past the standard pair: extra limbs, the whole limb from there down.
        let key = pack::slugify(&r.part);
        if let Some(root) = pack::base().regions.iter().find(|x| x.id == key && x.paired) {
            let pairs = r.count.unwrap_or(2).div_ceil(2);
            add(&mut out, extra_limbs(&root.id, pairs));
            continue;
        }
        // A family no pack declares is skipped in a gated game; with gated
        // tiers allowed, the card's own part comes in as family `card`, gated.
        if pack::base().has_region(&key) || pack::base().regions.iter().any(|x| x.id == key) || pack::default_part(&key).is_some() || key.is_empty() || !(adult && adult_ok) {
            continue;
        }
        let label = r.part.trim().replace('_', " ");
        let count = r.count.unwrap_or(1).max(1);
        for (i, id) in ids(&key, false, count).into_iter().enumerate() {
            let _ = i;
            add(
                &mut out,
                vec![Part { id, def: key.clone(), label: label.clone(), family: CARD_FAMILY.into(), tier: Some("undeclared".into()), class: None, gives: vec![], accepts: vec![], attrs: attrs.clone(), card: r.text.clone(), moves: false }],
            );
        }
    }
    out
}

/// Parts that come with an anatomy (`with`, Erah 10-23): put on a body that
/// has one of their anchors, taken off one that has none. Whatever reads a
/// card or edits a body's parts settles them last.
pub fn companions(parts: &mut Vec<Part>, adult: bool, adult_ok: bool) {
    let rig = pack::base();
    let def_of = |x: &Part| rig.family(&x.family).and_then(|f| f.parts.iter().find(|d| d.id == x.def));
    let defs: Vec<String> = parts.iter().map(|x| x.def.clone()).collect();
    parts.retain(|x| def_of(x).is_none_or(|d| d.with.is_empty() || d.with.iter().any(|w| defs.contains(w))));
    for f in allowed(adult, adult_ok) {
        for d in f.parts.iter().filter(|d| d.with.iter().any(|w| defs.contains(w))) {
            if !parts.iter().any(|x| x.def == d.id) {
                add(parts, instances(f, d, None, BTreeMap::new(), None));
            }
        }
    }
}

fn add(out: &mut Vec<Part>, more: Vec<Part>) {
    for p in more {
        if !out.iter().any(|x| x.id == p.id) {
            out.push(p);
        }
    }
}

fn attr_applies(f: &Family, d: &PartDef, key: &str) -> bool {
    f.attrs.iter().any(|a| a.id == key) && (d.attrs.is_empty() || d.attrs.iter().any(|a| a == key))
}

/// Instance ids: the standard pair keeps `_l` / `_r`; past it, `_l2` / `_r2`
/// and on; unpaired extras are `_2`, `_3`.
pub fn ids(def: &str, paired: bool, count: u32) -> Vec<String> {
    let mut out = Vec::new();
    if paired {
        for i in 0..count.max(1) {
            let side = if i.is_multiple_of(2) { "l" } else { "r" };
            let n = i / 2 + 1;
            out.push(if n == 1 { format!("{def}_{side}") } else { format!("{def}_{side}{n}") });
        }
    } else {
        for n in 1..=count.max(1) {
            out.push(if n == 1 { def.to_string() } else { format!("{def}_{n}") });
        }
    }
    out
}

fn instances(f: &Family, d: &PartDef, count: Option<u32>, attrs: BTreeMap<String, String>, text: Option<String>) -> Vec<Part> {
    let count = count.unwrap_or(if d.paired { 2 } else { 1 });
    ids(&d.id, d.paired, count)
        .into_iter()
        .map(|id| Part {
            id,
            def: d.id.clone(),
            label: d.label.clone(),
            family: f.id.clone(),
            tier: f.tier.clone(),
            class: d.class.clone(),
            gives: d.gives.clone(),
            accepts: d.accepts.clone(),
            attrs: attrs.clone(),
            card: text.clone(),
            moves: false,
        })
        .collect()
}

/// Extra limbs (four arms, a second pair of legs): the rig from `root` down,
/// again for each pair past the standard one, acting as the limb it copies.
pub fn extra_limbs(root: &str, pairs: u32) -> Vec<Part> {
    let rig = pack::base();
    let mut chain = vec![root.to_string()];
    let mut i = 0;
    while i < chain.len() {
        let at = chain[i].clone();
        for r in rig.regions.iter().filter(|r| r.paired && r.parent == at) {
            chain.push(r.id.clone());
        }
        i += 1;
    }
    let mut out = Vec::new();
    for n in 2..=pairs.max(1) {
        for r in &chain {
            for side in ["l", "r"] {
                let id = format!("{r}_{side}{n}");
                let class = super::rules::limb_class(&format!("{r}_{side}"));
                out.push(Part {
                    id,
                    def: r.clone(),
                    label: r.replace('_', " "),
                    family: "rig".into(),
                    tier: None,
                    class: (class != "other").then(|| class.to_string()),
                    gives: vec![],
                    accepts: vec![],
                    attrs: BTreeMap::new(),
                    card: None,
                    moves: false,
                });
            }
        }
    }
    out
}

const NUMBERS: [(&str, u32); 9] = [("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8), ("pair", 2)];

fn number(word: &str) -> Option<u32> {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    w.parse().ok().or_else(|| NUMBERS.iter().find(|(n, _)| *n == w).map(|(_, v)| *v))
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-').filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

/// Where a name (one or more words) appears among a sentence's words, plural or not.
fn find_in(ws: &[String], name: &str) -> Option<usize> {
    let n = words(&name.replace('_', " "));
    if n.is_empty() || n.len() > ws.len() {
        return None;
    }
    (0..=ws.len() - n.len()).find(|&i| {
        n.iter().enumerate().all(|(k, w)| {
            let x = &ws[i + k];
            let last = k == n.len() - 1;
            x == w || (last && (x == &format!("{w}s") || x == &format!("{w}es")))
        })
    })
}

fn attr_in(a: &AttrDef, sentence: &str) -> Option<String> {
    let ws = words(sentence);
    match a.kind.as_str() {
        "number" => {
            let unit = a.unit.as_deref().map(str::to_lowercase);
            for (i, w) in ws.iter().enumerate() {
                let (num, rest) = w.split_at(w.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(w.len()));
                if num.is_empty() || num.parse::<f32>().is_err() {
                    continue;
                }
                match &unit {
                    Some(u) if rest == u || ws.get(i + 1) == Some(u) => return Some(num.to_string()),
                    None if find_in(&ws, &a.label).is_some() => return Some(num.to_string()),
                    _ => {}
                }
            }
            None
        }
        "word" => a.values.iter().find(|v| find_in(&ws, v).is_some()).cloned(),
        "flag" => find_in(&ws, &a.label).map(|_| "yes".to_string()),
        _ => None,
    }
}

/// The plain scan: each sentence that names a part gives that part, the
/// count in front of it, the attributes it states, and itself, verbatim.
pub fn scan(text: &str, adult: bool, adult_ok: bool) -> Vec<Part> {
    let fams = allowed(adult, adult_ok);
    let mut out: Vec<Part> = Vec::new();
    for sentence in text.split_inclusive(['.', '!', '?', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
        let ws = words(sentence);
        for f in &fams {
            for d in &f.parts {
                let names = std::iter::once(d.label.as_str()).chain(std::iter::once(d.id.as_str())).chain(d.aka.iter().map(String::as_str));
                let Some(at) = names.filter_map(|n| find_in(&ws, n)).min() else { continue };
                if out.iter().any(|x| x.def == d.id && x.family == f.id) {
                    continue;
                }
                let count = (1..=2).filter_map(|k| at.checked_sub(k).and_then(|i| number(&ws[i]))).next();
                let attrs: BTreeMap<String, String> = f.attrs.iter().filter(|a| attr_applies(f, d, &a.id)).filter_map(|a| attr_in(a, sentence).map(|v| (a.id.clone(), v))).collect();
                add(&mut out, instances(f, d, count, attrs, Some(sentence.to_string())));
            }
        }
    }
    out
}

/// Pieces a card says the character wears (WO13): in each sentence that says
/// wearing or dressing, the pack's clothes and jewellery it names, innermost
/// layer first, so they go on in order. "She wears a long grey wool coat, tall
/// black boots, and fingerless gloves." gives coat, boots and gloves. A longer
/// name wins over the one inside it (mail shirt, not also shirt); a gated
/// item is never seeded.
pub fn worn_in(text: &str) -> Vec<String> {
    const WEAR: [&str; 7] = ["wear", "wears", "wearing", "wore", "dressed", "clad", "dons"];
    const EXTRA: [&str; 6] = ["belt", "ring", "bracelet", "necklace", "earrings", "anklet"];
    let pack = pack::base();
    let mut wearable: Vec<&pack::Item> = pack.items.iter().filter(|i| i.family.is_none() && (i.layer.is_some() || EXTRA.contains(&i.slug.as_str()))).collect();
    wearable.sort_by_key(|i| std::cmp::Reverse(words(&i.label).len()));
    let mut out: Vec<(u8, String)> = Vec::new();
    for sentence in text.split_inclusive(['.', '!', '?', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
        let ws = words(sentence);
        let Some(from) = ws.iter().position(|w| WEAR.contains(&w.as_str())) else { continue };
        let ws = &ws[from..];
        let mut used: Vec<usize> = Vec::new();
        for it in &wearable {
            let Some(at) = find_in(ws, &it.label) else { continue };
            let span = at..at + words(&it.label).len();
            if span.clone().any(|k| used.contains(&k)) || out.iter().any(|(_, s)| *s == it.slug) {
                continue;
            }
            used.extend(span);
            out.push((it.layer.unwrap_or(0), it.slug.clone()));
        }
    }
    out.sort_by_key(|(l, _)| *l);
    out.into_iter().map(|(_, s)| s).collect()
}

/// The prompt for a local model to read a card into rows (when the plain scan
/// isn't enough): the catalog it may use, and the card. Built from pack data,
/// so the families' words are the pack's, never the engine's. Not wired to a
/// lane yet: which model reads cards is the host's (and Erah's) call.
#[allow(dead_code)]
pub fn reading_prompt(card_text: &str, adult: bool, adult_ok: bool) -> String {
    let mut catalog = String::new();
    for f in allowed(adult, adult_ok) {
        catalog.push_str(&format!("{} ({}):\n", f.label, f.id));
        for d in &f.parts {
            catalog.push_str(&format!("- {}{}{}\n", d.id, if d.paired { " (paired)" } else { "" }, if d.aka.is_empty() { String::new() } else { format!(", also called {}", d.aka.join(", ")) }));
        }
        for a in &f.attrs {
            let how = match a.kind.as_str() {
                "number" => format!("a number{}", a.unit.as_deref().map(|u| format!(" in {u}")).unwrap_or_default()),
                "word" => format!("one of {}", a.values.join(", ")),
                _ => "yes when stated".to_string(),
            };
            catalog.push_str(&format!("  attribute {}: {how}\n", a.id));
        }
    }
    format!(
        "These are the body parts Kyma tracks:\n{catalog}\nThis is a character card:\n\"{card_text}\"\n\nList the parts this card says the character has, from the list above only, as JSON: {{\"parts\": [{{\"part\": id, \"count\": n, \"attrs\": {{id: value}}, \"text\": the card's own sentence about it, copied exactly}}]}}. Leave out anything the card doesn't state; blank attributes stay out. Answer with the JSON only."
    )
}

/// A local model's answer to `reading_prompt`, as rows (anything unreadable is dropped).
#[allow(dead_code)]
pub fn read_reply(reply: &str) -> Vec<Row> {
    let start = reply.find('{');
    let end = reply.rfind('}');
    let (Some(a), Some(b)) = (start, end) else { return vec![] };
    serde_json::from_str::<Ext>(&reply[a..=b]).map(|e| e.parts).unwrap_or_default()
}
