//! Narrow edits to a long text field, shared by the With Kyma assistants
//! (characters, scenes, items, monsters). Until now a suggestion for a text
//! field could only replace it whole, so a rewrite of one paragraph of a
//! description swapped the description for that paragraph.
//!
//! Ops on a text field (a list field keeps `replace` and `add`):
//! - `replace`: the new text is the whole field.
//! - `append` / `prepend`: the new text goes after / before what is there,
//!   as its own paragraph.
//! - `edit`: the one passage `find` becomes the new text (empty text deletes it).
//! - `insert_after` / `insert_before`: the new text goes next to the passage `find`.
//!
//! Safety: a passage is looked for in the field as it is when the suggestion
//! is accepted, not when it was made. It must match exactly one place
//! (ignoring only differences in spacing). If it is missing or ambiguous the
//! change is refused with a message and the field is left untouched; it is
//! never answered by overwriting the whole field.

use serde_json::Value;

/// The ops a text field accepts, as the model names them.
pub const TEXT_OPS: &[&str] = &["replace", "append", "prepend", "edit", "insert_after", "insert_before"];

/// What the assistants tell the model about text ops (shared so they say the same thing).
pub const PROMPT: &str = "\
For a text field, pick the narrowest op that does the job, so the author's other words stay as they are:\n\
- \"op\": \"append\" adds your value after what is there; \"prepend\" adds it before. Your value is only the new text.\n\
- \"op\": \"edit\" changes one passage: \"find\" is the exact words to change, copied from the draft (a sentence or a whole paragraph, long enough to be the only place it appears), and \"value\" is what they become. An empty value deletes the passage.\n\
- \"op\": \"insert_after\" or \"insert_before\" puts your value next to the passage \"find\" copied from the draft.\n\
- Without \"op\", or with \"replace\", the value becomes the whole field. Use it only when the author wants the whole field redone or it is empty. Never send one paragraph as a replace: that deletes the rest.\n\
Example: {\"field\": \"description\", \"op\": \"edit\", \"find\": \"She keeps a knife in her boot.\", \"value\": \"She keeps two knives, one in each boot.\"}\n";

pub fn is_text_op(op: &str) -> bool {
    TEXT_OPS.contains(&op)
}

/// An op that reads `find`.
pub fn needs_find(op: &str) -> bool {
    matches!(op, "edit" | "insert_after" | "insert_before")
}

/// Whether the op leaves the rest of the field alone.
pub fn is_partial(op: &str) -> bool {
    op != "replace"
}

/// Squash a passage's whitespace so spacing differences don't stop a match.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every place `find` matches in `text`, as byte ranges: exact first, then ignoring spacing.
fn matches(text: &str, find: &str) -> Vec<(usize, usize)> {
    let find_t = find.trim();
    if find_t.is_empty() {
        return vec![];
    }
    let exact: Vec<(usize, usize)> = text.match_indices(find_t).map(|(i, m)| (i, i + m.len())).collect();
    if !exact.is_empty() {
        return exact;
    }
    // Spacing-blind: walk the text with whitespace runs collapsed, keeping each char's byte range.
    let want: Vec<char> = squash(find_t).chars().collect();
    let mut norm: Vec<(char, usize, usize)> = Vec::new();
    let mut in_space = false;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if !in_space && !norm.is_empty() {
                norm.push((' ', i, i + c.len_utf8()));
            }
            in_space = true;
        } else {
            norm.push((c, i, i + c.len_utf8()));
            in_space = false;
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + want.len() <= norm.len() {
        if norm[i..i + want.len()].iter().map(|x| x.0).eq(want.iter().copied()) {
            out.push((norm[i].1, norm[i + want.len() - 1].2));
            i += want.len();
        } else {
            i += 1;
        }
    }
    out
}

fn quote(find: &str) -> String {
    let one: String = squash(find).chars().take(60).collect();
    format!("“{one}{}”", if squash(find).chars().count() > 60 { "…" } else { "" })
}

/// Where `find` sits in `text`: exactly one place, or why not.
pub fn locate(text: &str, find: &str, label: &str) -> Result<(usize, usize), String> {
    let at = matches(text, find);
    match at.len() {
        1 => Ok(at[0]),
        0 => Err(format!(
            "Couldn't find {} in {label}. It may have changed since Kyma suggested this, so nothing was changed. Set this suggestion aside and ask Kyma again, or edit the text yourself.",
            quote(find)
        )),
        n => Err(format!(
            "{} appears {n} times in {label}, so Kyma can't tell which one it meant. Nothing was changed. Set this suggestion aside and ask Kyma to quote more of the sentence.",
            quote(find)
        )),
    }
}

/// The new text of a field after one op. Err names what went wrong and
/// means the field must be left as it is.
pub fn apply(current: &str, op: &str, find: Option<&str>, text: &str, label: &str) -> Result<String, String> {
    let text = text.trim();
    match op {
        "replace" => Ok(text.to_string()),
        "append" | "prepend" => {
            if text.is_empty() {
                return Err("That suggestion is empty.".into());
            }
            if current.trim().is_empty() {
                return Ok(text.to_string());
            }
            let cur = current.trim_end();
            Ok(if op == "append" { format!("{cur}\n\n{text}") } else { format!("{text}\n\n{}", current.trim_start()) })
        }
        "edit" | "insert_after" | "insert_before" => {
            let find = find.filter(|f| !f.trim().is_empty()).ok_or("That suggestion doesn't say which passage it changes, so nothing was changed.")?;
            let (a, b) = locate(current, find, label)?;
            let mut out = String::with_capacity(current.len() + text.len());
            match op {
                "edit" => {
                    out.push_str(&current[..a]);
                    out.push_str(text);
                    out.push_str(&current[b..]);
                }
                "insert_after" => {
                    out.push_str(&current[..b]);
                    out.push_str(if text.contains('\n') { "\n\n" } else { " " });
                    out.push_str(text);
                    out.push_str(&current[b..]);
                }
                _ => {
                    out.push_str(&current[..a]);
                    out.push_str(text);
                    out.push_str(if text.contains('\n') { "\n\n" } else { " " });
                    out.push_str(&current[a..]);
                }
            }
            if text.is_empty() {
                // Deleting a passage can leave a gap of blank lines behind; close it.
                while out.contains("\n\n\n") {
                    out = out.replace("\n\n\n", "\n\n");
                }
                out = out.trim().to_string();
            }
            Ok(out)
        }
        other => Err(format!("Unknown edit \"{other}\".")),
    }
}

/// One suggestion for a text field, read from the model's item and checked
/// against the field now. Ok(None) changes nothing; Err(why) is dropped
/// (named for the author). `before` is what a card should show struck out.
pub struct Read {
    pub op: String,
    pub find: Option<String>,
    pub before: Value,
    pub after: String,
}

pub fn read(it: &Value, current: &str, label: &str, one_line: bool) -> Result<Option<Read>, String> {
    let op = it.get("op").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).unwrap_or_default();
    let op = if op.is_empty() { "replace".to_string() } else { op };
    if !is_text_op(&op) {
        return Err(format!("{label} (unknown op \"{op}\")"));
    }
    let raw = it.get("value").and_then(Value::as_str).unwrap_or("");
    let after = if one_line { raw.split_whitespace().collect::<Vec<_>>().join(" ") } else { raw.trim().to_string() };
    let find = it.get("find").and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty()).map(str::to_string);
    let empty_now = current.trim().is_empty();
    // On an empty field every op comes to the same thing: write it.
    let mut op = if empty_now && op != "edit" && op != "insert_after" && op != "insert_before" { "replace".to_string() } else { op };
    if one_line && is_partial(&op) {
        op = "replace".into(); // a name is one line; there is no passage to narrow to
    }
    if op == "replace" {
        if after.is_empty() {
            return Err(label.to_string());
        }
        if after == current.trim() {
            return Ok(None);
        }
        return Ok(Some(Read { op, find: None, before: Value::from(current.to_string()), after }));
    }
    if op != "edit" && after.is_empty() {
        return Err(format!("{label} (nothing to add)"));
    }
    if needs_find(&op) {
        let Some(f) = &find else { return Err(format!("{label} (no passage given to {})", op.replace('_', " "))) };
        let (a, b) = locate(current, f, label).map_err(|_| format!("{label} (the passage to change wasn't in the draft)"))?;
        let span = current[a..b].to_string();
        if op == "edit" && span == after {
            return Ok(None);
        }
        return Ok(Some(Read { op, find: Some(span.clone()), before: Value::from(span), after }));
    }
    Ok(Some(Read { op, find: None, before: Value::Null, after }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const D: &str = "Mara is a lamplighter.\n\nShe keeps a knife in her boot.\n\nShe hums when she lies.";

    #[test]
    fn append_and_prepend_keep_everything() {
        assert_eq!(apply(D, "append", None, "She hates rain.", "d").unwrap(), format!("{D}\n\nShe hates rain."));
        assert_eq!(apply(D, "prepend", None, "Known as Mar.", "d").unwrap(), format!("Known as Mar.\n\n{D}"));
        assert_eq!(apply("", "append", None, "First.", "d").unwrap(), "First.");
    }

    #[test]
    fn edit_changes_one_passage_only() {
        let got = apply(D, "edit", Some("She keeps a knife in her boot."), "She keeps two knives.", "the description").unwrap();
        assert_eq!(got, "Mara is a lamplighter.\n\nShe keeps two knives.\n\nShe hums when she lies.");
        // A whole paragraph, deleted: no blank-line gap left.
        let gone = apply(D, "edit", Some("She keeps a knife in her boot."), "", "d").unwrap();
        assert_eq!(gone, "Mara is a lamplighter.\n\nShe hums when she lies.");
    }

    #[test]
    fn insert_goes_beside_the_passage() {
        assert_eq!(apply("A. B.", "insert_after", Some("A."), "Aa.", "d").unwrap(), "A. Aa. B.");
        assert_eq!(apply("A. B.", "insert_before", Some("B."), "Bb.", "d").unwrap(), "A. Bb. B.");
    }

    #[test]
    fn a_passage_that_is_missing_or_ambiguous_changes_nothing() {
        let gone = apply(D, "edit", Some("She keeps a dagger in her boot."), "x", "the description").unwrap_err();
        assert!(gone.contains("Couldn't find") && gone.contains("nothing was changed"), "{gone}");
        let twice = apply("Hi there. Hi there.", "edit", Some("Hi there."), "x", "the description").unwrap_err();
        assert!(twice.contains("2 times"), "{twice}");
        assert!(apply(D, "edit", None, "x", "d").is_err());
    }

    #[test]
    fn spacing_differences_still_match_but_words_must() {
        let got = apply(D, "edit", Some("She keeps a  knife\nin her boot."), "She keeps none.", "d").unwrap();
        assert!(got.contains("She keeps none.") && got.contains("Mara is a lamplighter."));
        assert!(apply(D, "edit", Some("keeps a knife in her sock"), "x", "d").is_err());
    }

    #[test]
    fn reading_a_suggestion_checks_it_against_the_field() {
        let r = read(&json!({"op": "edit", "find": "knife in her boot", "value": "knife in her sleeve"}), D, "description", false).unwrap().unwrap();
        assert_eq!((r.op.as_str(), r.find.as_deref(), r.before), ("edit", Some("knife in her boot"), json!("knife in her boot")));
        assert!(read(&json!({"op": "edit", "find": "no such words", "value": "x"}), D, "description", false).is_err());
        assert!(read(&json!({"op": "mangle", "value": "x"}), D, "description", false).is_err());
        assert!(read(&json!({"op": "append", "value": "  "}), D, "description", false).is_err());
        // Appending to an empty field is a plain write; a name is always whole.
        assert_eq!(read(&json!({"op": "append", "value": "Hi"}), "", "description", false).unwrap().unwrap().op, "replace");
        assert_eq!(read(&json!({"op": "append", "value": "Grey wolf"}), "Wolf", "name", true).unwrap().unwrap().op, "replace");
        // Nothing to change.
        assert!(read(&json!({"op": "edit", "find": "lamplighter", "value": "lamplighter"}), D, "description", false).unwrap().is_none());
    }
}
