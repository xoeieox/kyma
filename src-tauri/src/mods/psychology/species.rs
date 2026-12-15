//! A species' psychology rows (D-296, D-298): the psychology mod's slot on a
//! kind, from the Psych-Inclusion pack's species-declaration sketch (canon
//! §7). Species-typical means declared, never essential, so the pack's
//! literature rules live here and nowhere else in a species: every set of
//! rows carries the per-character range it varies over and at least one
//! counter-type, scientific claims keep their grade tag, and absence is a row
//! of its own. Life cycle and culture are plain design and are not checked.
//!
//! Only the non-sexual rows are here. Concordance and the arousal and
//! refractory rows belong to the adult overlay and are not read.

use serde_json::{json, Map, Value};

use crate::engine::fields::FieldDef;
use crate::kinds::{Facet, Section};

pub const SLOT: &str = "psychology";

/// (section id, label, help, what the rows are)
const SECTIONS: [(&str, &str, &str, &str); 4] = [
    ("channels", "Body channels", "Which drives this species has and how they fade. Name the ones it lacks too.", "one drive per line, with how it decays"),
    ("cues", "Cue routing", "What its senses catch, how fast, and how quickly a cue stops registering.", "one cue per line, with the latency"),
    ("labels", "Label priors", "How it tends to name what it feels. Name a label it never forms as an absence.", "one label per line, with how readily it applies"),
    ("attachment", "Attachment", "How it bonds: the windows, and its lifespan against a partner's.", "one bond pattern per line"),
];

fn field(id: &str, label: &str, kind: &str, help: &str) -> FieldDef {
    FieldDef { id: id.into(), label: label.into(), kind: kind.into(), help: Some(help.into()), ..Default::default() }
}

pub fn facet() -> Facet {
    Facet {
        slot: SLOT,
        label: "Psychology",
        sections: SECTIONS
            .iter()
            .map(|(id, label, help, rows)| Section {
                id,
                label,
                help,
                fields: vec![
                    field("rows", label, "text", rows),
                    field("absent", "Absent", "text", "What it lacks, as lines of their own. Silence is not permission: an absence is a row."),
                    field("range", "Varies over", "text", "The range a character of this species may fall in. Never a constant for the whole species."),
                    field("counter_type", "Counter-type", "text", "At least one kind of character who breaks the pattern."),
                    field("grade", "Grade", "word", "Only for a claim from the literature: its evidence grade, as the source gives it."),
                ],
                ask: String::new(),
                drafted: false,
            })
            .collect(),
    }
}

fn text(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// One section as written: tidy the text, and where it holds rows, hold it to
/// the pack's rules (a range and a counter-type). A variant's section may hold
/// only what it changes, so an empty section is fine.
pub fn check_section(section: &str, v: &Value) -> Result<Value, String> {
    let Some((_, label, _, _)) = SECTIONS.iter().find(|s| s.0 == section) else {
        return Err(format!("There is no psychology section called {section}."));
    };
    let Some(m) = v.as_object() else { return Err(format!("{label} needs its rows as fields.")) };
    let mut out = Map::new();
    for k in ["rows", "absent", "range", "counter_type", "grade"] {
        let t = text(m, k);
        if !t.is_empty() {
            out.insert(k.into(), json!(t));
        }
    }
    if out.contains_key("rows") {
        for (k, what) in [("range", "the range characters vary over"), ("counter_type", "a counter-type: a character who breaks the pattern")] {
            if !out.contains_key(k) {
                return Err(format!("{label} rows need {what}. A species is declared, never essential."));
            }
        }
    }
    Ok(Value::Object(out))
}

/// The rows as plain lines for a prompt about one species, empty when it has none.
#[allow(dead_code)]
pub fn words(facet: &Value) -> String {
    let mut out = Vec::new();
    for (id, label, _, _) in SECTIONS {
        let Some(m) = facet.get(id).and_then(Value::as_object) else { continue };
        let rows = text(m, "rows");
        let absent = text(m, "absent");
        if rows.is_empty() && absent.is_empty() {
            continue;
        }
        let mut line = format!("{label}: {}", rows.replace('\n', "; "));
        if !absent.is_empty() {
            line.push_str(&format!(" (lacks: {})", absent.replace('\n', "; ")));
        }
        out.push(line);
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_carry_the_packs_rules_and_nothing_is_a_species_essence() {
        let ok = json!({"rows": " fear fades slowly \n", "range": "wide: from skittish to fearless", "counter_type": "the lone hunter who never startles"});
        let v = check_section("channels", &ok).unwrap();
        assert_eq!(v["rows"], "fear fades slowly");
        let e = check_section("channels", &json!({"rows": "fear fades slowly", "range": "wide"})).unwrap_err();
        assert!(e.contains("counter-type"), "{e}");
        let e = check_section("labels", &json!({"rows": "shame is quick", "counter_type": "x"})).unwrap_err();
        assert!(e.contains("range"), "{e}");
        assert_eq!(check_section("labels", &json!({"absent": "shame"})).unwrap(), json!({"absent": "shame"}), "an absence is a row on its own");
        assert_eq!(check_section("cues", &json!({})).unwrap(), json!({}), "a variant may hold only what it changes");
        assert!(check_section("concordance", &json!({})).is_err(), "the adult overlay's rows are not here");
    }

    #[test]
    fn the_facet_is_in_the_kind_form_and_reads_as_plain_lines() {
        let f = facet();
        assert_eq!(f.sections.iter().map(|s| s.id).collect::<Vec<_>>(), ["channels", "cues", "labels", "attachment"]);
        assert!(f.sections.iter().all(|s| !s.drafted));
        let w = words(&json!({"attachment": {"rows": "pairs for life", "absent": "seasonal bonds", "range": "r", "counter_type": "c"}}));
        assert_eq!(w, "Attachment: pairs for life (lacks: seasonal bonds)");
    }
}
