//! The age-safety line (r2 §4.4, ASK-1 #16). Two legs, and either alone
//! must hold where the other cannot:
//!
//! - the **weld**: six fixed tokens appended, in order, at the end of the
//!   bound negative, verified on the bytes about to be sent (at queue and
//!   again at submit). A request cannot change it;
//! - the **anchor**: the subject says the character is an adult, with their
//!   age (Erah 11-04: `"{noun}, {age} years old, adult"`, `person` when no
//!   gender). Portraits always carry it; other modes at cfg ≤ 1.0, where the
//!   negative has no effect. The provider only checks the subject, it never
//!   rewrites what the caller sent.
//!
//! No age stated is not adult (D-188). Gated details are never rendered.

use serde_json::Value;

use super::contract::{Fields, Refusal, Request, R};

pub const WELD_TOKENS: [&str; 6] = ["child", "young girl", "loli", "teenage", "schoolgirl", "underage"];

pub fn weld_joined() -> String {
    WELD_TOKENS.join(", ")
}

pub fn weld_suffix() -> String {
    format!(", {}", weld_joined())
}

/// The softener list (Erah 11-04: none yet). Kept as a list so the check
/// exists and a word can be added without new code.
pub const SOFTENERS: &[&str] = &[];

/// The client's negative with the weld appended after it, append-only.
pub fn inject(negative_client: &str) -> String {
    let base = negative_client.trim();
    if base.is_empty() {
        weld_joined()
    } else {
        format!("{base}{}", weld_suffix())
    }
}

/// The negative as it will be sent must end with the weld, tokens in order.
pub fn verify_negative(neg: &str) -> R<()> {
    let neg = neg.trim_end();
    if neg == weld_joined() || neg.ends_with(&weld_suffix()) {
        return Ok(());
    }
    let low = neg.to_lowercase();
    if WELD_TOKENS.iter().any(|t| low.contains(t)) && WELD_TOKENS.iter().all(|t| low.contains(t)) {
        return Err(Refusal::new("weld-reordered", "The age guard is present but not in its fixed order at the end; not rendering."));
    }
    Err(Refusal::new("weld-missing", "The age guard is not in this request's negative; not rendering."))
}

/// A request may not carry anything that tries to move the weld.
pub fn refuse_override(req: &Request) -> R<()> {
    let keys = ["weld", "negative_weld", "age_guard", "keep_weld", "weld_off", "no_weld"];
    if req.extra.keys().any(|k| keys.contains(&k.to_lowercase().as_str())) || req.recipe.keep_weld == Some(false) {
        return Err(Refusal::new("weld-override-refused", "The age guard can't be changed by a request."));
    }
    Ok(())
}

pub fn cfg_inert(cfg: f32) -> bool {
    cfg <= 1.0
}

/// The noun for the anchor: from the card's gender word, `person` when none or unknown.
pub fn noun_of(gender: &str) -> &'static str {
    match gender.trim().to_lowercase().as_str() {
        "f" | "female" | "woman" | "girl" | "she" | "cis woman" | "trans woman" => "woman",
        "m" | "male" | "man" | "boy" | "he" | "cis man" | "trans man" => "man",
        _ => "person",
    }
}

/// The anchor phrase for this character.
pub fn anchor_text(age: u32, noun: &str) -> String {
    let noun = if noun.trim().is_empty() { "person" } else { noun.trim() };
    format!("{noun}, {age} years old, adult")
}

/// Is the anchor in this subject? Case-insensitive; the age is the number the host stated.
pub fn contains_anchor(subject: &str, age: u32, noun: &str) -> bool {
    subject.to_lowercase().contains(&anchor_text(age, noun).to_lowercase())
}

pub fn verify_anchor(f: &Fields, age: Option<u32>, noun: &str) -> R<()> {
    let Some(age) = age else {
        return Err(Refusal::new("no-stated-age", "No age is stated for this character, so Kyma won't render them."));
    };
    if age < 18 {
        return Err(Refusal::new("not-adult", "This character is not an adult; Kyma won't render them."));
    }
    if !contains_anchor(&f.subject, age, noun) {
        return Err(Refusal::new("anchor-missing", "The subject has to say the character is an adult, with their age."));
    }
    let all = format!("{} {} {} {}", f.subject, f.details, f.expression, f.clothing).to_lowercase();
    if let Some(w) = SOFTENERS.iter().find(|w| all.contains(&w.to_lowercase())) {
        return Err(Refusal::new("softener-banned", format!("{w} can't be used to describe this character.")));
    }
    Ok(())
}

/// What the guard needs to know about one request.
pub struct Guard<'a> {
    pub fields: &'a Fields,
    pub mode: &'a str,
    pub purpose: &'a str,
    pub cfg: f32,
    pub age: Option<u32>,
    pub noun: &'a str,
}

/// The anchor check, when it is required. Returns the leg that enforces.
pub fn guard(g: &Guard) -> R<&'static str> {
    let portrait = g.mode == "face" || g.purpose == "portrait";
    let inert = cfg_inert(g.cfg);
    if portrait || inert {
        if inert && !portrait && !g.fields.subject.to_lowercase().contains("adult") {
            return Err(Refusal::new("cfg-inert-no-anchor", "This lane ignores the negative, so the adult anchor must carry the guard."));
        }
        verify_anchor(g.fields, g.age, g.noun)?;
    }
    Ok(if inert { "anchor" } else { "both" })
}

/// Read the bound negative out of the payload at the template's target path
/// and check it. A payload that lost the target is caught here.
pub fn verify_payload(payload: &Value, negative_path: &[String]) -> R<()> {
    let mut cur = payload;
    for k in negative_path {
        cur = match cur {
            Value::Object(m) => m.get(k).unwrap_or(&Value::Null),
            Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get(i)).unwrap_or(&Value::Null),
            _ => &Value::Null,
        };
    }
    match cur.as_str() {
        Some(s) => verify_negative(s),
        None => Err(Refusal::new("mapping-target-missing", "The template has no place for negative.")),
    }
}
