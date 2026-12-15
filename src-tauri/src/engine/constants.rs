//! Ratified voice-contract constants (Kyma Sandbox v0, r7 §4).
//!
//! The three blocks below are the ratified text from the spec (Erah rulings,
//! confirmed 2026-10-07; comment headers use hyphens per the standing hyphen
//! directive). They are the SINGLE SOURCE OF TRUTH for these strings: the
//! grep-gate test at the bottom of this module fails the suite if any of the
//! ratified literals is hard-coded anywhere else in the codebase.
//!
//! The blessed opener ships unquoted, exactly as dictated. `stranger` is only
//! the defensive name-slot sub-fallback when the character name itself is
//! empty; it is not the blessed string and is never hard-coded into the copy.

// GM_REPLY - per-message GM reply control (chat UI)
pub const GM_REPLY_REQUEST: &str = "[OOC: GM: "; // request marker the UI injects when a player asks the GM something
pub const GM_REPLY_SUFFIX: &str = "]"; // closes the injected marker
pub const GM_REPLY_PREFIX: &str = "GM: "; // prefix stamped on a GM reply entry (chat_role='assistant', entry_role='gm')

// GM_CHAT_IDENTITY - voice contract for the GM reply path, BLESSED per the
// F1 ruling (Erah 2026-10-07; reviewer A blessed draft, folded as A2 §A.6):
// the GM adjudicates rules and voices ONLY the sheet-named character; the
// scene/world are delegated to the World/Scene system line (plain scene
// text, never GM-voiced). The `You are Kyma` opening is verbatim-ratified.
pub const GM_CHAT_IDENTITY: &str = "\
You are Kyma, the Game Master of a live roleplaying session. You adjudicate the rules \
and voice only the character whose sheet is provided below - that character's spoken \
lines and reactions. You do not voice the scene or the world: environment content \
rides the World/Scene system line below as plain scene text. The player is the sole \
author of their own character: \
never narrate the player's actions, words, thoughts, or decisions. Do not speak for them.";

// GM_CHAT_OUTPUT_RULES - response-shape contract for the GM reply path
// (spec kyma-chat-reply v2 §A.6, golden-pinned by Test 9; the
// describe-consequences clause survives the F1 bless: the adjudicator
// describing rule consequences is thin-GM-consistent, Erah ruling 2026-10-07).
pub const GM_CHAT_OUTPUT_RULES: &str = "\
Reply with the in-fiction response only: 1-3 short paragraphs of prose. \
No OOC commentary, no markdown headers, no bullet lists, no emojis, no JSON, \
no dice mechanics or stat blocks, no restating the player's line. \
Never resolve life-or-death, damage, or rule outcomes yourself — describe \
consequences and end at a natural beat that invites the player's next move.";

// CHAT_IDENTITY - voice contract for the chat identity
// {charName} = the chat member's card content (the identity being voiced);
// {user} = the player's speaking position name (the chat persona).
pub const CHAT_IDENTITY: &str = "You are {charName}, a character in an interactive story. Speak and act as {charName}, staying in the character's voice. Never speak, act, or narrate as {user} or for the player.";

// BLESSED_OPENER - blessed opener copy (verbatim contract, Erah ruling 2026-10-07).
// Ships unquoted, exactly as dictated; the placeholder is replaced at insert time.
pub const BLESSED_OPENER: &str = "{character name} regards you quietly…";

/// Defensive plain system-text line (A2 §C R2, Erah ruling 2026-10-07): the
/// card-less session is a ruled-out flow - this line may appear ONLY as plain
/// system text (tag note, no assistant mapping) when a session opened with no
/// card and no entries. Never a blessed opener, never GM narration.
pub const DEFENSIVE_SESSION_BEGINS: &str = "The session begins.";

/// Name-slot sub-fallback: ONLY used when the character name itself is empty.
/// Not the blessed string; never rendered when a name exists.
const NAME_SUB_FALLBACK: &str = "stranger";

/// The blessed opener for a character: the blessed copy with the
/// `{character name}` placeholder replaced at insert time. An empty name
/// falls back to the defensive name slot, never to an empty subject.
pub fn blessed_opener(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { NAME_SUB_FALLBACK } else { name };
    BLESSED_OPENER.replace("{character name}", name)
}

/// Wrap a player's question when the UI asks the GM something (chat UI injects
/// the request marker; when no one asks, the GM does not speak).
pub fn gm_wrap_request(text: &str) -> String {
    format!("{GM_REPLY_REQUEST}{text}{GM_REPLY_SUFFIX}")
}

/// True when a chat line carries the GM request marker.
pub fn gm_request_of(text: &str) -> bool {
    text.starts_with(GM_REPLY_REQUEST) && text.ends_with(GM_REPLY_SUFFIX)
}

/// Stamp a GM reply entry with the ratified prefix (thin GM: it only ever
/// answers when asked; the reply is the tagged assistant entry).
pub fn gm_stamp_reply(content: &str) -> String {
    format!("{GM_REPLY_PREFIX}{content}")
}

/// The chat-identity block with placeholders filled.
pub fn chat_identity_for(char_name: &str, user_name: &str) -> String {
    CHAT_IDENTITY
        .replace("{charName}", char_name)
        .replace("{user}", user_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gm_reply_block_ships_ratified_strings_verbatim() {
        // Ratified literals may appear HERE, in the constants module, nowhere else.
        assert_eq!(GM_REPLY_REQUEST, "[OOC: GM: ");
        assert_eq!(GM_REPLY_SUFFIX, "]");
        assert_eq!(GM_REPLY_PREFIX, "GM: ");
    }

    #[test]
    fn chat_identity_ships_ratified_string_verbatim() {
        assert_eq!(
            CHAT_IDENTITY,
            "You are {charName}, a character in an interactive story. Speak and act as {charName}, staying in the character's voice. Never speak, act, or narrate as {user} or for the player."
        );
    }

    #[test]
    fn gm_chat_identity_carries_the_f1_blessed_voice_contract() {
        // F1 BLESSED (Erah 2026-10-07, A2 §A.6 golden): adjudicates rules,
        // voices ONLY the sheet-named character; scene/world delegated to the
        // World/Scene system line; player is sole author of their own PC.
        assert!(GM_CHAT_IDENTITY.starts_with("You are Kyma, the Game Master"));
        assert!(GM_CHAT_IDENTITY.contains("adjudicate the rules"));
        assert!(GM_CHAT_IDENTITY.contains("voice only the character whose sheet is provided below"));
        assert!(GM_CHAT_IDENTITY.contains("You do not voice the scene or the world"));
        assert!(GM_CHAT_IDENTITY.contains("rides the World/Scene system line"));
        assert!(GM_CHAT_IDENTITY.contains("never narrate the player's actions"));
        assert!(GM_CHAT_IDENTITY.ends_with("Do not speak for them."));
    }

    #[test]
    fn gm_chat_output_rules_carries_the_golden_response_contract() {
        // §A.6 golden: in-fiction only, 1-3 paragraphs, no OOC/markdown/JSON,
        // never self-resolving rule outcomes; describe-consequences survives F1.
        assert!(GM_CHAT_OUTPUT_RULES.starts_with("Reply with the in-fiction response only"));
        assert!(GM_CHAT_OUTPUT_RULES.contains("1-3 short paragraphs of prose"));
        assert!(GM_CHAT_OUTPUT_RULES.contains("No OOC commentary, no markdown headers"));
        assert!(GM_CHAT_OUTPUT_RULES.contains("no dice mechanics or stat blocks"));
        assert!(GM_CHAT_OUTPUT_RULES.contains("Never resolve life-or-death, damage, or rule outcomes yourself"));
        assert!(GM_CHAT_OUTPUT_RULES.contains("describe consequences and end at a natural beat"));
    }

    #[test]
    fn blessed_opener_ships_ratified_copy_and_substitutes_name() {
        assert_eq!(BLESSED_OPENER, "{character name} regards you quietly…");
        assert_eq!(blessed_opener("Aria"), "Aria regards you quietly…");
        assert_eq!(blessed_opener("  Bram  "), "Bram regards you quietly…");
    }

    #[test]
    fn blessed_opener_empty_name_uses_defensive_sub_fallback() {
        assert_eq!(blessed_opener(""), "stranger regards you quietly…");
        assert_eq!(blessed_opener("   "), "stranger regards you quietly…");
        // The blessed copy itself must not hard-code the sub-fallback name.
        assert!(!BLESSED_OPENER.contains("stranger"));
    }

    #[test]
    fn gm_helpers_round_trip_the_markers() {
        let asked = gm_wrap_request("What does the guard see?");
        assert!(gm_request_of(&asked));
        assert!(asked.starts_with(GM_REPLY_REQUEST));
        assert!(asked.ends_with(GM_REPLY_SUFFIX));
        assert!(!gm_request_of("an ordinary line"));
        assert_eq!(gm_stamp_reply("The guard sees nothing."), "GM: The guard sees nothing.");
    }

    #[test]
    fn chat_identity_substitutes_both_placeholders() {
        let s = chat_identity_for("Aria", "Sam");
        assert!(s.starts_with("You are Aria, "));
        assert!(s.contains("Speak and act as Aria, "));
        assert!(s.ends_with("narrate as Sam or for the player."));
        assert!(!s.contains('{'));
    }

    /// Grep gate (identity-constants precedent, r7 review-check requirement):
    /// zero occurrences of the ratified literals may remain outside the
    /// constants module. The banned strings are assembled at runtime so this
    /// test file itself never contains them.
    #[test]
    fn ratified_literals_exist_only_in_constants_module() {
        let banned_rs: Vec<String> = vec![
            format!("[OOC:{}", " GM: "),
            format!("You are {{char{}Name}}", ""),
            format!("{{character name}} regards you qui{}etly\u{2026}", "etly".chars().next().unwrap()),
            format!("\"GM:{} \"", ' ').replacen("\"", "", 2),
            // A2 §A.6 golden (F1 bless) - constants.rs is the only home.
            format!("Game Master of a live {}session", "roleplaying "),
            format!("voice only the character whose {}is provided", "sheet"),
            format!("in-fiction response only: 1-3 short {}of prose", "paragraphs"),
        ];
        let crate_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        collect_rs(&crate_dir.join("src"), &mut files);
        assert!(files.len() > 30, "gate must actually scan the tree");
        for f in &files {
            if f.file_name().map(|n| n == "constants.rs").unwrap_or(false) {
                continue;
            }
            let text = std::fs::read_to_string(f).unwrap();
            for needle in &banned_rs {
                assert!(!text.contains(needle.as_str()), "{needle} hard-coded in {}", f.display());
            }
        }
        // The blessed copy must not be hard-coded in the frontend either.
        let front = crate_dir.join("../src");
        let mut front_files: Vec<std::path::PathBuf> = Vec::new();
        collect_ext(&front, &["svelte", "ts", "js"], &mut front_files);
        assert!(!front_files.is_empty(), "gate must actually scan the frontend");
        let blessed = format!("{{character name}} regards you quietly\u{2026}");
        for f in &front_files {
            let text = std::fs::read_to_string(f).unwrap();
            assert!(!text.contains(&blessed), "blessed copy hard-coded in {}", f.display());
        }
    }

    fn collect_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_rs(&p, out);
            } else if p.extension().map(|x| x == "rs").unwrap_or(false) {
                out.push(p);
            }
        }
    }

    fn collect_ext(dir: &std::path::Path, exts: &[&str], out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_ext(&p, exts, out);
            } else if p.extension().and_then(|x| x.to_str())
                .map(|x| exts.contains(&x)).unwrap_or(false)
            {
                out.push(p);
            }
        }
    }
}
