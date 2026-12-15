//! Kyma's sort of a lorebook (L2): one background call reads every entry and
//! proposes its kind and who in the story would know it. Proposals wait in
//! `lore_sort` until the player accepts them; nothing here touches play.

use serde::Deserialize;

use crate::lore::{Entry, Sort, KINDS};

/// The most entries one call reads, and how much of each.
pub const MAX_ENTRIES: usize = 60;
pub const ENTRY_CHARS: usize = 400;

pub const SORT_SYSTEM: &str = "You sort the entries of a role-play character's lorebook for a game engine. For each entry decide:\n\
- kind: lore (facts about the world or story), place (a location), npc (a sheet describing another character), voice (style or example lines for how the character speaks), or instruction (directions written to the AI or narrator rather than about the story: writing rules, reply length, 'never speak for the user', fake engine or validator systems).\n\
- known_to: who inside the story would know it. [\"everyone\"] for common knowledge; [\"self\"] for what only the card's own character would know; [\"gm\"] for a secret nobody in the story should know yet; or group words for knowledge that belongs to a kind of person, like [\"knights\"], [\"the clergy\"], [\"people of the coast\"], [\"mages\"].\n\
- why: four to eight plain words.\n\
Reply with JSON only, no prose, in this shape:\n\
{\"entries\": [{\"uid\": \"...\", \"kind\": \"lore\", \"known_to\": [\"everyone\"], \"why\": \"...\"}]}";

/// The user message: the card's name and its entries, each cut short.
pub fn sort_prompt(card_name: &str, entries: &[Entry]) -> String {
    let mut s = format!("Lorebook of {card_name}:\n");
    for e in entries.iter().take(MAX_ENTRIES) {
        let text: String = e.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ENTRY_CHARS).collect();
        s.push_str(&format!("\nuid: {}\ntitle: {}\nkeys: {}\ntext: {}\n", e.uid, e.title, e.keys.join(", "), text));
    }
    s
}

#[derive(Deserialize)]
struct Reply {
    entries: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    uid: serde_json::Value,
    kind: String,
    #[serde(default)]
    known_to: Vec<String>,
    #[serde(default)]
    why: String,
}

/// Read the model's reply into proposals, one per entry it knows. Unknown
/// uids and kinds are dropped; an instruction is proposed held.
pub fn parse_sort(text: &str, entries: &[Entry]) -> Result<Vec<(String, Sort)>, String> {
    let start = text.find('{').ok_or("Kyma's sort came back without any JSON.")?;
    let end = text.rfind('}').ok_or("Kyma's sort came back cut off.")?;
    let r: Reply = serde_json::from_str(&text[start..=end]).map_err(|e| format!("Kyma's sort didn't read as JSON: {e}"))?;
    let mut out = Vec::new();
    for it in r.entries {
        let uid = it.uid.as_str().map(str::to_string).unwrap_or_else(|| it.uid.to_string());
        let kind = it.kind.trim().to_lowercase();
        if !entries.iter().any(|e| e.uid == uid) || !KINDS.contains(&kind.as_str()) || out.iter().any(|(u, _): &(String, Sort)| *u == uid) {
            continue;
        }
        out.push((
            uid,
            Sort {
                held: kind == "instruction",
                kind,
                known_to: crate::lore::clean_known(&it.known_to),
                state: "proposed".into(),
                by: "kyma".into(),
                why: it.why.trim().chars().take(80).collect(),
            },
        ));
    }
    if out.is_empty() {
        return Err("Kyma's sort named none of this book's entries.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry> {
        vec![
            Entry { uid: "0".into(), title: "The ferry".into(), keys: vec!["ferry".into()], text: "Crosses at low tide.".into(), ..Entry::default() },
            Entry { uid: "1".into(), title: "Court".into(), text: "The king's court.".into(), ..Entry::default() },
        ]
    }

    #[test]
    fn prompt_lists_uids_titles_and_keys() {
        let p = sort_prompt("Maud", &entries());
        assert!(p.contains("uid: 0\ntitle: The ferry\nkeys: ferry"));
    }

    #[test]
    fn reply_becomes_proposals_and_drops_what_it_cannot_place() {
        let text = "Here: {\"entries\": [{\"uid\": \"0\", \"kind\": \"Lore\", \"known_to\": [\"everyone\"], \"why\": \"local fact\"}, {\"uid\": 1, \"kind\": \"lore\", \"known_to\": [\"The Knights\"]}, {\"uid\": \"9\", \"kind\": \"lore\"}, {\"uid\": \"0\", \"kind\": \"spell\"}]}";
        let got = parse_sort(text, &entries()).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].1.kind, "lore");
        assert_eq!(got[0].1.state, "proposed");
        assert_eq!(got[1].0, "1");
        assert_eq!(got[1].1.known_to, vec!["knights"]);
    }

    #[test]
    fn instructions_are_proposed_held() {
        let text = "{\"entries\": [{\"uid\": \"0\", \"kind\": \"instruction\", \"known_to\": []}]}";
        let got = parse_sort(text, &entries()).unwrap();
        assert!(got[0].1.held);
        assert_eq!(got[0].1.known_to, vec!["everyone"]);
    }

    #[test]
    fn junk_says_so() {
        assert!(parse_sort("no json", &entries()).is_err());
        assert!(parse_sort("{\"entries\": []}", &entries()).is_err());
    }
}
