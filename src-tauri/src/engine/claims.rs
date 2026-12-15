//! Claims: what the model, the player's reader and the table propose to the
//! commit gate (v0.2 §3.2, D-182). A reply carries them in an `<ACTIONS>`
//! block, which is taken out before anyone sees the reply; prose is never
//! policed. The syntax is the engine's; the verbs belong to the mods that
//! own them (the body mod's are `body::VERBS`).

/// One claim: `Mara: grab(hand_r -> Bram.wrist_l)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub actor: String,
    pub verb: String,
    pub args: Vec<String>,
    /// The line as written, for the record.
    pub raw: String,
}

/// Take the `<ACTIONS>` block(s) out of a reply. Returns the prose and the
/// claim lines found. A block left open at the end (a cut-off reply) still counts.
pub fn take(text: &str) -> (String, Vec<Claim>) {
    take_as(text, None)
}

/// As `take`, but a bare `verb(…)` line is `actor`'s (models often drop their
/// own name when they claim for one character only).
pub fn take_as(text: &str, actor: Option<&str>) -> (String, Vec<Claim>) {
    let text = &tags(text);
    let mut prose = String::new();
    let mut claims = Vec::new();
    let mut rest = text.as_str();
    loop {
        let lower = rest.to_lowercase();
        let Some(i) = lower.find("<actions>") else {
            prose.push_str(rest);
            break;
        };
        prose.push_str(&rest[..i]);
        let after = &rest[i + "<actions>".len()..];
        let lower_after = after.to_lowercase();
        let (inner, next) = match lower_after.find("</actions>") {
            Some(j) => (&after[..j], &after[j + "</actions>".len()..]),
            None => (after, ""),
        };
        claims.extend(inner.lines().filter_map(|l| parse_line(l).or_else(|| bare(l, actor?))));
        rest = next;
    }
    (tidy(&prose), claims)
}

/// As `take_as`, for a model whose whole answer is claims (a reader): when it
/// leaves out the `<ACTIONS>` block and writes the lines bare, `Kit: verb(args)`
/// per line, those lines count. Only lines with a call in them do (WO21: a
/// reading that came back as bare lines was dropped without a trace).
pub fn take_reading(text: &str, actor: Option<&str>) -> (String, Vec<Claim>) {
    let (prose, claims) = take_as(text, actor);
    if !claims.is_empty() {
        return (prose, claims);
    }
    let bare_lines: Vec<Claim> = text.lines().filter(|l| l.contains('(')).filter_map(|l| parse_line(l).or_else(|| bare(l, actor?))).collect();
    (prose, bare_lines)
}

/// The block's other spellings, as smaller local models write them
/// (`[ACTIONS]`, `<action>`, a fenced ```actions block, an `ACTIONS:` heading),
/// turned into `<actions>…</actions>`.
fn tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence_open = false;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        let l = t.to_lowercase();
        let open = matches!(l.as_str(), "[actions]" | "<action>" | "**actions**" | "**actions:**" | "actions:" | "### actions" | "## actions");
        let close = matches!(l.as_str(), "[/actions]" | "</action>");
        if open {
            out.push_str("<actions>\n");
        } else if close {
            out.push_str("</actions>\n");
        } else if l == "```actions" || l == "```action" {
            fence_open = true;
            out.push_str("<actions>\n");
        } else if fence_open && l.starts_with("```") {
            fence_open = false;
            out.push_str("</actions>\n");
        } else {
            out.push_str(line);
        }
    }
    out
}

/// A claim line as models dress it: numbered, bulleted, in backticks, bold
/// names, a closing period.
fn plain(line: &str) -> String {
    let mut t = line.trim().trim_start_matches(['-', '*', '•', '>']).trim();
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && t[digits..].starts_with(['.', ')']) {
        t = t[digits + 1..].trim();
    }
    t.trim_matches('`').trim_end_matches([';', '.', ',']).replace("**", "").trim().to_string()
}

fn tidy(s: &str) -> String {
    let mut out = s.trim().to_string();
    // A fenced block the model wrapped the tags in leaves an empty fence.
    for fence in ["```xml", "```"] {
        if out.ends_with(fence) {
            out.truncate(out.len() - fence.len());
            out = out.trim_end().to_string();
        }
    }
    out
}

/// `Name: verb(arg, arg)`; a leading `-` or `*` is allowed. Anything else is not a claim.
pub fn parse_line(line: &str) -> Option<Claim> {
    let t = &plain(line);
    if t.is_empty() {
        return None;
    }
    let (actor, call) = t.split_once(':')?;
    let actor = actor.trim().trim_matches('*').trim();
    let call = call.trim();
    if actor.is_empty() || actor.len() > 60 {
        return None;
    }
    let (verb, args, after) = match call.find('(') {
        Some(i) => {
            // The paren that closes this one; a model's note may follow it.
            let mut depth = 0;
            let mut close = call.len();
            for (j, ch) in call.char_indices().skip_while(|(j, _)| *j < i) {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = j;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            (&call[..i], &call[i + 1..close], call.get(close + 1..).unwrap_or(""))
        }
        None => (call, "", ""),
    };
    // "grab(...) — no", "lean(...) is not claimed": the model taking it back.
    let note = after.to_lowercase();
    if note.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "no" | "not" | "none" | "nothing" | "skip" | "unchanged" | "n")) {
        return None;
    }
    // The help text's placeholders copied as if they were claims.
    if matches!(args.trim(), "posture" | "Name" | "name" | "thing" | "item") {
        return None;
    }
    let verb = verb.trim().to_lowercase().replace([' ', '-'], "_");
    if verb.is_empty() || !verb.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let args = split_args(args);
    Some(Claim { actor: actor.to_string(), verb, args, raw: t.to_string() })
}

/// `verb(args)` with no name in front, given to `actor`.
fn bare(line: &str, actor: &str) -> Option<Claim> {
    let t = &plain(line);
    let paren = t.find('(')?;
    if t[..paren].contains(':') || actor.trim().is_empty() {
        return None;
    }
    parse_line(&format!("{}: {t}", actor.trim()))
}

fn split_args(s: &str) -> Vec<String> {
    s.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// `hand_r -> Bram.wrist_l` (also `→`): the left side and the right side.
pub fn arrow(arg: &str) -> Option<(String, String)> {
    for sep in ["->", "→", "=>"] {
        if let Some((a, b)) = arg.split_once(sep) {
            return Some((a.trim().to_string(), b.trim().to_string()));
        }
    }
    None
}

/// `key=value` arguments.
pub fn keyed<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter().find_map(|a| {
        let (k, v) = a.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim())
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_block_out_and_reads_each_claim() {
        let r = "She lunges at him.\n\n<ACTIONS>\nMara: step(toward=Bram)\n- Mara: grab(hand_r -> Bram.wrist_l)\nnot a claim\n</ACTIONS>";
        let (prose, claims) = take(r);
        assert_eq!(prose, "She lunges at him.");
        assert_eq!(claims.len(), 2);
        assert_eq!(claims[0].verb, "step");
        assert_eq!(keyed(&claims[0].args, "toward"), Some("Bram"));
        assert_eq!(arrow(&claims[1].args[0]), Some(("hand_r".into(), "Bram.wrist_l".into())));
    }

    #[test]
    fn notes_after_a_claim_and_copied_placeholders_are_not_claims() {
        assert!(parse_line("Brick: lean(back -> wall) is not claimed; no action").is_none());
        assert!(parse_line("Brick: grab(hand_r -> Kit.wrist_l) — no").is_none());
        assert!(parse_line("Brick: assume(posture) (hanging)").is_none());
        let c = parse_line("Brick: grab(hand_r -> Kit.wrist_l) (he lunges)").unwrap();
        assert_eq!(c.args, ["hand_r -> Kit.wrist_l"]);
    }

    #[test]
    fn local_models_spellings_of_the_block_still_count() {
        for r in [
            "He moves.\n[ACTIONS]\n1. Gorran: step(toward=Kit)\n[/ACTIONS]",
            "He moves.\n```actions\n- `Gorran: step(toward=Kit)`\n```",
            "He moves.\n\n**Actions:**\n* **Gorran**: step(toward=Kit).",
            "He moves.\n<action>\nGorran: step(toward=Kit)\n</action>",
        ] {
            let (p, c) = take(r);
            assert_eq!(p, "He moves.", "{r}");
            assert_eq!(c.len(), 1, "{r}");
            assert_eq!((c[0].actor.as_str(), c[0].verb.as_str()), ("Gorran", "step"), "{r}");
        }
    }

    #[test]
    fn a_bare_line_is_the_default_actors() {
        let (_, c) = take_as("<ACTIONS>\nstep(toward=Gorran)\n- grab(hand_l -> Gorran.wrist_l)\nGorran: assume(supine)\n</ACTIONS>", Some("Kit"));
        assert_eq!(c.iter().map(|c| c.actor.as_str()).collect::<Vec<_>>(), ["Kit", "Kit", "Gorran"]);
        assert_eq!(c[1].raw, "Kit: grab(hand_l -> Gorran.wrist_l)");
        assert!(take("<ACTIONS>\nstep(toward=Gorran)\n</ACTIONS>").1.is_empty(), "no default, no claim");
    }

    #[test]
    fn a_reading_written_as_bare_lines_still_counts() {
        let (_, c) = take_reading("Kit: take_off(boot, from=Odett, target=foot_r)\nKit: take_off(boot, from=Odett, target=foot_l)", Some("Kit"));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].verb, "take_off");
        // Prose with no call in it is no claim, and a block still wins.
        assert!(take_reading("Kit: nothing happens here.", Some("Kit")).1.is_empty());
        assert_eq!(take_reading("<ACTIONS>\nKit: step(toward=Bram)\n</ACTIONS>\nKit: sit_on(chair)", Some("Kit")).1.len(), 1);
        // The ordinary taker leaves bare lines alone.
        assert!(take_as("Kit: step(toward=Bram)", Some("Kit")).1.is_empty());
    }

    #[test]
    fn an_unclosed_block_still_counts_and_no_block_leaves_the_text() {
        let (p, c) = take("Words.\n<actions>\nMara: assume(kneeling)");
        assert_eq!((p.as_str(), c.len()), ("Words.", 1));
        let (p, c) = take("Just words: no claims (none).");
        assert_eq!(p, "Just words: no claims (none).");
        assert!(c.is_empty());
    }

    #[test]
    fn modifiers_and_bare_verbs_parse() {
        let c = parse_line("VOL: assume(all_fours - hand_r)").unwrap();
        assert_eq!(c.args, vec!["all_fours - hand_r".to_string()]);
        let c = parse_line("Mara: jump").unwrap();
        assert_eq!((c.verb.as_str(), c.args.len()), ("jump", 0));
    }
}
