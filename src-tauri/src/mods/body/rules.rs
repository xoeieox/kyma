//! The gate for bodies: a claim in, events out, or a refusal with a reason
//! code and words the narrator can use (v0.2 §3). A table and a handful of
//! invariants, never a solver, and never the model's judgment.

use super::claims::{arrow, keyed, Claim};
use super::pack::{self, Item, Pack};
use super::state::{self, Attachment, Body, Contact, End, Event, Held, Kind, Range, State, Worn};

pub use crate::gate::Refusal;

/// The claim's own claim on a capacity rung (T5): `to=4` or `deep=4` for the
/// depth of what goes in, `wide=4` for its girth. A claim that states no
/// number is measured against what the packs declare, and nothing is refused
/// that no pack's numbers make over-edge.
fn claimed_cm(c: &Claim, keys: &[&str]) -> Option<f32> {
    keys.iter().find_map(|k| keyed(&c.args, k)).and_then(claim_number).filter(|x| *x > 0.0)
}

/// The capacity-relevant keys a claim may state (`to`/`deep`/`long` for depth,
/// `wide`/`girth` for width): a value any of them carries is a measure, and a
/// measure that is not a number is refused, not read as absent.
const CAPACITY_KEYS: [&str; 5] = ["to", "deep", "long", "wide", "girth"];
/// The depth axis of a claim, and the width axis. Each axis is measured on its
/// own: a claim that states a depth and no width is measured by its stated
/// depth and the pack's declared width, not by either axis's silence.
const DEPTH_KEYS: [&str; 3] = ["to", "deep", "long"];
const WIDTH_KEYS: [&str; 2] = ["wide", "girth"];

/// A claimed measure, in centimetres: the number, with a `cm` unit and any
/// trailing punctuation the model leaves on it, stripped. A value that is not
/// a positive number is no measure at all — the capacity gate is HARD and must
/// not fail open on formatting, so `12cm,` / `12cm.` / `12CM` all read as 12.
/// A present value that is not a number at all (`to=twelve`) is no measure
/// either, but it is not "nothing was claimed" either: the caller refuses it
/// (`malformed_measure`) rather than letting it read as unmeasured.
///
/// Zero and the negatives are in that same "refused, not unmeasured" camp
/// (PR #41 review, MED): a claim that states `to=0` or `to=-5` has stated a
/// measure, and reading it as "no number claimed" would hand the claim back
/// its dodge — a stated zero measured nothing, so the insert rode the rung as
/// unmeasured and the HARD gate never looked at it. A number that is not a
/// positive one is therefore not a number here, and `malformed_measure`
/// refuses it the way it refuses a spelled word.
fn claim_number(v: &str) -> Option<f32> {
    let v = v.trim().trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?'));
    let lower = v.to_lowercase();
    let v = lower.strip_suffix("cm").unwrap_or(v);
    v.trim().parse::<f32>().ok().filter(|x: &f32| x.is_finite() && *x > 0.0)
}

/// Does the claim state a *readable* measure on this axis. A claim that states
/// one is measured by its own statement; only a claim that states nothing on
/// the axis (or states a value the engine cannot read) is measured against what
/// the pack declares for the part.
///
/// The unreadable value does not count as a statement (PR #41 review, MED):
/// reading it as one let a model spend the capacity gate. A present-but-bad
/// value (`to=twelve`, `to=0`, `to=-5`) suppressed the pack's declared number,
/// so the claim measured nothing and the HARD `over-edge` rung never looked at
/// it — and the table's force lever, which sets the formatting refusal aside by
/// design, then landed the claim as a pass through the gate it was supposed to
/// be unwavable against. Formatting is the table's to waive; the body's numbers
/// are not, so a waived formatting refusal leaves the claim measured exactly as
/// a no-number claim is (see `malformed_measure`).
fn states_measure(c: &Claim, keys: &[&str]) -> bool {
    keys.iter().any(|k| keyed(&c.args, k).and_then(claim_number).is_some())
}

/// A capacity-relevant key the claim states a value for that `claim_number`
/// cannot read (`to=twelve`, `wide=wide`): the gate must not fail open on
/// formatting, so a malformed-but-present measure is refused, never read as
/// unmeasured. The refusal is not in the HARD set — it is the model's
/// formatting, not the body's physics, so the GM's force lever may waive it
/// (and the claim then lands unmeasured, as a no-number claim does).
fn malformed_measure(c: &Claim, keys: &[&str]) -> Option<Refusal> {
    keys.iter().find_map(|k| keyed(&c.args, k)).filter(|v| !v.is_empty() && claim_number(v).is_none()).map(|v| {
        no("bad-measure", format!("the measure is not a number ({v}); state a number in centimetres, or leave it unmeasured"))
    })
}

fn no(reason: &str, say: impl Into<String>) -> Refusal {
    Refusal { reason: reason.into(), say: say.into() }
}

/// What a claim would do, and whether the gate lets it.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// The actor's body id, if the name resolved.
    pub actor: Option<String>,
    /// What happens if it goes through (also what a GM's "allow anyway" applies).
    pub events: Vec<Event>,
    pub refusal: Option<Refusal>,
}

impl Verdict {
    pub fn ok(&self) -> bool {
        self.refusal.is_none()
    }
}

/// The player's own character, whatever it is called.
pub const PC: &str = crate::gate::PLAYER;

/// A name in a claim to a body id: full name, first name, or "you"/"player" for the player's character.
pub fn resolve(state: &State, name: &str) -> Option<String> {
    let n = name.trim().trim_matches(['"', '\'', '*']).trim();
    let l = n.to_lowercase();
    if ["you", "player", "{{user}}", "the player"].contains(&l.as_str()) {
        return state.body(PC).map(|b| b.id.clone());
    }
    if let Some(b) = state.bodies.iter().find(|b| b.name.to_lowercase() == l || b.id == n) {
        return Some(b.id.clone());
    }
    let first = |s: &str| s.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
    let f = first(n);
    let hits: Vec<&Body> = state.bodies.iter().filter(|b| !f.is_empty() && first(&b.name) == f).collect();
    (hits.len() == 1).then(|| hits[0].id.clone())
}

/// The side suffix: `l`, `r`, or an extra past the standard pair (`l2`, `r3`).
pub(super) fn side(r: &str) -> Option<&str> {
    let (_, tail) = r.rsplit_once('_')?;
    let mut ch = tail.chars();
    matches!(ch.next(), Some('l' | 'r')).then_some(()).filter(|_| ch.all(|c| c.is_ascii_digit())).map(|_| tail)
}

/// The part without its side or extra number: `hand_l2` → `hand`, `tail_2` → `tail`.
pub(super) fn stem(r: &str) -> &str {
    if side(r).is_some() {
        return r.rsplit_once('_').map(|x| x.0).unwrap_or(r);
    }
    match r.rsplit_once('_') {
        Some((h, t)) if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) => h,
        _ => r,
    }
}

/// The extra number past the standard pair, if any (`hand_l2` → 2).
fn extra(r: &str) -> Option<u32> {
    let t = r.rsplit_once('_')?.1.trim_start_matches(['l', 'r']);
    t.parse().ok()
}

/// The limb class reach rows and verbs key on.
pub fn limb_class(r: &str) -> &'static str {
    match stem(r) {
        "hand" | "fingers" | "wrist" | "forearm" => "hand",
        "foot" | "ankle" | "shin" | "calf" => "foot",
        "knee" | "thigh" => "knee",
        "elbow" | "upper_arm" => "elbow",
        "head" | "face" => "head",
        "shoulder" => "shoulder",
        "back" => "back",
        "chest" => "chest",
        "waist" => "hip",
        _ => "other",
    }
}

fn is_leg(r: &str) -> bool {
    matches!(stem(r), "foot" | "ankle" | "shin" | "calf" | "knee" | "thigh")
}

fn arm_chain(s: &str) -> [String; 4] {
    [format!("hand_{s}"), format!("wrist_{s}"), format!("forearm_{s}"), format!("fingers_{s}")]
}

fn leg_chain(s: &str) -> [String; 4] {
    [format!("foot_{s}"), format!("ankle_{s}"), format!("shin_{s}"), format!("calf_{s}")]
}

pub(super) fn region_words(r: &str) -> String {
    let s = match side(r).and_then(|x| x.chars().next()) {
        Some('l') => "left ",
        Some('r') => "right ",
        _ => "",
    };
    let n = extra(r).map(|n| format!(" ({n})")).unwrap_or_default();
    format!("{s}{}{n}", stem(r).replace('_', " "))
}

/// Just the side of a region: "left", "right", "left (2)", or "".
pub fn side_words(r: &str) -> String {
    let s = match side(r).and_then(|x| x.chars().next()) {
        Some('l') => "left",
        Some('r') => "right",
        _ => "",
    };
    match extra(r) {
        Some(n) if s.is_empty() => format!("({n})"),
        Some(n) => format!("{s} ({n})"),
        None => s.to_string(),
    }
}

/// A body's own part in words: its label, sided like a rig region.
pub fn part_words(b: &Body, r: &str) -> String {
    match b.part(r) {
        Some(x) => {
            let s = match side(r).and_then(|x| x.chars().next()) {
                Some('l') => "left ",
                Some('r') => "right ",
                _ => "",
            };
            let n = extra(r).map(|n| format!(" ({n})")).unwrap_or_default();
            format!("{s}{}{n}", x.label)
        }
        None => region_words(r),
    }
}

/// The limb class of a region on this body: its own part's class, or the rig's.
pub fn class_of(b: &Body, r: &str) -> &'static str {
    match b.part(r).and_then(|x| x.class.as_deref()) {
        Some(c) => match c {
            "hand" => "hand",
            "foot" => "foot",
            "knee" => "knee",
            "elbow" => "elbow",
            "head" => "head",
            "shoulder" => "shoulder",
            "back" => "back",
            "chest" => "chest",
            "hip" => "hip",
            _ => "other",
        },
        None if b.part(r).is_some() => "other",
        None => match super::rig::of(b).and_then(|g| g.class(r)) {
            Some("foot") => "foot",
            Some("hand") => "hand",
            Some("head") => "head",
            Some("knee") => "knee",
            Some(_) => "other",
            None => limb_class(r),
        },
    }
}

// ───────────────────────── gated tiers ─────────────────────────

/// Refusals no one can wave through, the GM included: the gated tiers' checks
/// (Kyma's settings, the scene's declaration, adult marks, a body kept out).
/// What Kyma says when a gated word is named and the game isn't tracking it:
/// the gate is off, the scene doesn't declare it, or a body isn't adult. Never
/// "you don't have that" and never a nearby spot instead (D-301).
pub const NOT_TRACKED: &str = "Kyma isn't tracking that in this game";

/// The unwavable set (Erah rulings 2026-11-29): the four gated tiers' checks
/// (`tier-off`, `not-in-scene`, `not-adult`, `kept-out`), the
/// physics-capacity rungs (`over-edge`, the depth and width twins), and a
/// character's own card (`profile-block`). Six entries — the four gates plus
/// the two wave1 additions. What the GM's force lever may set aside is this
/// set's complement: social refusals. Capacity is not social, and a person's
/// no is not the table's to spend.
pub const HARD: [&str; 6] = ["tier-off", "not-in-scene", "not-adult", "kept-out", "over-edge", "profile-block"];

/// The physics-capacity refusals beside the gated tiers' four (Erah ruling
/// 2026-11-29 12:59 PT, `decision/kyma-adult-physics-refusals-hard-2026-11-29`):
/// depth past declared capacity x elasticity, insertion width past an opening's
/// usable width. If it does not fit, or forcing it would be extremely painful,
/// no hand-wave: the force lever returns the waived set MINUS these.
pub const PHYSICS: [&str; 1] = ["over-edge"];

pub fn is_hard(reason: &str) -> bool {
    HARD.contains(&reason)
}

/// Is this refusal physics truth rather than a social one the table may wave.
pub fn is_physics(reason: &str) -> bool {
    PHYSICS.contains(&reason)
}

/// The consent-sensitive act classes the engine knows (T7). A card may deny
/// any of them; a class no card denies is engine-silent (no-limits authoring).
/// Further classes are the packs' and the cards' to coin, read the same way.
///
/// `forced-orgasm` is declared but not yet produced by the engine: wave1's
/// `consent_class` only yields `non-consent-touch` (a judged intimate contact).
/// The class is wired at the threshold site when T3's ladder-threshold orgasm
/// action lands — until then a card's `forced-orgasm` deny is carried and
/// printed but blocks nothing the engine can currently fire. When it is wired,
/// the class joins `PRODUCED_CLASSES` so a card's spelling canonicalizes too.
pub const CONSENT_CLASSES: [&str; 2] = ["non-consent-touch", "forced-orgasm"];

/// The classes the engine produces today (wave1: the judged intimate contact
/// alone). The port canonicalizes a card's word for one of these, so the card
/// and the gate always meet (`Non-Consent Touch` and `non-consent-touch` are
/// the same class); a word naming nothing the engine can enforce is carried
/// exactly as the card wrote it.
pub const PRODUCED_CLASSES: [&str; 1] = ["non-consent-touch"];

/// The classes the engine knows but does not yet produce, each with the words
/// that say who owes the action (PR #41 review, MED: deferred, not silently
/// missing). A class may be deferred — the spec sequences the ladder machinery
/// that would fire it after wave1 — but it may not be *quietly* deferred: every
/// entry of `CONSENT_CLASSES` must be either in `PRODUCED_CLASSES` or here, and
/// `physics_tests::every_consent_class_is_either_enforced_or_records_why_it_is_not`
/// holds that shut. A card's word for a deferred class is therefore always
/// carried and always printed as such to the table, never read as a block.
pub const DEFERRED_CLASSES: [(&str, &str); 1] = [(
    "forced-orgasm",
    "deferred to T3: the orgasm engine-action fires only from a threshold-crossed ladder built by judged contacts (spec §7, open flag 6), so its consent check rides that threshold site",
)];

/// Why this class is not enforced yet, if it is a deferred one: the table's
/// words beside a carried deny. `None` for a class the engine enforces today
/// and for a word no class covers.
pub fn deferred_note(class: &str) -> Option<&'static str> {
    let s = pack::slugify(class);
    DEFERRED_CLASSES.iter().find(|(c, _)| pack::slugify(c) == s).map(|(_, why)| *why)
}

/// A class word as the engine reads it: the canonical spelling of a produced
/// class for any word that names it (`slugify` maps every separator to `_`, so
/// the two spellings would otherwise never match and the `profile-block`
/// refusal could never fire), the slug of the word otherwise.
pub fn consent_class_word(w: &str) -> String {
    let s = pack::slugify(w);
    PRODUCED_CLASSES
        .iter()
        .find(|c| pack::slugify(c) == s)
        .map(|c| (*c).to_string())
        .unwrap_or(s)
}

/// The table's words beside a card's deny-set (the block's `Holds to:` line).
/// A class the engine enforces today is named plain; a class the engine knows
/// but does not yet produce (`forced-orgasm`, waiting on T3's ladder-threshold
/// orgasm action) says so, and says who owes the action (`deferred_note`), and
/// a word no class covers is marked as the card's own. The GM must never read a
/// carried word as a block the engine can fire.
pub fn denies_words(denies: &[String]) -> String {
    denies
        .iter()
        .map(|d| {
            if PRODUCED_CLASSES.contains(&d.as_str()) {
                d.clone()
            } else if CONSENT_CLASSES.iter().any(|c| pack::slugify(c) == *d) {
                match deferred_note(d) {
                    Some(why) => format!("{d} (carried; the engine has no action for it yet) — {why}"),
                    None => format!("{d} (carried; the engine has no action for it yet)"),
                }
            } else {
                format!("{d} (the card's own words)")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What an intimate contact between two different bodies is, if it is a
/// consent-sensitive act class (T7): one body doing an intimate contact to
/// another. Their own body, their own call — that is never the non-consent
/// class, and a contact with nothing gated or inside about it is ordinary.
///
/// The `on_other` flag is the ruling made concrete: a character's own insert
/// of a gated part (`id == b.id`) is never consent-checked, because their own
/// body is their own call (Erah 2026-11-29). That is intentional for
/// self-insert of a gated part, not an oversight.
fn consent_class(kind: Kind, gated: Option<&str>, on_other: bool) -> Option<&'static str> {
    (on_other && (kind == Kind::Inside || gated.is_some())).then_some("non-consent-touch")
}

/// The card's no, engine-assisted (T7, Erah ruling 2026-11-29): what this
/// body's card denies, no one narrates around. The age gate still precedes
/// this everywhere — it is called after `tier_check`, never before. Words are
/// refusal-with-options: the no names what is open instead, and says nothing
/// about anyone's age or body.
pub fn consent_check(on: &Body, class: &str, by: &Body) -> Result<(), Refusal> {
    if !on.denies(class) {
        return Ok(());
    }
    Err(no("profile-block", format!("{} won't have that from {}: they turn away from {}'s hands. Ask, wait, or let it go — their own hands are another thing", on.name, by.name, by.name)))
}

/// The gated family a body's part is in, if it is in one.
pub fn gated_part(b: &Body, id: &str) -> Option<String> {
    b.part(id).filter(|x| x.tier.is_some()).map(|x| x.family.clone())
}

/// The gated family an item is in, if it is in one.
pub fn gated_item(def: Option<&Item>) -> Option<String> {
    let f = def?.family.as_ref()?;
    match pack::base().family(f) {
        Some(x) if x.tier.is_none() => None,
        // A family no loaded pack declares is gated: undeclared is never permission.
        _ => Some(f.clone()),
    }
}

/// May this gated family involve these bodies here and now. Every body in it
/// must be marked adult and not kept out; the scene must declare the family;
/// Kyma's settings must allow gated tiers at all.
pub fn tier_check(state: &State, family: &str, bodies: &[&Body], _what: &str) -> Result<(), Refusal> {
    // The words are the same whichever check fails, and about the game, never
    // about anyone's body or age (D-301): the reason code carries the rest.
    if !state.adult_ok {
        return Err(no("tier-off", NOT_TRACKED));
    }
    if !state.scene.families.iter().any(|f| f == family) {
        return Err(no("not-in-scene", NOT_TRACKED));
    }
    for b in bodies {
        if !b.adult {
            return Err(no("not-adult", NOT_TRACKED));
        }
        if state.scene.out.contains(&b.id) {
            return Err(no("kept-out", NOT_TRACKED));
        }
    }
    Ok(())
}

/// Check every gated thing a claim involves at once, for every body in it.
fn gate_all(state: &State, families: &[Option<String>], bodies: &[&Body], what: &str) -> Result<Option<String>, Refusal> {
    let mut first = None;
    for f in families.iter().flatten() {
        tier_check(state, f, bodies, what)?;
        first.get_or_insert_with(|| f.clone());
    }
    Ok(first)
}

/// Is this part shown and usable here (the block lists only these).
pub fn in_play(state: &State, b: &Body, id: &str) -> bool {
    match gated_part(b, id) {
        None => true,
        Some(f) => tier_check(state, &f, &[b], "").is_ok(),
    }
}

/// Words for a verb's classes, for item effects' blocks.
fn classes(v: &str) -> &'static [&'static str] {
    match v {
        "grab" | "hold" | "seize" | "grip" | "pin" => &["contact", "grip"],
        "touch" | "caress" | "lean" | "stand_on" | "rest" | "brace" => &["contact", "touch"],
        "insert" => &["contact", "insert"],
        "tie" | "leash" => &["contact", "tie"],
        "step" | "move" | "climb" | "vault" | "mantle" | "jump" | "dodge" | "roll" => &["move"],
        _ => &["strike"],
    }
}

/// An item worn on this body that refuses `verb` on `part` (`act`: the wearer
/// using it; `receive`: someone else using it). A cage, cuffs, a gag.
fn effect_block(b: &Body, part: &str, verb: &str, side_: &str) -> Option<Refusal> {
    let p = pack::base();
    for w in &b.worn {
        let Some(def) = p.item(&w.item) else { continue };
        for e in &def.effects {
            for bl in &e.blocks {
                if bl.side != "both" && bl.side != side_ {
                    continue;
                }
                let verb_hit = bl.verbs.iter().any(|x| x == "*" || x == verb || classes(verb).contains(&x.as_str()));
                let part_hit = if bl.parts.is_empty() {
                    part.is_empty() || w.covering().contains(&part)
                } else {
                    bl.parts.iter().any(|x| part.is_empty() || x == stem(part) || b.part(part).is_some_and(|q| &q.def == x))
                };
                if verb_hit && part_hit {
                    let say = bl.say.replace("{who}", &b.name).replace("{item}", &w.label);
                    return Some(no(&bl.reason, say));
                }
            }
        }
    }
    None
}

/// Does this body's part make or take a contact mode (`insert`).
fn gives(b: &Body, part: &str, mode: &str) -> bool {
    b.part(part).is_some_and(|x| x.gives.iter().any(|m| m == mode))
}

fn accepts(b: &Body, part: &str, mode: &str) -> bool {
    b.part(part).is_some_and(|x| x.accepts.iter().any(|m| m == mode))
}

pub fn says(r: &str) -> String {
    region_words(r)
}

/// A limb named loosely ("hand", "right foot", "foot_l") on this body. An
/// unsided limb takes the side that's free, the right first.
fn limb_of(state: &State, b: &Body, p: &Pack, arg: &str) -> Result<String, Refusal> {
    let a = limb_any(state, b, p, arg)?;
    // A gated part is named only where its family is in play for this body.
    if let Some(f) = gated_part(b, &a) {
        tier_check(state, &f, &[b], &part_words(b, &a))?;
    }
    Ok(a)
}

/// As `limb_of`, without the gated tiers' check (letting go is always allowed).
fn limb_any(state: &State, b: &Body, p: &Pack, arg: &str) -> Result<String, Refusal> {
    let a = arg.trim().to_lowercase().replace([' ', '-'], "_");
    let a = a.replace("right_", "").replace("left_", "") + if arg.to_lowercase().contains("left") { "_l" } else if arg.to_lowercase().contains("right") { "_r" } else { "" };
    let a = match a.as_str() {
        "feet" => "foot".to_string(),
        "hands" => "hand".to_string(),
        "knees" => "knee".to_string(),
        "fist" => "hand".to_string(),
        x => x.to_string(),
    };
    // A body on another rig acts with what it has: "hand" is its first free
    // grip (a tentacle, a claw), else what it holds with (jaws, coils);
    // "foot" is what kicks (a hind paw, a talon).
    if super::rig::of(b).is_some() && matches!(a.as_str(), "hand" | "foot") && !b.has(p, &a) {
        let mut can = if a == "hand" { super::rig::grips(b) } else { super::rig::by_class(b, "foot") };
        if can.is_empty() && a == "hand" {
            can = super::rig::holds(b);
        }
        let what = if a == "hand" { "grip" } else { "kick" };
        return can.iter().find(|g| limb_free(state, b, p, g).is_ok()).or(can.first()).cloned().ok_or_else(|| no(&format!("no-{what}"), format!("{} has nothing to {what} with", b.name)));
    }
    // One of the body's own parts, by id or by what the card calls it.
    let a = match b.parts.iter().find(|x| x.id == a || pack::slugify(&x.label) == a) {
        Some(x) => x.id.clone(),
        None => part_by_word(b, &a).unwrap_or(a),
    };
    if b.has(p, &a) {
        return Ok(a);
    }
    let pick = |s: &str| format!("{a}_{s}");
    if b.has(p, &pick("r")) {
        for s in ["r", "l"] {
            if limb_free(state, b, p, &pick(s)).is_ok() {
                return Ok(pick(s));
            }
        }
        return Ok(pick("r"));
    }
    Err(no("no-such-region", format!("there's no \"{arg}\" on a body")))
}

/// A part named by any word its pack gives it (`aka`: the card's words, slang,
/// pet names), sided like the rest: "left <word>" is `<def>_l`. Words are
/// the pack's; the engine only matches them.
fn part_by_word(b: &Body, a: &str) -> Option<String> {
    let (st, sd) = match side(a) {
        Some(s) => (stem(a), Some(s)),
        None => (a, None),
    };
    let rig = pack::base();
    for x in &b.parts {
        let Some(def) = rig.family(&x.family).and_then(|f| f.parts.iter().find(|d| d.id == x.def)) else { continue };
        if !def.aka.iter().any(|w| pack::slugify(w) == st) {
            continue;
        }
        let id = match sd {
            Some(s) => format!("{}_{s}", x.def),
            None => x.def.clone(),
        };
        if b.part(&id).is_some() {
            return Some(id);
        }
        // Unsided, paired: the def, and the caller picks the free side.
        if sd.is_none() && b.parts.iter().any(|y| y.def == x.def && y.id != y.def) {
            return Some(x.def.clone());
        }
    }
    // A part every body has, by its label or its pack's words.
    for f in rig.all_families().into_iter().filter(|f| f.default) {
        for d in &f.parts {
            if pack::slugify(&d.label) == st || d.aka.iter().any(|w| pack::slugify(w) == st) {
                return Some(match (d.paired, sd) {
                    (true, Some(s)) => format!("{}_{s}", d.id),
                    _ => d.id.clone(),
                });
            }
        }
    }
    None
}

/// Why this limb can't act right now, if it can't.
pub fn limb_free(state: &State, b: &Body, p: &Pack, limb: &str) -> Result<(), Refusal> {
    let who = &b.name;
    let w = region_words(limb);
    if let Some(wd) = super::wounds::zone_of(limb).and_then(|z| b.wounds.iter().find(|x| x.zone == z && super::wounds::crippled(x))) {
        return Err(no("limb-crippled", format!("{who}'s {} is crippled ({}); it will not do that until it mends", super::wounds::zone_words(&wd.zone), wd.label)));
    }
    if b.base(p) == "pinned" && is_leg(limb) {
        let by = state.pinned_by(&b.id).map(|c| state.name(&c.from)).unwrap_or_else(|| "someone".into());
        return Err(no("pinned-legs-trapped", format!("{who} is pinned down by {by}; their legs can't move freely")));
    }
    // A support limb can come off the ground while another still holds them up.
    let support = b.support(p);
    if support.iter().any(|s| s == limb) && support.len() < 2 {
        return Err(no("support-limb-committed", format!("{who}'s {w} is all that holds them up ({}); change posture first", posture_words(b, p))));
    }
    if let Some(s) = side(limb) {
        let chain: Vec<String> = if limb_class(limb) == "hand" { arm_chain(s).to_vec() } else if is_leg(limb) { leg_chain(s).to_vec() } else { vec![limb.to_string()] };
        if let Some(c) = state.onto(&b.id).find(|c| matches!(c.kind, Kind::Holds) && c.region.as_ref().is_some_and(|r| chain.contains(r))) {
            return Err(no("limb-held", format!("{} is holding {who}'s {}", state.name(&c.from), region_words(c.region.as_deref().unwrap_or(limb)))));
        }
        if limb_class(limb) == "hand" {
            if let Some(m) = b.worn.iter().find(|x| pack::base().item(&x.item).is_some_and(|i| i.binds) && x.region.starts_with("wrist")) {
                return Err(no("limb-bound", format!("{who}'s wrists are bound ({})", m.label)));
            }
        }
        if let Some((r, t)) = chain.iter().find_map(|r| state.ties_on(&b.id).find(|t| t.holds(b, r)).map(|t| (r, t))) {
            return Err(no("limb-bound", format!("{who}'s {} is tied to {}", region_words(r), end_words(state, other_end(t, &b.id, r)))));
        }
    }
    if side(limb).is_none() {
        if let Some(t) = state.ties_on(&b.id).find(|t| t.holds(b, limb)) {
            return Err(no("limb-bound", format!("{who}'s {} is tied to {}", region_words(limb), end_words(state, other_end(t, &b.id, limb)))));
        }
    }
    if let Some(r) = effect_block(b, limb, "*", "act") {
        return Err(r);
    }
    if let Some(h) = b.holding(limb) {
        return Err(no("hand-full", format!("{who}'s {w} holds the {} (strike with it, or drop or sheathe it first)", h.label)));
    }
    // A foot standing on a floor or ledge is just standing; it can still kick or sweep.
    if let Some(c) = state.from(&b.id).find(|c| c.limb == limb && !(limb_class(limb) == "foot" && matches!(c.kind, Kind::FootOn) && !c.pin && c.to.starts_with("anchor:"))) {
        let what = if c.pin { "pinning" } else { "on" };
        return Err(no("limb-committed", format!("{who}'s {w} is {what} {} (release it first)", state.name(&c.to))));
    }
    Ok(())
}

/// A support limb put to use comes off the ground: the posture says so.
fn lift(b: &Body, p: &Pack, limb: &str, ev: &mut Vec<Event>) {
    if b.support(p).iter().any(|s| s == limb) {
        let mut lifted = b.lifted.clone();
        lifted.push(limb.to_string());
        ev.push(Event::Posture { id: b.id.clone(), slug: b.posture.clone(), lifted, custom: b.custom.clone() });
    }
}

pub fn posture_words(b: &Body, p: &Pack) -> String {
    if let Some(c) = &b.custom {
        return format!("{c} [freeform]");
    }
    let label = match super::rig::of(b) {
        Some(_) => super::rig::posture_def(b, &b.posture).map(|x| x.label),
        None => p.posture(&b.posture).map(|x| x.label.clone()),
    }
    .unwrap_or_else(|| b.posture.replace('_', " "));
    if b.lifted.is_empty() {
        label
    } else {
        format!("{label}, {} lifted", b.lifted.iter().map(|r| region_words(r)).collect::<Vec<_>>().join(" and "))
    }
}

// ───────────────────────── spots ─────────────────────────

/// Where a word named on a body landed: the limb or region that does the
/// holding, and the finer spot in it, if the word named one (D-299).
pub(super) struct Place {
    pub(super) region: String,
    /// A defined spot's id (`collarbone_l`), or the finer phrase the player
    /// used when it fell back to the nearest parent (`upper_chest`).
    pub(super) spot: Option<String>,
}

const FILLER: [&str; 9] = ["the", "a", "an", "her", "his", "their", "its", "my", "your"];

/// A phrase as tokens, its side taken out: `("left", ["collar", "bone"])`.
fn phrase(word: &str) -> (Option<char>, Vec<String>) {
    let slug = pack::slugify(word);
    let mut side = None;
    let mut out = Vec::new();
    for t in slug.split('_').filter(|t| !t.is_empty()) {
        match t {
            "left" | "l" => side = side.or(Some('l')),
            "right" | "r" => side = side.or(Some('r')),
            _ => out.push(t.to_string()),
        }
    }
    (side, out)
}

/// Does any run of the phrase's tokens spell a gated word of a loaded pack.
/// Such a phrase is the pack's to answer, never the base spots'.
fn names_gated(tokens: &[String]) -> bool {
    let words = pack::gated_words();
    !words.is_empty() && (0..tokens.len()).any(|i| (i + 1..=tokens.len()).any(|j| words.contains(&tokens[i..j].join("_"))))
}

/// The spot a run of tokens names, with the filler and a plural taken off.
fn spot_in(tokens: &[String]) -> Option<&'static pack::SpotDef> {
    let base = pack::base();
    let plain: Vec<&str> = tokens.iter().map(String::as_str).filter(|t| !FILLER.contains(t)).collect();
    let mut tries = vec![tokens.join("_"), plain.join("_")];
    if let Some(last) = plain.last().filter(|l| l.len() > 3 && l.ends_with('s')) {
        let mut singular = plain.clone();
        singular.pop();
        singular.push(&last[..last.len() - 1]);
        tries.push(singular.join("_"));
    }
    tries.iter().find_map(|t| base.spot_named(t))
}

/// A word naming a place on a body, for a target (touch, hold, strike): the
/// body's own parts and regions first, as ever; then a spot every humanoid
/// has; then the nearest parent the word names ("upper chest" is the chest,
/// the finer word kept). A gated word the game isn't tracking refuses in
/// neutral words and records nothing, and is never read as anything near it.
pub(super) fn place_of(state: &State, b: &Body, p: &Pack, word: &str) -> Result<Place, Refusal> {
    match limb_of(state, b, p, word) {
        Ok(region) => return Ok(Place { region, spot: None }),
        Err(e) if is_hard(&e.reason) => return Err(e),
        Err(_) => {}
    }
    let (side, tokens) = phrase(word);
    if names_gated(&tokens) {
        return Err(no("no-such-region", NOT_TRACKED));
    }
    let unknown = || no("no-such-region", format!("Kyma isn't tracking a \"{word}\" in this game, so it can't be touched, held or moved here"));
    // The sided region a spot sits in on this body, if it has it.
    let in_body = |within: &str| -> Option<String> {
        let paired = pack::base().regions.iter().any(|r| r.id == within && r.paired);
        if !paired {
            return b.has(p, within).then(|| within.to_string());
        }
        let order: Vec<char> = match side {
            Some(s) => vec![s],
            None => vec!['r', 'l'],
        };
        order.into_iter().map(|s| format!("{within}_{s}")).find(|r| b.has(p, r))
    };
    let spot_hit = |d: &pack::SpotDef| -> Option<Place> {
        let region = in_body(&d.within)?;
        let id = match (d.paired, side_of(&region)) {
            (true, Some(s)) => format!("{}_{s}", d.id),
            (true, None) => format!("{}_{}", d.id, side.unwrap_or('r')),
            _ => d.id.clone(),
        };
        Some(Place { region, spot: Some(id) })
    };
    if super::rig::of(b).is_none() {
        if let Some(h) = spot_in(&tokens).and_then(spot_hit) {
            return Ok(h);
        }
    }
    // Nearest parent: the longest run of the phrase that names a spot or a
    // region, the earliest first.
    for len in (1..=tokens.len()).rev() {
        for i in 0..=tokens.len() - len {
            let run = &tokens[i..i + len];
            if super::rig::of(b).is_none() {
                if let Some(h) = spot_in(run).and_then(spot_hit) {
                    return Ok(h);
                }
            }
            let arg = format!("{}{}", side.map(|s| if s == 'l' { "left " } else { "right " }).unwrap_or(""), run.join(" "));
            if let Ok(region) = limb_any(state, b, p, &arg) {
                if gated_part(b, &region).is_none() && tokens.len() > run.len() {
                    return Ok(Place { region, spot: Some(tokens.join("_")) });
                }
            }
        }
    }
    Err(unknown())
}

/// The side letter of a region id (`hand_l` is `l`), if it has one.
fn side_of(r: &str) -> Option<char> {
    side(r).and_then(|x| x.chars().next())
}

/// A spot in words: "left collarbone", or the finer phrase kept ("upper chest").
pub fn spot_words(spot: &str) -> String {
    match pack::base().spot(stem(spot)) {
        Some(d) => {
            let s = match side_of(spot) {
                Some('l') => "left ",
                Some('r') => "right ",
                _ => "",
            };
            format!("{s}{}", d.label)
        }
        None => spot.replace('_', " "),
    }
}

/// A target: `Bram.wrist_l`, `Bram's left wrist`, `Bram`, or a thing in the room (`wall`).
enum Target {
    /// `spot` is the finer place within `region` that was named, if one was.
    Body { id: String, region: Option<String>, spot: Option<String> },
    Anchor(String),
}

fn target_of(state: &State, p: &Pack, arg: &str) -> Result<Target, Refusal> {
    let a = arg.trim();
    let (who, region) = match a.split_once('.') {
        Some((w, r)) => (w.trim(), Some(r.trim())),
        None => match a.split_once("'s ") {
            Some((w, r)) => (w.trim(), Some(r.trim())),
            None => (a, None),
        },
    };
    if let Some(id) = resolve(state, who) {
        let (region, spot) = match region {
            Some(r) => {
                let b = state.body(&id).expect("resolved");
                let place = place_of(state, b, p, r)?;
                (Some(place.region), place.spot)
            }
            None => (None, None),
        };
        return Ok(Target::Body { id, region, spot });
    }
    let thing = state::anchor_name(a);
    if thing.is_empty() || thing.len() > 40 {
        return Err(no("unknown-target", format!("nobody here is called \"{a}\"")));
    }
    // A capitalized name nobody has is a person who isn't here, not furniture.
    if a.chars().next().is_some_and(char::is_uppercase) && !state.anchors.iter().any(|x| x.eq_ignore_ascii_case(&thing)) {
        return Err(no("unknown-target", format!("nobody here is called \"{a}\"")));
    }
    Ok(Target::Anchor(thing))
}

fn row_blocks(p: &Pack, actor: &Body, limb: &str, target: Option<&Body>, region: Option<&str>) -> Option<Refusal> {
    let base = actor.base(p);
    let class = limb_class(limb);
    for row in &p.reach {
        if !row.actor.iter().any(|a| a == base) || row.limb != class {
            continue;
        }
        if let Some(h) = &row.target_height {
            match target {
                Some(t) if t.height(p) == h => {}
                _ => continue,
            }
        }
        if !row.regions.is_empty() && !region.is_some_and(|r| row.regions.iter().any(|x| x == stem(r))) {
            continue;
        }
        return (row.verdict == "no").then(|| no(&row.reason, format!("{}: {}", actor.name, row.say)));
    }
    None
}

pub(super) fn hands_free(state: &State, b: &Body, p: &Pack) -> Vec<String> {
    super::rig::grips(b).into_iter().filter(|h| limb_free(state, b, p, h).is_ok()).collect()
}

/// How far a limb reaches to take hold: a part's own `reach` (a long
/// tentacle's), else within arm's reach.
fn reach_of(b: &Body, limb: &str) -> Range {
    b.part(limb).and_then(|x| x.attrs.get("reach")).and_then(|w| Range::parse(w)).unwrap_or(Range::Adjacent).max(Range::Adjacent)
}

/// An item no pack has is not guessed into the record (slice 2b): the claim waits as a
/// pending item the person can accept into their own pack. Something the body already
/// holds or wears under that name is not new. A name that is a gated word is never an
/// item here, in neutral words, like any gated word the game isn't tracking.
fn new_item(state: &State, b: &Body, slug: &str, label: &str, def: Option<&Item>) -> Result<(), Refusal> {
    if def.is_some() || b.held.iter().any(|h| h.item == slug) || b.worn.iter().any(|w| w.item == slug) {
        return Ok(());
    }
    if names_gated(&phrase(label).1) {
        return Err(no("tier-off", NOT_TRACKED));
    }
    // Declined, it stays narration: not held again, said in the same plain words.
    if state.item_notes.iter().rev().find(|n| n.slug == slug).is_some_and(|n| n.state == "declined") {
        return Err(no("not-tracked", NOT_TRACKED));
    }
    Err(no(super::items::REASON, format!("\"{label}\" is new to Kyma: accept it to add it to your own items, or leave it as narration")))
}

fn named_item(p: &Pack, name: &str) -> (String, String, Option<&'static Item>) {
    match pack::base().item_named(name) {
        Some(i) => (i.slug.clone(), i.label.clone(), Some(i)),
        None => {
            let _ = p;
            (pack::slugify(name), name.trim().to_string(), None)
        }
    }
}

fn and_list(xs: &[String]) -> String {
    match xs {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// A worn piece: where it usually goes, a garment covers all it covers (both
/// feet for boots) at its layer; anywhere else it covers just that spot.
fn piece(def: Option<&Item>, item: String, label: String, region: String, weird: bool) -> Worn {
    match def {
        Some(d) if d.layer.is_some() && d.usual == region => Worn { item, label, region, weird, covers: d.covers.clone(), layer: d.layer, down: false },
        _ => Worn { item, label, region, weird, covers: vec![], layer: None, down: false },
    }
}

/// The thing a body hangs or climbs by its own hands, if it does.
fn hanging_on(state: &State, b: &Body) -> Option<String> {
    if !matches!(b.posture.as_str(), "hanging" | "climbing") {
        return None;
    }
    state.from(&b.id).find(|c| limb_class(&c.limb) == "hand" && c.anchor().is_some()).and_then(|c| c.anchor().map(str::to_string))
}

/// The ends a tie claim names: `Name.wrist_l`, `Name's collar`, `Name.wrists`
/// (both), the actor's own part or worn/held thing, or a thing in the room.
/// `target`: the far end, where a bare thing is furniture; the tied end must
/// be a part or an item (a bare thing tied to nothing is just where it is).
fn ends_of(state: &State, p: &Pack, b: &Body, arg: &str, target: bool) -> Result<Vec<End>, Refusal> {
    let a = arg.trim().trim_start_matches("the ").trim();
    let split = a.split_once('.').or_else(|| a.split_once("'s "));
    let (owner, rest) = match split.and_then(|(w, r)| resolve(state, w.trim()).map(|id| (id, r.trim().to_string()))) {
        Some((id, r)) => (Some(id), r),
        None => match resolve(state, a) {
            Some(id) => (Some(id), String::new()),
            None => (None, a.to_string()),
        },
    };
    let t = owner.as_deref().and_then(|id| state.body(id)).unwrap_or(b);
    let body_end = |part: Option<String>, item: Option<String>| End { to: t.id.clone(), part, item };
    if owner.is_some() && rest.is_empty() {
        // A whole person: tied at the waist.
        return Ok(vec![body_end(Some("waist".into()), None)]);
    }
    let r = rest.to_lowercase().replace([' ', '-'], "_");
    // A pair named as a plural: both sides.
    let pair = match r.as_str() {
        "wrists" => Some("wrist"),
        "ankles" => Some("ankle"),
        "hands" => Some("hand"),
        "feet" => Some("foot"),
        "knees" => Some("knee"),
        "thighs" => Some("thigh"),
        "elbows" => Some("elbow"),
        _ => None,
    };
    if let Some(stem) = pair {
        return Ok(["l", "r"].iter().map(|s| body_end(Some(format!("{stem}_{s}")), None)).collect());
    }
    let (slug, _, _) = named_item(p, &rest);
    if t.worn.iter().any(|w| w.item == slug) || t.held.iter().any(|h| h.item == slug) {
        return Ok(vec![body_end(None, Some(slug))]);
    }
    match limb_any(state, t, p, &rest) {
        Ok(part) => Ok(vec![body_end(Some(part), None)]),
        Err(e) if owner.is_some() => Err(no("no-such-region", format!("{} has no \"{rest}\" (a part, or something they wear or hold): {}", t.name, e.say))),
        Err(_) if !target => Err(no("bad-claim", format!("tie what? Name a part or something worn or held, like Name.wrist_l or Name.collar (not \"{rest}\")"))),
        Err(_) => match target_of(state, p, &rest)? {
            Target::Anchor(x) => Ok(vec![End { to: format!("anchor:{}", state::anchor_name(&x)), part: None, item: None }]),
            Target::Body { id, region, .. } => Ok(vec![End { to: id, part: region, item: None }]),
        },
    }
}

/// The far end of a tie from this body's part.
fn other_end<'a>(t: &'a Attachment, id: &str, region: &str) -> &'a End {
    if t.what.to == id && (t.what.part.as_deref() == Some(region) || t.what.item.is_some()) { &t.to } else { &t.what }
}

/// One end in words: "the post", "Vol's left wrist", "Vol's collar".
pub fn end_words(state: &State, e: &End) -> String {
    if let Some(a) = e.anchor() {
        return format!("the {a}");
    }
    let name = state.name(&e.to);
    match (&e.part, &e.item) {
        (Some(r), _) => format!("{name}'s {}", state.body(&e.to).map(|b| part_words(b, r)).unwrap_or_else(|| region_words(r))),
        (None, Some(i)) => format!("{name}'s {}", pack::base().item(i).map(|x| x.label.clone()).unwrap_or_else(|| i.replace('_', " "))),
        _ => name,
    }
}

/// Reach and the gates for tying or untying these two ends.
fn check_reach_and_gates(state: &State, b: &Body, what: &End, to: &End) -> Result<(), Refusal> {
    let mut bodies: Vec<&Body> = vec![b];
    let mut fams = Vec::new();
    for e in [what, to] {
        let Some(id) = e.body() else { continue };
        let Some(t) = state.body(id) else { return Err(no("unknown-target", format!("nobody here is called \"{id}\""))) };
        if t.id != b.id {
            let range = state.range(&b.id, &t.id);
            if range > Range::Adjacent {
                return Err(no("out-of-reach", format!("{} is {} from {}; step closer first", t.name, range.word(), b.name)));
            }
            if !bodies.iter().any(|x| x.id == t.id) {
                bodies.push(t);
            }
        }
        fams.push(e.part.as_deref().and_then(|r| gated_part(t, r)));
        fams.push(e.item.as_deref().and_then(|i| gated_item(pack::base().item(i))));
    }
    gate_all(state, &fams, &bodies, "that").map(|_| ())
}

/// Can this actor tie these two ends: reach, gates, and what's worn there.
fn check_tie(state: &State, b: &Body, what: &End, to: &End, v: &str) -> Result<(), Refusal> {
    check_reach_and_gates(state, b, what, to)?;
    if let Some(t) = [what, to].into_iter().filter_map(|e| state.body(e.body()?)).find(|t| super::rig::no_hold(t)) {
        return Err(no("nothing-to-hold", format!("{} is a {}; there's nothing to tie", t.name, super::rig::swarm_words(t).unwrap_or_else(|| "swarm".into()))));
    }
    for e in [what, to] {
        let (Some(id), Some(r)) = (e.body(), e.part.as_deref()) else { continue };
        let t = state.body(id).expect("checked");
        if let Some(x) = effect_block(t, r, v, if t.id == b.id { "act" } else { "receive" }) {
            return Err(x);
        }
    }
    Ok(())
}

/// Does this argument name a body here (`Bram`, `Bram.thigh_l`, `Bram's lap`).
fn body_named(state: &State, arg: &str) -> bool {
    let a = arg.trim();
    let who = a.split_once('.').map(|x| x.0).or_else(|| a.split_once("'s ").map(|x| x.0)).unwrap_or(a);
    resolve(state, who).is_some()
}

/// The worn piece a claim names: the actor's own, or `from=Name`'s.
fn worn_piece<'a>(state: &'a State, b: &'a Body, c: &Claim) -> Option<(&'a Body, &'a Worn)> {
    let arg0 = c.args.first().map(String::as_str).unwrap_or("");
    let t = match keyed(&c.args, "from") {
        Some(f) => state.body(&resolve(state, f)?)?,
        None => b,
    };
    let (slug, _, _) = named_item(pack::base(), arg0);
    t.worn.iter().find(|w| w.item == slug).map(|w| (t, w))
}

/// Why this body can't move under its own power. `forced` is the table's
/// force lever (D-177): it sets aside the pack's own restraint on the mover
/// (`hobbled`: authored content, the table's to open) and nothing else —
/// pinned, hanging, held up, tied down and a rig with nothing to move on are
/// the state's truth, and each of them is refused for a forced claim too.
fn mobile(state: &State, b: &Body, p: &Pack, forced: bool) -> Result<(), Refusal> {
    if let Some(c) = state.pinned_by(&b.id) {
        return Err(no("pinned", format!("{} is pinned down by {}; they can't move until released", b.name, state.name(&c.from))));
    }
    if b.posture == "hanging" {
        let on = hanging_on(state, b).unwrap_or_else(|| "something".into());
        return Err(no("hanging", format!("{} is hanging from the {on}; climb up, or drop down first", b.name)));
    }
    if b.base(p) == "held" {
        return Err(no("held-up", format!("{} is held off their feet", b.name)));
    }
    if let Some(t) = state.tied_down(&b.id) {
        let at = if t.what.to == b.id { &t.to } else { &t.what };
        return Err(no("tied", format!("{} is tied to {}; they can't move away until untied", b.name, end_words(state, at))));
    }
    if !forced {
        if let Some(r) = effect_block(b, "", "move", "act") {
            return Err(r);
        }
    }
    // A rig body moves on its limbs or modules: with none left, it stays put.
    if super::rig::of(b).is_some() && super::rig::movers(b).is_empty() {
        return Err(no("cant-move", format!("{} has nothing left to move on", b.name)));
    }
    Ok(())
}

const STRIKES: [(&str, &str); 10] = [
    ("kick", "foot"),
    ("punch", "hand"),
    ("headbutt", "head"),
    ("elbow", "elbow"),
    ("knee", "knee"),
    ("bite", "head"),
    ("shove", "hand"),
    ("slap", "hand"),
    ("sweep", "foot"),
    ("trip", "foot"),
];
const WEAPON_VERBS: [&str; 9] = ["strike", "hit", "stab", "cut", "slash", "thrust", "swing", "attack", "shoot"];

/// "parry" → "parries", "punch" → "punches", "cut" → "cuts".
fn says_verb(v: &str) -> String {
    let v = v.replace('_', " ");
    let (head, tail) = v.split_once(' ').map(|(h, t)| (h.to_string(), format!(" {t}"))).unwrap_or((v.clone(), String::new()));
    let ends = |x: &str| head.ends_with(x);
    let third = if ends("ch") || ends("sh") || ends("s") || ends("x") || ends("z") {
        format!("{head}es")
    } else if head.ends_with('y') && !head.ends_with("ay") && !head.ends_with("ey") && !head.ends_with("oy") {
        format!("{}ies", &head[..head.len() - 1])
    } else {
        format!("{head}s")
    };
    third + &tail
}

/// Judge one claim. `only`: the body this source may move (a character
/// moves only itself; the player's reader only the player's character; the
/// GM anyone).
pub fn judge(state: &State, c: &Claim, only: Option<&str>) -> Verdict {
    let p = pack::base();
    let Some(id) = resolve(state, &c.actor) else {
        return Verdict { actor: None, events: vec![], refusal: Some(no("unknown-body", format!("nobody here is called \"{}\"", c.actor))) };
    };
    if let Some(o) = only {
        if o != id {
            return Verdict {
                actor: Some(id.clone()),
                events: vec![],
                refusal: Some(no("not-your-body", format!("this reply may only move {}", state.name(o)))),
            };
        }
    }
    let b = state.body(&id).expect("resolved").clone();
    let mut ev: Vec<Event> = Vec::new();
    let r = verb(state, p, &b, c, only, false, &mut ev);
    Verdict { actor: Some(id), events: ev, refusal: r.err() }
}

/// Judge a claim as the table's force lever applies it (D-177): the seat's
/// authority sets aside what the gate lets the table set aside, and nothing
/// more. Today that is one thing — a pack's own restraint on a body (`hobbled`,
/// `item-closed`: authored content the table may open) — and never a HARD
/// reason: the four gates, the capacity rungs and a character's card refuse
/// the forced claim exactly as they refuse the ordinary one. The gate's own
/// word is kept beside it (`judge` above) so the override records what was
/// waived, as the trackers' force does.
pub fn judge_forced(state: &State, c: &Claim, only: Option<&str>) -> Verdict {
    let p = pack::base();
    let Some(id) = resolve(state, &c.actor) else {
        return Verdict { actor: None, events: vec![], refusal: Some(no("unknown-body", format!("nobody here is called \"{}\"", c.actor))) };
    };
    if let Some(o) = only {
        if o != id {
            return Verdict { actor: Some(id.clone()), events: vec![], refusal: Some(no("not-your-body", format!("this reply may only move {}", state.name(o)))) };
        }
    }
    let b = state.body(&id).expect("resolved").clone();
    let mut ev: Vec<Event> = Vec::new();
    let r = verb(state, p, &b, c, only, true, &mut ev);
    Verdict { actor: Some(id), events: ev, refusal: r.err() }
}

/// Run each claim in order against the state as it changes. Returns each verdict.
pub fn judge_all(state: &State, claims: &[Claim], only: Option<&str>) -> Vec<(Claim, Verdict)> {
    let mut s = state.clone();
    let mut out = Vec::new();
    for c in claims {
        let v = judge(&s, c, only);
        if v.ok() {
            for e in &v.events {
                s.apply(e, 0, "", "");
            }
        }
        out.push((c.clone(), v));
    }
    out
}

/// Judge one claim. `forced` is the table's force lever asking: it sets aside
/// only what the gate lets the table set aside (see `judge_forced`).
fn verb(state: &State, p: &Pack, b: &Body, c: &Claim, only: Option<&str>, forced: bool, ev: &mut Vec<Event>) -> Result<(), Refusal> {
    let who = b.name.as_str();
    let arg0 = c.args.first().map(String::as_str).unwrap_or("");
    // Words local models reach for, as the verbs they mean: the pack's verb
    // words. A fencer's bind() has no arrow and stays a parry; with one it ties.
    let v = match c.verb.as_str() {
        "bind" | "fasten" if arrow(arg0).is_some() => "tie",
        other => pack::verb_word(other).unwrap_or(other),
    };
    // `pull_up(boots)` names a worn piece: back into place. `pull_up(ledge)` is a climb.
    let v = if v == "pull_up" && worn_piece(state, b, c).is_some() { "restore" } else { v };
    // Posture verbs.
    let posture_alias = pack::posture_word(v).or_else(|| super::rig::posture_word(v));
    let guard_word = matches!(v, "guard" | "take_guard" | "stance").then(|| {
        let a = arg0.trim().to_lowercase();
        if a.is_empty() { "on_guard".to_string() } else if a.ends_with("guard") || p.posture(&pack::slugify(&a)).is_some() { a } else { format!("{a} guard") }
    });
    if v == "assume" || v == "pose" || v == "posture" || posture_alias.is_some() || guard_word.is_some() {
        let spec = posture_alias.map(str::to_string).or(guard_word).unwrap_or_else(|| arg0.to_string());
        let spec_norm = spec.replace('−', " - ");
        let mut parts = spec_norm.split(" - ").map(str::trim);
        let slug = pack::slugify(parts.next().unwrap_or(""));
        let lifted: Vec<String> = parts.filter(|x| !x.is_empty()).map(|x| limb_of(state, b, p, x)).collect::<Result<_, _>>()?;
        let named = super::rig::posture_def(b, &slug);
        let named = named.as_ref();
        if let Some(x) = named {
            match super::rig::of(b) {
                Some(r) if !r.takes(&x.slug) => return Err(no("rig-posture", format!("{who}'s body ({}) can't be {}", r.label.to_lowercase(), x.label))),
                Some(r) => {
                    if let Some(why) = super::rig::lacks(b, &x.slug) {
                        return Err(no("rig-posture", format!("{who} can't be {}: {why}", x.label)));
                    }
                    for need in r.posture(&x.slug).map(|y| r.expand(&y.needs)).unwrap_or_default() {
                        limb_free(state, b, p, &need).map_err(|e| no(&e.reason, format!("{who} can't be {}: {}", x.label, e.say)))?;
                    }
                }
                None => {}
            }
        }
        if let Some(pin) = state.pinned_by(&b.id) {
            if named.is_none_or(|x| !matches!(x.base.as_str(), "pinned" | "supine" | "prone")) {
                return Err(no("pinned", format!("{who} is pinned down by {}; they can't get up until released", state.name(&pin.from))));
            }
        }
        if let Some(x) = named {
            if x.guard && x.slug != "on_guard" && !b.held.iter().any(|h| p.item(&h.item).is_some_and(|i| i.is_weapon())) {
                return Err(no("not-holding", format!("{who} has no weapon in hand for {}; draw one first (or stand on guard with bare hands)", x.label)));
            }
            // A guard taken from the ground or a knee keeps the body where it is.
            if x.guard && b.base(p) != "standing" {
                let words = format!("{}, {}", posture_words(b, p), x.label.trim_start_matches("in a ").trim_start_matches("at "));
                ev.push(Event::Posture { id: b.id.clone(), slug: b.posture.clone(), lifted: b.lifted.clone(), custom: Some(words) });
                return Ok(());
            }
            let rests_on = match super::rig::of(b) {
                Some(r) => super::rig::support(r, &Body { posture: x.slug.clone(), ..b.clone() }).unwrap_or_default(),
                None => x.support.clone(),
            };
            for l in &lifted {
                if !rests_on.contains(l) {
                    return Err(no("not-a-support", format!("{} doesn't rest on the {} {}", x.label, region_words(l), "to lift it")));
                }
            }
            ev.push(Event::Posture { id: b.id.clone(), slug: x.slug.clone(), lifted, custom: None });
        } else {
            // Not in the library: kept as words, flagged freeform (v0.2 §13).
            ev.push(Event::Posture { id: b.id.clone(), slug: b.posture.clone(), lifted: b.lifted.clone(), custom: Some(spec.trim().to_string()) });
        }
        if v == "sit" {
            if let Some(on) = keyed(&c.args, "on").or(c.args.first().map(String::as_str).filter(|a| !a.contains('='))) {
                ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: "waist".into(), kind: Kind::RestsOn, to: format!("anchor:{}", state::anchor_name(on)), region: None, pin: false, with: None, gated: None, spot: None } });
            }
        }
        return Ok(());
    }
    match v {
        // Sitting on someone (a lap, a back): the waist rests on their part.
        "sit_on" if body_named(state, arg0) => {
            let Target::Body { id, region, .. } = target_of(state, p, arg0)? else { unreachable!("a body was named") };
            if id == b.id {
                return Err(no("bad-claim", format!("{who} can't sit on themselves")));
            }
            let t = state.body(&id).expect("resolved");
            let region = region.unwrap_or_else(|| "thigh_l".into());
            let gate = gate_all(state, &[gated_part(t, &region)], &[b, t], "that")?;
            // The card's no, engine-assisted (T7), same as every other judged
            // touch (PR #41 review, MED): sitting on someone's gated part is an
            // intimate contact on their body like a touch or an insert, and the
            // age gate above it has already run. Their own body is their own
            // call, so this is only ever read for a body that is not the sitter's.
            if id != b.id {
                if let Some(class) = consent_class(state::Kind::RestsOn, gate.as_deref(), true) {
                    consent_check(t, class, b)?;
                }
            }
            if state.range(&b.id, &id) > Range::Adjacent {
                return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, state.range(&b.id, &id).word())));
            }
            if let Some(x) = effect_block(t, &region, "rest", "receive") {
                return Err(x);
            }
            if b.posture != "sitting" && b.posture != "cross_legged" {
                mobile(state, b, p, forced)?;
                ev.push(Event::Posture { id: b.id.clone(), slug: "sitting".into(), lifted: vec![], custom: None });
            }
            ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: "waist".into(), kind: Kind::RestsOn, to: id, region: Some(region), pin: false, with: None, gated: None, spot: None } });
            Ok(())
        }
        "sit_on" => {
            let on = arg0.trim().trim_start_matches("the ").to_lowercase();
            if b.posture != "sitting" && b.posture != "cross_legged" {
                mobile(state, b, p, forced)?;
                ev.push(Event::Posture { id: b.id.clone(), slug: "sitting".into(), lifted: vec![], custom: None });
            }
            ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: "waist".into(), kind: Kind::RestsOn, to: format!("anchor:{}", state::anchor_name(&on)), region: None, pin: false, with: None, gated: None, spot: None } });
            Ok(())
        }
        "step" | "approach" | "back_off" | "retreat" => {
            mobile(state, b, p, forced)?;
            let (toward, name) = match (keyed(&c.args, "toward").or(keyed(&c.args, "to")), keyed(&c.args, "away").or(keyed(&c.args, "from"))) {
                (Some(t), _) => (true, t),
                (None, Some(a)) => (false, a),
                _ if v == "back_off" || v == "retreat" => (false, arg0),
                _ => (true, arg0),
            };
            let Some(other) = resolve(state, name) else {
                return Err(no("unknown-target", format!("nobody here is called \"{name}\"")));
            };
            let now = state.range(&b.id, &other);
            if !toward {
                if let Some(h) = state.onto(&b.id).find(|x| x.from == other && matches!(x.kind, Kind::Holds)) {
                    return Err(no("held-by", format!("{} is holding {who}'s {}", state.name(&other), region_words(h.region.as_deref().unwrap_or("arm")))));
                }
                if let Some(h) = state.from(&b.id).find(|x| x.to == other) {
                    return Err(no("still-holding", format!("{who}'s {} is still on {} (release first)", region_words(&h.limb), state.name(&other))));
                }
            }
            let next = if toward { now.closer() } else { now.farther() };
            if let Some(lim) = state.tether(&b.id, &other).filter(|l| next > *l) {
                return Err(no("tethered", format!("{who} and {} are tied together; they can be no more than {} apart", state.name(&other), lim.word())));
            }
            ev.push(Event::Range { a: b.id.clone(), b: other, range: next });
            Ok(())
        }
        "move" | "go" | "walk" | "run" => {
            mobile(state, b, p, forced)?;
            let name = keyed(&c.args, "to").unwrap_or(arg0);
            let range = keyed(&c.args, "range").and_then(Range::parse).unwrap_or(Range::Adjacent);
            if let Some(other) = resolve(state, name) {
                if range > Range::Contact {
                    if let Some(h) = state.onto(&b.id).find(|x| x.from == other && matches!(x.kind, Kind::Holds)) {
                        return Err(no("held-by", format!("{} is holding {who}'s {}", state.name(&other), region_words(h.region.as_deref().unwrap_or("arm")))));
                    }
                }
                if let Some(lim) = state.tether(&b.id, &other).filter(|l| range.max(Range::Adjacent) > *l) {
                    return Err(no("tethered", format!("{who} and {} are tied together; they can be no more than {} apart", state.name(&other), lim.word())));
                }
                ev.push(Event::Range { a: b.id.clone(), b: other, range: range.max(Range::Adjacent) });
            } else {
                // Off to somewhere else in the room: a short tie to someone keeps them together.
                if let Some(t) = state.ties_on(&b.id).find(|t| t.what.body().is_some() && t.to.body().is_some() && t.what.to != t.to.to && t.reach.unwrap_or(Range::Contact) <= Range::Adjacent) {
                    let other = if t.what.to == b.id { &t.to.to } else { &t.what.to };
                    return Err(no("tethered", format!("{who} is tied to {}; they go together or not at all", state.name(other))));
                }
                ev.push(Event::Did { id: b.id.clone(), what: format!("goes to the {}", name.trim().trim_start_matches("the ")), touch: None });
            }
            Ok(())
        }
        "face" | "turn" | "turn_to" | "look_at" => {
            let t = keyed(&c.args, "toward").unwrap_or(arg0);
            let t = match target_of(state, p, t)? {
                Target::Body { id, .. } => id,
                Target::Anchor(a) => format!("anchor:{}", state::anchor_name(&a)),
            };
            if let Some(pin) = state.pinned_by(&b.id) {
                if v != "look_at" {
                    return Err(no("pinned", format!("{who} is pinned down by {}; they can't turn", state.name(&pin.from))));
                }
            }
            ev.push(Event::Face { id: b.id.clone(), toward: Some(t), away: None });
            Ok(())
        }
        "turn_away" | "back_to" | "turn_back" => {
            let t = match target_of(state, p, arg0)? {
                Target::Body { id, .. } => id,
                Target::Anchor(a) => format!("anchor:{}", state::anchor_name(&a)),
            };
            ev.push(Event::Face { id: b.id.clone(), toward: None, away: Some(t) });
            Ok(())
        }
        "grab" | "hold" | "seize" | "grip" | "touch" | "caress" | "pin" | "lean" | "stand_on" | "rest" | "brace" | "insert" | "put_in" | "slide_in" => {
            let v = if matches!(v, "put_in" | "slide_in") { "insert" } else { v };
            let (limb_arg, to_arg) = arrow(arg0).unwrap_or_else(|| {
                let default_limb = match v {
                    "lean" | "rest" | "brace" => "back",
                    "stand_on" => "foot",
                    _ => "hand",
                };
                (default_limb.to_string(), arg0.to_string())
            });
            // A held thing named as what makes the contact: the hand holding it does.
            let held_thing = b.held.iter().find(|h| h.item == named_item(p, &limb_arg).0).cloned();
            let limb = match &held_thing {
                Some(h) => h.hands.first().cloned().unwrap_or_else(|| "hand_r".into()),
                None => limb_of(state, b, p, &limb_arg)?,
            };
            let target = target_of(state, p, &to_arg)?;
            let kind = match v {
                "grab" | "hold" | "seize" | "grip" => Kind::Holds,
                "lean" | "rest" | "brace" => Kind::RestsOn,
                "stand_on" => Kind::FootOn,
                "insert" => Kind::Inside,
                "pin" if class_of(b, &limb) == "foot" || class_of(b, &limb) == "knee" => Kind::FootOn,
                "pin" => Kind::Holds,
                _ if class_of(b, &limb) == "foot" => Kind::FootOn,
                _ => Kind::HandOn,
            };
            // The same part on the same place again, not a grip: the touch goes
            // on where it is (the stim loop counts it), nothing else moves.
            //
            // The card's no is checked here too (PR #41 review, MED): the fast
            // path is a judged touch like any other — it feeds the stim loop —
            // and a card is the change path mid-scene. A standing intimate
            // contact predating a deny (or a re-ported card that gained one)
            // must not keep landing, and must not keep raising ladders, on the
            // strength of having once been allowed. The class is read off the
            // standing contact exactly as the main read below reads it off the
            // claim's own gates.
            if let Target::Body { id, region, spot } = &target {
                let with = held_thing.as_ref().map(|h| h.item.clone());
                if let Some(c) = state.from(&b.id).find(|c| c.limb == limb && c.to == *id && c.region == *region && c.spot == *spot && c.kind == kind && c.with == with && !c.pin && !matches!(kind, Kind::Holds)) {
                    if *id != b.id {
                        if let Some(class) = consent_class(c.kind, c.gated.as_deref(), true) {
                            if let Some(t) = state.body(id) {
                                consent_check(t, class, b)?;
                            }
                        }
                    }
                    ev.push(Event::Touch { contact: c.clone() });
                    return Ok(());
                }
            }
            // Leaning and standing use a limb that may be the body's support.
            if held_thing.is_some() {
                if let Some(r) = effect_block(b, &limb, v, "act") {
                    return Err(r);
                }
            } else if !matches!(kind, Kind::RestsOn | Kind::FootOn) || v == "pin" {
                limb_free(state, b, p, &limb)?;
            } else if let Some(h) = b.holding(&limb) {
                return Err(no("hand-full", format!("{who}'s {} holds the {}", region_words(&limb), h.label)));
            }
            if let Some(r) = effect_block(b, &limb, v, "act") {
                return Err(r);
            }
            let thing_def = held_thing.as_ref().and_then(|h| p.item(&h.item));
            if v == "insert" {
                let can = match (&held_thing, thing_def) {
                    (Some(_), Some(d)) => d.gives.iter().any(|m| m == "insert"),
                    (Some(_), None) => false,
                    (None, _) => gives(b, &limb, "insert"),
                };
                if !can {
                    let what = held_thing.as_ref().map(|h| format!("the {}", h.label)).unwrap_or_else(|| format!("{who}'s {}", part_words(b, &limb)));
                    return Err(no("cant-insert", format!("{what} can't go into anything")));
                }
            }
            let pin = v == "pin";
            let own = gated_part(b, &limb);
            let thing_gate = gated_item(thing_def);
            match target {
                Target::Body { id, region, spot } => {
                    let t = state.body(&id).expect("resolved");
                    if id != b.id && (pin || matches!(kind, Kind::Holds)) && super::rig::no_hold(t) {
                        return Err(no("nothing-to-hold", format!("{} is a {}; there's nothing to get hold of", t.name, super::rig::swarm_words(t).unwrap_or_else(|| "swarm".into()))));
                    }
                    let theirs = region.as_deref().and_then(|r| gated_part(t, r));
                    let gate = if id == b.id {
                        gate_all(state, &[own.clone(), thing_gate.clone(), theirs.clone()], &[b], "that")?
                    } else {
                        gate_all(state, &[own.clone(), thing_gate.clone(), theirs.clone()], &[b, t], "that")?
                    };
                    if v == "insert" && !region.as_deref().is_some_and(|r| accepts(t, r, "insert")) {
                        let at = region.as_deref().map(|r| format!("{}'s {}", t.name, part_words(t, r))).unwrap_or_else(|| t.name.clone());
                        return Err(no("cant-insert", format!("nothing goes into {at}")));
                    }
                    // The card's no, engine-assisted (T7), after the age gate and
                    // before any capacity rung: a person's boundary is not the
                    // table's to spend and not the model's to narrate around.
                    if let Some(class) = consent_class(kind, gate.as_deref(), id != b.id) {
                        consent_check(t, class, b)?;
                    }
                    // Physics (T5, Erah 2026-11-29): what is claimed against what
                    // the packs declare this part takes, scaled by its elasticity
                    // rung. Past the rung it does not fit, and no force lever
                    // waves that. The words are the rung and the options; the
                    // centimetres never print.
                    if v == "insert" {
                        if let Some(r) = region.as_deref() {
                            let at = format!("{}'s {}", t.name, part_words(t, r));
                            let what = held_thing
                                .as_ref()
                                .map(|h| format!("the {}", h.label))
                                .unwrap_or_else(|| format!("{who}'s {}", part_words(b, &limb)));
                            // A malformed-but-present measure is refused, never
                            // read as unmeasured: the HARD gate must not fail
                            // open on formatting (`to=twelve` is not "no number
                            // claimed", it is a number the model spelled wrong).
                            // The table's force lever may set it aside — it is
                            // the model's formatting, not the body's physics —
                            // and the claim then lands unmeasured, as a
                            // no-number claim does.
                            if !forced {
                                if let Some(m) = malformed_measure(c, &CAPACITY_KEYS) {
                                    return Err(m);
                                }
                            }
                            // What goes in: the number the claim states for the
                            // depth axis, else the body part's declared length
                            // (an item's `cm` is its length as a weapon, never
                            // this). A claim that states a measure on the axis
                            // is measured by its own statement — including a
                            // malformed one the table set aside, which then
                            // measures nothing on that axis rather than
                            // silently borrowing the declared number.
                            let in_cm = match &held_thing {
                                Some(_) => claimed_cm(c, &DEPTH_KEYS),
                                None if states_measure(c, &DEPTH_KEYS) => claimed_cm(c, &DEPTH_KEYS),
                                None => b.declared_cm(p, &limb, state::LENGTH),
                            };
                            if t.depth_tier(p, r, in_cm.unwrap_or(0.0)) == Some("over-edge") {
                                return Err(no("over-edge", format!("{what} is too deep for {at}: past what {at} can take. Shall {who} take a shallower hold, ease the angle, or wait for {at} to loosen?")));
                            }
                            let wide = match &held_thing {
                                Some(_) => claimed_cm(c, &WIDTH_KEYS),
                                None if states_measure(c, &WIDTH_KEYS) => claimed_cm(c, &WIDTH_KEYS),
                                None => b.declared_cm(p, &limb, state::GIRTH),
                            };
                            if t.width_tier(p, r, wide.unwrap_or(0.0)) == Some("over-edge") {
                                return Err(no("over-edge", format!("{what} is too wide for {at}: past what {at} can take. Shall {who} take something narrower, go slow with less of it, or wait for {at} to loosen?")));
                            }
                        }
                    }
                    if let Some(r) = region.as_deref() {
                        if let Some(x) = effect_block(t, r, v, "receive") {
                            return Err(x);
                        }
                    }
                    if id == b.id {
                        if v == "insert" || gate.is_some() {
                            ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb, kind, to: id, region, pin: false, with: held_thing.map(|h| h.item), gated: gate, spot } });
                            return Ok(());
                        }
                        // On the record, not a standing contact; its touch feeds the stim loop.
                        let touch = Contact { from: b.id.clone(), limb: limb.clone(), kind, to: id.clone(), region: region.clone(), pin: false, with: held_thing.map(|h| h.item), gated: None, spot: spot.clone() };
                        ev.push(Event::Did { id: b.id.clone(), what: format!("{} {} own {}", v, region_words(&limb), spot.as_deref().map(spot_words).or_else(|| region.as_deref().map(region_words)).unwrap_or_default()), touch: Some(touch) });
                        return Ok(());
                    }
                    let range = state.range(&b.id, &id);
                    if range > reach_of(b, &limb) {
                        return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, range.word())));
                    }
                    if state.relative(&b.id, &id) == "behind" && class_of(b, &limb) == "hand" && !matches!(kind, Kind::RestsOn) {
                        return Err(no("behind-them", format!("{} is behind {who}; turn first", t.name)));
                    }
                    if pin {
                        let down = matches!(t.base(p), "prone" | "supine" | "sitting" | "kneeling" | "all_fours" | "pinned" | "crouching");
                        let against = state.from(&id).any(|x| x.anchor().is_some() && matches!(x.kind, Kind::RestsOn));
                        if !down && !against {
                            return Err(no("cant-pin-standing", format!("{} is on their feet; take them down (or push them against something) first", t.name)));
                        }
                        if t.base(p) == "held" {
                            return Err(no("cant-pin-standing", format!("{} is off the ground", t.name)));
                        }
                    }
                    if !matches!(kind, Kind::RestsOn) {
                        lift(b, p, &limb, ev);
                    }
                    ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb, kind, to: id, region, pin, with: held_thing.map(|h| h.item), gated: gate, spot } });
                }
                Target::Anchor(a) => {
                    gate_all(state, &[own, thing_gate], &[b], "that")?;
                    if v == "insert" {
                        return Err(no("cant-insert", format!("nothing goes into the {a} here")));
                    }
                    if pin {
                        return Err(no("unknown-target", format!("there's nobody at the {a} to pin")));
                    }
                    if !state.anchors.contains(&a) {
                        ev.push(Event::Anchor { name: a.clone() });
                    }
                    if v == "lean" && b.base(p) == "standing" && b.posture == "standing" {
                        ev.push(Event::Posture { id: b.id.clone(), slug: "leaning".into(), lifted: vec![], custom: None });
                    }
                    ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb, kind, to: format!("anchor:{}", state::anchor_name(&a)), region: None, pin: false, with: None, gated: None, spot: None } });
                }
            }
            Ok(())
        }
        "release" | "let_go" | "unpin" | "step_off" | "withdraw" => {
            if arg0.is_empty() || arg0.eq_ignore_ascii_case("all") {
                ev.push(Event::Release { id: b.id.clone(), limb: None, to: None });
                return Ok(());
            }
            if let Some(other) = resolve(state, arg0) {
                ev.push(Event::Release { id: b.id.clone(), limb: None, to: Some(other) });
                return Ok(());
            }
            if let Ok(limb) = limb_any(state, b, p, arg0) {
                // A lead held in this hand is let go of: its tie ends, and the lead drops.
                let leads: Vec<&Attachment> = state.ties_on(&b.id).filter(|t| t.to.to == b.id && t.to.part.as_deref() == Some(limb.as_str()) && t.with.as_ref().is_some_and(|w| b.holding(&limb).is_some_and(|h| &h.item == w))).collect();
                for t in &leads {
                    ev.push(Event::Detach { what: t.what.clone() });
                    if let Some(w) = &t.with {
                        ev.push(Event::TakeOff { id: b.id.clone(), item: w.clone() });
                    }
                }
                if !leads.is_empty() && !state.from(&b.id).any(|x| x.limb == limb) {
                    return Ok(());
                }
                if side(&limb).is_some() || b.has(p, &limb) {
                    let sided = side(&limb).is_some() && (arg0.contains("_l") || arg0.contains("_r") || arg0.contains("left") || arg0.contains("right"));
                    let limb = if state.from(&b.id).any(|x| x.limb == limb) {
                        limb
                    } else if sided {
                        // Nothing on that limb: nothing to let go of.
                        return Ok(());
                    } else {
                        // "hand" with the left one holding: the one that holds.
                        let st = stem(&limb).to_string();
                        state.from(&b.id).find(|x| stem(&x.limb) == st).map(|x| x.limb.clone()).unwrap_or(limb)
                    };
                    let last_grip = b.posture == "hanging" && state.from(&b.id).filter(|c| c.anchor().is_some() && limb_class(&c.limb) == "hand").all(|c| c.limb == limb);
                    ev.push(Event::Release { id: b.id.clone(), limb: Some(limb), to: None });
                    if last_grip {
                        ev.push(Event::Posture { id: b.id.clone(), slug: "crouching".into(), lifted: vec![], custom: None });
                        ev.push(Event::Did { id: b.id.clone(), what: "drops and lands".into(), touch: None });
                    }
                    return Ok(());
                }
            }
            let a = arg0.trim_start_matches("the ").to_lowercase();
            ev.push(Event::Release { id: b.id.clone(), limb: None, to: Some(format!("anchor:{}", state::anchor_name(&a))) });
            Ok(())
        }
        // Putting something on someone else (cuffs on a prisoner, a ring on a
        // partner's finger): the same checks as wearing, with reach and a hand.
        "put_on" | "equip" | "fit" if arrow(arg0).is_some() => {
            let (thing, to) = arrow(arg0).expect("checked");
            let (slug, label, def) = named_item(p, &thing);
            new_item(state, b, &slug, &label, def)?;
            let Target::Body { id, region, .. } = target_of(state, p, &to)? else {
                return Err(no("unknown-target", format!("put the {label} on whom? Like put_on({slug} -> Name.wrist_l)")));
            };
            let t = state.body(&id).expect("resolved");
            let region = region.or_else(|| def.map(|d| d.usual.clone())).unwrap_or_else(|| "chest".into());
            gate_all(state, &[gated_item(def), gated_part(t, &region)], if id == b.id { vec![b] } else { vec![b, t] }.as_slice(), &format!("the {label}"))?;
            let held = b.held.iter().find(|h| h.item == slug).cloned();
            if held.is_none() && hands_free(state, b, p).is_empty() {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
            }
            if id != b.id {
                let range = state.range(&b.id, &id);
                if range > Range::Adjacent {
                    return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, range.word())));
                }
                if state.relative(&b.id, &id) == "behind" {
                    return Err(no("behind-them", format!("{} is behind {who}; turn first", t.name)));
                }
            }
            if let Some(x) = effect_block(t, &region, "contact", "receive") {
                return Err(x);
            }
            let weird = def.is_some_and(|d| !d.allowed.contains(&region));
            let w = piece(def, slug.clone(), label, region, weird);
            let over: Vec<&Worn> = w.layer.map(|l| t.worn.iter().filter(|o| o.item != w.item && o.layer.is_some_and(|x| x > l) && o.overlaps(&w)).collect()).unwrap_or_default();
            if let Some(o) = over.first() {
                return Err(no("layer-order", format!("{} has the {} on where the {} goes; take it off first", t.name, o.label, w.label)));
            }
            if held.is_some() {
                ev.push(Event::Unhold { id: b.id.clone(), item: slug });
            }
            ev.push(Event::Wear { id, worn: w });
            Ok(())
        }
        "wear" | "put_on" | "don" => {
            let (name, region) = match arg0.split_once('@') {
                Some((n, r)) => (n.trim(), Some(r.trim())),
                None => (arg0, keyed(&c.args, "on")),
            };
            let (slug, label, def) = named_item(p, name);
            new_item(state, b, &slug, &label, def)?;
            // `target=Name`: putting it on someone else ("helps Maren into the coat") needs reach and a free hand,
            // and it goes on them, not on whoever says it.
            let wearer: &Body = match keyed(&c.args, "target") {
                Some(n) => {
                    let Some(tid) = resolve(state, n) else { return Err(no("unknown-target", format!("nobody here is called \"{n}\""))) };
                    let t = state.body(&tid).expect("resolved");
                    if t.id != b.id {
                        if state.range(&b.id, &t.id) > Range::Adjacent {
                            return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, state.range(&b.id, &t.id).word())));
                        }
                        if hands_free(state, b, p).is_empty() {
                            return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
                        }
                    }
                    t
                }
                None => b,
            };
            let region = match region {
                Some(r) => limb_of(state, wearer, p, r)?,
                None => def.map(|d| d.usual.clone()).unwrap_or_else(|| "chest".into()),
            };
            gate_all(state, &[gated_item(def), gated_part(wearer, &region)], &[b, wearer], &format!("the {label}"))?;
            // Already on ("buttons up her coat"): pulled back into place if it was down, else nothing changes.
            if let Some(w) = wearer.worn.iter().find(|w| w.item == slug) {
                if w.down {
                    ev.push(Event::Shift { id: wearer.id.clone(), item: slug, down: false });
                } else {
                    ev.push(Event::Did { id: b.id.clone(), what: format!("settles the {label}"), touch: None });
                }
                return Ok(());
            }
            let weird = def.is_some_and(|d| !d.allowed.contains(&region));
            let w = piece(def, slug, label, region, weird);
            // Clothes go on from the skin out: no shirt over the mail.
            let mut over: Vec<&Worn> = w.layer.map(|l| wearer.worn.iter().filter(|o| o.item != w.item && o.layer.is_some_and(|x| x > l) && o.overlaps(&w)).collect()).unwrap_or_default();
            if !over.is_empty() {
                over.sort_by_key(|o| std::cmp::Reverse(o.layer));
                let names: Vec<String> = over.iter().map(|o| format!("the {}", o.label)).collect();
                let whose = if wearer.id == b.id { who.to_string() } else { wearer.name.clone() };
                return Err(no("layer-order", format!("{whose} has {} on where the {} goes; take {} off first", and_list(&names), w.label, if over.len() > 1 { "them" } else { "it" })));
            }
            ev.push(Event::Wear { id: wearer.id.clone(), worn: w });
            Ok(())
        }
        // Taking something off someone else: reach, a free hand, outside in.
        "take_off" | "remove" | "doff" | "undress" if keyed(&c.args, "from").is_some() => {
            let (slug, label, def) = named_item(p, arg0);
            let from = keyed(&c.args, "from").expect("checked");
            let Some(id) = resolve(state, from) else { return Err(no("unknown-target", format!("nobody here is called \"{from}\""))) };
            let t = state.body(&id).expect("resolved");
            let Some(w) = t.worn.iter().find(|w| w.item == slug) else {
                return Err(no("not-wearing", format!("{} isn't wearing a {label}", t.name)));
            };
            gate_all(state, &[gated_item(def)], if id == b.id { vec![b] } else { vec![b, t] }.as_slice(), &format!("the {label}"))?;
            if id != b.id && state.range(&b.id, &id) > Range::Adjacent {
                return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, state.range(&b.id, &id).word())));
            }
            let Some(hand) = hands_free(state, b, p).into_iter().next() else {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
            };
            if let Some(over) = t.worn_over(w) {
                return Err(no("layer-order", format!("{}'s {} is over the {label}; take that off first", t.name, over.label)));
            }
            ev.push(Event::TakeOff { id, item: slug.clone() });
            ev.push(Event::Hold { id: b.id.clone(), held: Held { item: slug, label, hands: vec![hand] } });
            Ok(())
        }
        "take_off" | "remove" | "doff" | "undress" => {
            let (slug, label, _) = named_item(p, arg0);
            if !b.worn.iter().any(|w| w.item == slug) && !b.held.iter().any(|h| h.item == slug) {
                return Err(no("not-wearing", format!("{who} isn't wearing a {label}")));
            }
            // A tied piece (cuffs to a post) comes off only with a hand free to do it.
            if state.ties_on(&b.id).any(|t| [&t.what, &t.to].iter().any(|e| e.to == b.id && e.item.as_deref() == Some(slug.as_str()))) && hands_free(state, b, p).is_empty() {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
            }
            // And come off from the outside in.
            if let Some(over) = b.worn.iter().find(|w| w.item == slug).and_then(|w| b.worn_over(w)) {
                return Err(no("layer-order", format!("{who}'s {} is over the {label}; take that off first", over.label)));
            }
            ev.push(Event::TakeOff { id: b.id.clone(), item: slug });
            Ok(())
        }
        // Tie a part or a worn/held thing to a thing in the room, another
        // thing, or a part (wrists together). It holds until untied.
        "tie" | "leash" => {
            let (what_arg, to_arg) = match arrow(arg0) {
                Some(x) => x,
                // tie(Name.wrists): the pair to each other.
                None => (arg0.to_string(), String::new()),
            };
            let whats = ends_of(state, p, b, &what_arg, false)?;
            let tos: Vec<End> = if to_arg.is_empty() {
                match whats.as_slice() {
                    [_, r] => vec![r.clone()],
                    _ => return Err(no("bad-claim", format!("{v} what to what? Like {v}(Name.wrist_l -> post), or {v}(Name.wrists) for the pair"))),
                }
            } else {
                ends_of(state, p, b, &to_arg, true)?
            };
            let whats = if to_arg.is_empty() { whats[..1].to_vec() } else { whats };
            // The rope, lead or chain in hand, if any.
            let with = b.held.iter().find(|h| p.item(&h.item).is_some_and(|i| i.tether) && !whats.iter().any(|e| e.item.as_deref() == Some(h.item.as_str()))).cloned();
            // Tied is tight; a lead (or a rope tethered) gives its length.
            let reach = match with.as_ref().and_then(|h| p.item(&h.item)).and_then(|i| i.cm).filter(|_| v == "leash") {
                Some(cm) if cm <= 60 => Range::Contact,
                Some(cm) if cm <= 200 => Range::Adjacent,
                Some(cm) if cm <= 600 => Range::Near,
                Some(_) => Range::Far,
                None if v == "leash" => Range::Adjacent,
                None => Range::Contact,
            };
            if with.is_none() && hands_free(state, b, p).is_empty() {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
            }
            let mut out = Vec::new();
            for (i, what) in whats.iter().enumerate() {
                let to = tos.get(i).or(tos.last()).expect("one at least").clone();
                if *what == to {
                    return Err(no("bad-claim", "a thing can't be tied to itself"));
                }
                check_tie(state, b, what, &to, v)?;
                let apart = match (what.body(), to.body()) {
                    (Some(x), Some(y)) if x != y => Some(reach),
                    _ if to.anchor().is_some() && reach > Range::Adjacent => Some(reach),
                    _ => None,
                };
                if let (Some(x), Some(y), Some(r)) = (what.body(), to.body(), apart) {
                    if state.range(x, y) > r {
                        return Err(no("too-far-apart", format!("{} and {} are {}; the tie reaches only {}", state.name(x), state.name(y), state.range(x, y).word(), r.word())));
                    }
                }
                if state.ties.iter().any(|t| t.what == *what && t.to == to) {
                    continue;
                }
                out.push(Attachment { what: what.clone(), to, with: with.as_ref().map(|h| h.item.clone()), reach: apart, by: b.id.clone() });
            }
            // The rope goes into the tie, unless the hand holding it is the other end (a lead held).
            if let Some(h) = &with {
                let kept = out.iter().any(|t| t.to.to == b.id && t.to.part.as_ref().is_some_and(|r| h.hands.contains(r)));
                if !kept && !out.is_empty() {
                    ev.push(Event::Unhold { id: b.id.clone(), item: h.item.clone() });
                }
            }
            for tie in out {
                ev.push(Event::Attach { tie });
            }
            Ok(())
        }
        "untie" => {
            let ends = if resolve(state, arg0).is_some() && !arg0.contains('.') && !arg0.contains("'s ") {
                vec![End { to: resolve(state, arg0).expect("checked"), part: None, item: None }]
            } else {
                ends_of(state, p, b, arg0, false)?
            };
            let ties: Vec<&Attachment> = state
                .ties
                .iter()
                .filter(|t| ends.iter().any(|e| if e.part.is_none() && e.item.is_none() { t.touches(&e.to) } else { t.what == *e || t.to == *e }))
                .collect();
            if ties.is_empty() {
                return Err(no("not-tied", format!("nothing ties {}", and_list(&ends.iter().map(|e| end_words(state, e)).collect::<Vec<_>>()))));
            }
            let Some(hand) = hands_free(state, b, p).into_iter().next() else {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand to untie it"))));
            };
            for t in &ties {
                // Untying takes what tying took: reach, and the gates.
                check_reach_and_gates(state, b, &t.what, &t.to)?;
            }
            let mut back = None;
            for t in &ties {
                ev.push(Event::Detach { what: t.what.clone() });
                if back.is_none() {
                    back = t.with.clone().filter(|w| !b.held.iter().any(|h| &h.item == w));
                }
            }
            if let Some(w) = back {
                let label = p.item(&w).map(|i| i.label.clone()).unwrap_or_else(|| w.replace('_', " "));
                ev.push(Event::Hold { id: b.id.clone(), held: Held { item: w, label, hands: vec![hand] } });
            }
            Ok(())
        }
        // Pulled down or aside, on oneself or (from=Name) on someone in reach:
        // it stays worn and stops covering. Outside in, like taking off.
        "pull_down" | "restore" => {
            let down = v == "pull_down";
            let (t, w) = worn_piece(state, b, c).ok_or_else(|| {
                let (_, label, _) = named_item(p, arg0);
                let whose = keyed(&c.args, "from").and_then(|f| resolve(state, f)).map(|id| state.name(&id)).unwrap_or_else(|| who.to_string());
                no("not-wearing", format!("{whose} isn't wearing a {label}"))
            })?;
            let def = p.item(&w.item);
            gate_all(state, &[gated_item(def)], if t.id == b.id { vec![b] } else { vec![b, t] }.as_slice(), &format!("the {}", w.label))?;
            if w.down == down {
                return Ok(());
            }
            if t.id != b.id {
                let range = state.range(&b.id, &t.id);
                if range > Range::Adjacent {
                    return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, range.word())));
                }
            }
            if hands_free(state, b, p).is_empty() {
                return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand"))));
            }
            if down {
                if let Some(over) = t.worn_over(w) {
                    return Err(no("layer-order", format!("{}'s {} is over the {}; that comes off or down first", t.name, over.label, w.label)));
                }
            }
            ev.push(Event::Shift { id: t.id.clone(), item: w.item.clone(), down });
            Ok(())
        }
        "draw" | "wield" | "ready" | "pick_up" | "take" | "unsheathe" | "carry" | "grasp" | "lift" => {
            let (slug, label, def) = named_item(p, arg0);
            new_item(state, b, &slug, &label, def)?;
            gate_all(state, &[gated_item(def)], &[b], &format!("the {label}"))?;
            let want = c.args.get(1).map(|s| s.trim().to_lowercase());
            let need = def.map(|d| d.hands_needed().to_string()).unwrap_or_else(|| "1".into());
            let free = hands_free(state, b, p);
            let hands: Vec<String> = match (need.as_str(), want.as_deref()) {
                ("2", Some(w)) if !w.contains("both") && !w.contains("two") => {
                    return Err(no("too-heavy-one-handed", format!("a {label} takes both hands")));
                }
                ("2", _) | (_, Some("both")) | (_, Some("two_hands")) | (_, Some("2")) => {
                    if free.len() < 2 {
                        let busy = if free.contains(&"hand_r".to_string()) { "hand_l" } else { "hand_r" };
                        let why = limb_free(state, b, p, busy).err().map(|r| r.say).unwrap_or_default();
                        return Err(no("needs-both-hands", format!("{who} needs both hands free for the {label}: {why}")));
                    }
                    vec!["hand_r".into(), "hand_l".into()]
                }
                (_, Some(w)) => {
                    let h = limb_of(state, b, p, w)?;
                    limb_free(state, b, p, &h)?;
                    vec![h]
                }
                _ => match free.first() {
                    Some(h) => vec![h.clone()],
                    None => return Err(limb_free(state, b, p, "hand_r").err().unwrap_or_else(|| no("hand-full", format!("{who} has no free hand")))),
                },
            };
            ev.push(Event::Hold { id: b.id.clone(), held: Held { item: slug, label, hands } });
            Ok(())
        }
        "sheathe" | "stow" | "holster" | "put_away" => {
            let (slug, label, def) = named_item(p, arg0);
            if !b.held.iter().any(|h| h.item == slug) {
                return Err(no("not-holding", format!("{who} isn't holding a {label}")));
            }
            let region = c.args.get(1).map(|r| limb_of(state, b, p, r)).transpose()?.or_else(|| def.map(|d| d.usual.clone())).unwrap_or_else(|| "waist".into());
            let weird = def.is_some_and(|d| !d.allowed.contains(&region));
            ev.push(Event::Wear { id: b.id.clone(), worn: piece(def, slug, label, region, weird) });
            Ok(())
        }
        "drop" | "let_fall" | "set_down" | "put_down" | "lay_down" => {
            let (slug, label, _) = named_item(p, arg0);
            if !b.held.iter().any(|h| h.item == slug) && !b.worn.iter().any(|w| w.item == slug) {
                return Err(no("not-holding", format!("{who} has no {label} to drop")));
            }
            ev.push(Event::TakeOff { id: b.id.clone(), item: slug });
            Ok(())
        }
        "give" | "hand" | "pass" => {
            let (item, to) = arrow(arg0).ok_or_else(|| no("bad-claim", "give(item -> Name)"))?;
            let (slug, label, _) = named_item(p, &item);
            let Some(other) = resolve(state, &to) else { return Err(no("unknown-target", format!("nobody here is called \"{to}\""))) };
            if !b.held.iter().any(|h| h.item == slug) {
                return Err(no("not-holding", format!("{who} isn't holding a {label}")));
            }
            if state.range(&b.id, &other) > Range::Adjacent {
                return Err(no("out-of-reach", format!("{} is {} from {who}", state.name(&other), state.range(&b.id, &other).word())));
            }
            let o = state.body(&other).expect("resolved");
            let Some(h) = hands_free(state, o, p).into_iter().next() else {
                return Err(no("hands-full", format!("{} has no free hand to take it", o.name)));
            };
            ev.push(Event::Unhold { id: b.id.clone(), item: slug.clone() });
            ev.push(Event::Hold { id: other, held: Held { item: slug, label, hands: vec![h] } });
            Ok(())
        }
        // How old they are, told in play (D-272). The first telling is logged,
        // whoever tells it; after that only the table (the player's reach) may
        // change it, and only between adult ages. A card's age is the card's.
        "age" | "is_aged" => {
            let Some(y) = crate::engine::fields::stated_age(arg0) else {
                return Err(no("bad-claim", "age(25) or age(mid-20s)"));
            };
            let Some(old) = b.age else {
                ev.push(Event::Age { id: b.id.clone(), age: Some(y), by: Some("story".into()) });
                return Ok(());
            };
            if old == y {
                return Ok(());
            }
            if b.age_by.as_deref() == Some("card") {
                return Err(no("age-set", format!("{who}'s age comes from their card ({old}); it changes on the card")));
            }
            if only.is_some() {
                return Err(no("age-set", format!("{who}'s age is already {old}; the player changes it, out of character")));
            }
            if old < super::port::ADULT_AGE {
                return Err(no("age-fixed", format!("{who} was told to be under 18 in this story, so their age can only be changed outside the session")));
            }
            if y < super::port::ADULT_AGE {
                return Err(no("age-set", format!("{who} is {old}; an adult's age can't be set below 18 in a session")));
            }
            ev.push(Event::Age { id: b.id.clone(), age: Some(y), by: Some("story".into()) });
            Ok(())
        }
        "sleep" | "wake" | "yield" | "resist" => {
            let will = match v {
                "sleep" => Some("asleep".to_string()),
                "yield" => Some("yielding".to_string()),
                _ => None,
            };
            if b.will != will {
                ev.push(Event::Will { id: b.id.clone(), will });
            }
            Ok(())
        }
        "see" | "watch" => {
            let Target::Body { id, .. } = target_of(state, p, arg0)? else {
                ev.push(Event::Did { id: b.id.clone(), what: format!("looks at {arg0}"), touch: None });
                return Ok(());
            };
            if state.relative(&b.id, &id) == "behind" {
                return Err(no("not-facing-target", format!("{} is behind {who}; {who} can feel or hear them, not see them", state.name(&id))));
            }
            ev.push(Event::Did { id: b.id.clone(), what: format!("sees {}", state.name(&id)), touch: None });
            Ok(())
        }
        "feel" | "sense" => {
            let Target::Body { id, .. } = target_of(state, p, arg0)? else {
                return Err(no("not-in-contact", format!("{who} isn't touching the {arg0}")));
            };
            if !state.touching(&b.id, &id) {
                return Err(no("not-in-contact", format!("{who} and {} aren't touching", state.name(&id))));
            }
            ev.push(Event::Did { id: b.id.clone(), what: format!("feels {}", state.name(&id)), touch: None });
            Ok(())
        }
        "capacity" | "can_carry" => {
            let kg: f32 = arg0.trim().trim_end_matches("kg").trim().parse().map_err(|_| no("bad-claim", "capacity(kg)"))?;
            ev.push(Event::Capacity { id: b.id.clone(), kg });
            Ok(())
        }
        // Getting over and up things (parkour). The room thing is made if new.
        "climb" | "scale" | "clamber" | "hang" | "dangle" | "vault" | "hop_over" | "leap_over" | "mantle" | "climb_up" | "pull_up" => {
            // From a ledge or a pipe a body can still climb on, pull up or hang.
            if hanging_on(state, b).is_none() || matches!(v, "vault" | "hop_over" | "leap_over") {
                mobile(state, b, p, forced)?;
            } else if let Some(c) = state.pinned_by(&b.id) {
                return Err(no("pinned", format!("{who} is pinned by {}", state.name(&c.from))));
            }
            let thing = state::anchor_name(keyed(&c.args, "on").or(keyed(&c.args, "over")).or(keyed(&c.args, "from")).unwrap_or(arg0));
            if thing.is_empty() {
                return Err(no("bad-claim", format!("{v} what? Name the thing, like {v}(wall)")));
            }
            let on_thing = |h: &str| state.from(&b.id).any(|c| c.limb == h && c.anchor().is_some());
            let free: Vec<&str> = ["hand_r", "hand_l"].into_iter().filter(|h| on_thing(h) || limb_free(state, b, p, h).is_ok()).collect();
            let full: Vec<String> = ["hand_r", "hand_l"].into_iter().filter(|h| !free.contains(h)).map(str::to_string).collect();
            let Some(hand) = free.first() else {
                return Err(no("hands-full", format!("{who} has no free hand to {} the {thing} (drop something, or jump it)", v.replace('_', " "))));
            };
            if !state.anchors.contains(&thing) {
                ev.push(Event::Anchor { name: thing.clone() });
            }
            match v {
                "vault" | "hop_over" | "leap_over" => {
                    if matches!(b.base(p), "prone" | "supine" | "sitting" | "all_fours" | "kneeling" | "held") {
                        return Err(no("not-on-their-feet", format!("{who} is {}; they'd have to get up to vault", posture_words(b, p))));
                    }
                    if b.load_tier(p) == "overloaded" {
                        return Err(no("overloaded", format!("{who} carries too much to vault the {thing}")));
                    }
                    ev.push(Event::Did { id: b.id.clone(), what: format!("vaults over the {thing}, one hand on it"), touch: None });
                }
                "mantle" | "climb_up" | "pull_up" => {
                    for h in &free {
                        if on_thing(h) {
                            ev.push(Event::Release { id: b.id.clone(), limb: Some(h.to_string()), to: None });
                        }
                    }
                    ev.push(Event::Posture { id: b.id.clone(), slug: "crouching".into(), lifted: vec![], custom: None });
                    ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: "foot_l".into(), kind: Kind::FootOn, to: format!("anchor:{thing}"), region: None, pin: false, with: None, gated: None, spot: None } });
                    ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: "foot_r".into(), kind: Kind::FootOn, to: format!("anchor:{thing}"), region: None, pin: false, with: None, gated: None, spot: None } });
                    ev.push(Event::Did { id: b.id.clone(), what: format!("pulls up onto the {thing}"), touch: None });
                }
                _ => {
                    let hanging = matches!(v, "hang" | "dangle");
                    if b.load_tier(p) == "overloaded" {
                        return Err(no("overloaded", format!("{who} carries too much to {v} on the {thing}")));
                    }
                    ev.push(Event::Posture { id: b.id.clone(), slug: if hanging { "hanging" } else { "climbing" }.into(), lifted: full.clone(), custom: None });
                    for h in free.iter().filter(|h| on_thing(h)) {
                        ev.push(Event::Release { id: b.id.clone(), limb: Some(h.to_string()), to: None });
                    }
                    for h in &free {
                        ev.push(Event::Touch { contact: Contact { from: b.id.clone(), limb: h.to_string(), kind: Kind::Holds, to: format!("anchor:{thing}"), region: None, pin: false, with: None, gated: None, spot: None } });
                    }
                    let _ = hand;
                }
            }
            Ok(())
        }
        "roll" | "tumble" | "dive" | "somersault" | "flip" | "slide" | "land" | "drop_down" | "jump_down" => {
            if matches!(v, "land" | "drop_down" | "jump_down") && hanging_on(state, b).is_some() {
                ev.push(Event::Release { id: b.id.clone(), limb: None, to: None });
            } else {
                mobile(state, b, p, forced)?;
            }
            if matches!(v, "land" | "drop_down" | "jump_down") {
                ev.push(Event::Posture { id: b.id.clone(), slug: "crouching".into(), lifted: vec![], custom: None });
            }
            let thing = arg0.trim();
            ev.push(Event::Did { id: b.id.clone(), what: if thing.is_empty() { says_verb(v) } else { format!("{} {}", says_verb(v), thing.replace('_', " ")) }, touch: None });
            Ok(())
        }
        // Defence: only whether the body can make it; the fight says if it works.
        "parry" | "block" | "deflect" | "bind" => {
            let tool = b.held.iter().find(|h| p.item(&h.item).is_some_and(|i| i.is_weapon() || i.tags.iter().any(|t| t == "shield")));
            match tool {
                Some(h) => ev.push(Event::Did { id: b.id.clone(), what: format!("{} with the {}", says_verb(v), h.label), touch: None }),
                None if v == "block" => ev.push(Event::Did { id: b.id.clone(), what: "blocks with their arm".into(), touch: None }),
                None => return Err(no("not-holding", format!("{who} has nothing in hand to {v} with"))),
            }
            Ok(())
        }
        "dodge" | "duck" | "evade" | "sidestep" | "slip" => {
            mobile(state, b, p, forced)?;
            if matches!(b.base(p), "prone" | "supine") {
                return Err(no("not-on-their-feet", format!("{who} is {}; they can only roll aside", posture_words(b, p))));
            }
            ev.push(Event::Did { id: b.id.clone(), what: says_verb(v), touch: None });
            Ok(())
        }
        "jump" | "leap" => {
            mobile(state, b, p, forced)?;
            if matches!(b.base(p), "prone" | "supine" | "sitting" | "all_fours" | "kneeling") {
                return Err(no("not-on-their-feet", format!("{who} is {}; they'd have to get up first", posture_words(b, p))));
            }
            if b.load_tier(p) == "overloaded" {
                return Err(no("overloaded", format!("{who} carries {} kg, over what they can manage ({} kg)", pack::trim_kg(b.load_kg(p)), pack::trim_kg(b.capacity_kg))));
            }
            ev.push(Event::Did { id: b.id.clone(), what: "jumps".into(), touch: None });
            Ok(())
        }
        _ => {
            let unarmed = STRIKES.iter().find(|(k, _)| *k == v).map(|(_, l)| *l);
            if unarmed.is_none() && !WEAPON_VERBS.contains(&v) {
                return Err(no("unknown-verb", format!("\"{v}\" isn't one of Kyma's body verbs")));
            }
            strike(state, p, b, v, unarmed, arg0, ev)
        }
    }
}

fn strike(state: &State, p: &Pack, b: &Body, v: &str, unarmed: Option<&str>, arg0: &str, ev: &mut Vec<Event>) -> Result<(), Refusal> {
    let who = b.name.as_str();
    let (with, to) = match arrow(arg0) {
        Some((w, t)) => (Some(w), t),
        None => (None, arg0.to_string()),
    };
    let Target::Body { id, region, spot } = target_of(state, p, &to)? else {
        ev.push(Event::Did { id: b.id.clone(), what: format!("{} the {}", says_verb(v), to.trim()), touch: None });
        return Ok(());
    };
    let t = state.body(&id).expect("resolved");
    gate_all(state, &[region.as_deref().and_then(|r| gated_part(t, r))], &[b, t], "that")?;
    let range = state.range(&b.id, &id);
    // A held weapon named, or the weapon in hand when the verb is a weapon verb.
    let weapon: Option<&Held> = match &with {
        Some(w) => {
            let (slug, _, _) = named_item(p, w);
            b.held.iter().find(|h| h.item == slug)
        }
        None if unarmed.is_none() => b.held.iter().find(|h| pack::base().item(&h.item).is_some_and(|i| i.is_weapon())),
        None => None,
    };
    let what = region.as_deref().map(|r| format!("{}'s {}", t.name, spot.as_deref().map(spot_words).unwrap_or_else(|| region_words(r)))).unwrap_or_else(|| t.name.clone());
    if let Some(h) = weapon {
        let def = pack::base().item(&h.item);
        let reach = def.and_then(|d| d.reach.as_deref()).and_then(Range::parse).unwrap_or(Range::Adjacent);
        if let Some(pin) = state.pinned_by(&b.id) {
            if h.hands.len() == 2 || def.is_some_and(|d| d.cm.unwrap_or(0) > 100) {
                return Err(no("pinned", format!("{who} is pinned by {}; there's no room to swing the {}", state.name(&pin.from), h.label)));
            }
        }
        for hand in &h.hands {
            if let Some(c) = state.onto(&b.id).find(|c| matches!(c.kind, Kind::Holds) && c.region.as_ref().is_some_and(|r| arm_chain(side(hand).unwrap_or("r")).contains(r))) {
                return Err(no("limb-held", format!("{} is holding {who}'s {}", state.name(&c.from), region_words(c.region.as_deref().unwrap_or(hand)))));
            }
        }
        if range > reach {
            return Err(no("out-of-reach", format!("{} is {} from {who}; a {} reaches only {}", t.name, range.word(), h.label, reach.word())));
        }
        if reach >= Range::Near && range == Range::Contact {
            return Err(no("too-close-for-weapon", format!("{who} is in contact with {}; a {} is too long to use this close", t.name, h.label)));
        }
        if reach == Range::Far && range <= Range::Adjacent && def.is_some_and(|d| d.tags.iter().any(|x| x == "ranged")) && h.label.contains("bow") {
            return Err(no("too-close-for-weapon", format!("{} is too close to draw a bow on", t.name)));
        }
        if state.relative(&b.id, &id) == "behind" {
            return Err(no("behind-them", format!("{} is behind {who}; turn to face them first", t.name)));
        }
        ev.push(Event::Did { id: b.id.clone(), what: format!("{} at {what} with the {}", says_verb(v), h.label), touch: None });
        return Ok(());
    }
    if let Some(w) = &with {
        if pack::base().item_named(w).is_some() {
            return Err(no("not-holding", format!("{who} isn't holding a {}; draw it first", w.trim())));
        }
    }
    let limb_arg = with.clone().unwrap_or_else(|| unarmed.unwrap_or("hand").to_string());
    let limb = limb_of(state, b, p, &limb_arg)?;
    gate_all(state, &[gated_part(b, &limb)], &[b, t], "that")?;
    limb_free(state, b, p, &limb)?;
    if let Some(r) = effect_block(b, &limb, v, "act") {
        return Err(r);
    }
    if range > Range::Adjacent {
        return Err(no("out-of-reach", format!("{} is {} from {who}; step closer first", t.name, range.word())));
    }
    if state.relative(&b.id, &id) == "behind" && !matches!(limb_class(&limb), "foot" | "elbow" | "head") {
        return Err(no("behind-them", format!("{} is behind {who}; only a back kick, elbow or head can reach without turning", t.name)));
    }
    if let Some(r) = row_blocks(p, b, &limb, Some(t), region.as_deref()) {
        return Err(r);
    }
    ev.push(Event::Did { id: b.id.clone(), what: format!("{} at {what} with their {}", says_verb(v), region_words(&limb)), touch: None });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::claims::parse_line;
    use super::*;

    pub fn scene() -> State {
        let mut s = State { on: true, ..Default::default() };
        for (id, name) in [("kai", "Kai"), ("vol", "Vol")] {
            s.apply(&Event::Enter { id: id.into(), name: name.into(), rig: None }, 0, "engine", "");
        }
        s
    }

    fn run(s: &mut State, line: &str) -> Verdict {
        let v = judge(s, &parse_line(line).unwrap(), None);
        if v.ok() {
            for e in &v.events {
                s.apply(e, 0, "gm", line);
            }
        }
        v
    }

    fn reason(v: &Verdict) -> &str {
        v.refusal.as_ref().map(|r| r.reason.as_str()).unwrap_or("ok")
    }

    #[test]
    fn the_first_age_told_in_play_is_logged_and_after_that_only_the_table_moves_it_between_adult_ages() {
        let mut s = scene();
        // A character's reply states its own age: logged, a range by its lower end.
        let by = |s: &State, line: &str, only: &str| judge(s, &parse_line(line).unwrap(), Some(only));
        let v = by(&s, "Vol: age(mid-20s)", "vol");
        assert_eq!(reason(&v), "ok");
        s.apply(&v.events[0], 0, "npc", "");
        assert_eq!(s.body("vol").unwrap().age, Some(25));
        assert!(s.body("vol").unwrap().adult);
        // Told again by a reply: refused, and the same age again is nothing.
        assert_eq!(reason(&by(&s, "Vol: age(40)", "vol")), "age-set");
        assert_eq!(reason(&by(&s, "Vol: age(25)", "vol")), "ok");
        // The table may move it between adult ages, not below 18.
        assert_eq!(reason(&run(&mut s, "Vol: age(50)")), "ok");
        assert_eq!(s.body("vol").unwrap().age, Some(50));
        assert_eq!(reason(&run(&mut s, "Vol: age(16)")), "age-set");
        // A range reads by its lower end: "late teens" gives none, "17 to 20" is a minor.
        assert_eq!(reason(&run(&mut s, "Kai: age(late teens)")), "bad-claim");
        assert_eq!(reason(&run(&mut s, "Kai: age(17 to 20)")), "ok");
        assert!(!s.body("kai").unwrap().adult);
        // Told under 18, the age is fixed inside the session: the table cannot raise it.
        let v = run(&mut s, "Kai: age(30)");
        assert_eq!(reason(&v), "age-fixed");
        assert_eq!(s.body("kai").unwrap().age, Some(17));
    }

    #[test]
    fn everyone_has_hair_and_hips_and_a_character_may_have_a_tail_horns_or_wings() {
        let mut s = scene();
        run(&mut s, "Kai: step(toward=Vol)");
        // Hair and hips are on every body, like a nape.
        assert_eq!(reason(&run(&mut s, "Kai: touch(hand_r -> Vol.hair)")), "ok");
        assert_eq!(reason(&run(&mut s, "Kai: touch(hand_l -> Vol.hip)")), "ok");
        // A tail isn't, until the card gives one; then it is, ungated, by any of its words.
        let v = run(&mut s, "Kai: release(all)");
        assert_eq!(reason(&v), "ok");
        let refused = run(&mut s, "Kai: touch(hand_r -> Vol.tail)");
        assert_eq!(reason(&refused), "no-such-region");
        assert!(refused.refusal.unwrap().say.contains("isn't tracking a \"tail\" in this game"));
        let found = super::super::port::scan("Vol is a tiefling with a barbed tail and two curling horns, wings folded on her back.", false, false);
        let ids: Vec<&str> = found.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["tail", "horn_l", "horn_r", "wing_l", "wing_r"], "ported without any age or setting");
        assert!(found.iter().all(|p| p.tier.is_none()), "never gated");
        s.apply(&Event::Parts { id: "vol".into(), parts: found, port: true }, 0, "engine", "");
        assert_eq!(reason(&run(&mut s, "Kai: touch(hand_r -> Vol.tail_tip)")), "ok");
        assert_eq!(reason(&run(&mut s, "Kai: touch(hand_l -> Vol.left horn)")), "ok");
        run(&mut s, "Kai: release(all)");
        assert_eq!(reason(&run(&mut s, "Kai: touch(hand_l -> Vol.brow_horn)")), "ok");
    }

    #[test]
    fn wear_with_a_target_dresses_that_body_if_they_are_in_reach() {
        let mut s = scene();
        assert_eq!(reason(&run(&mut s, "Kai: wear(coat@back, target=Vol)")), "out-of-reach");
        run(&mut s, "Kai: step(toward=Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: wear(coat@back, target=Vol)")), "ok");
        assert_eq!(s.body("vol").unwrap().worn.len(), 1, "on Vol");
        assert!(s.body("kai").unwrap().worn.is_empty(), "not on Kai");
        assert_eq!(reason(&run(&mut s, "Kai: wear(coat, target=Nobody)")), "unknown-target");
        assert_eq!(reason(&run(&mut s, "Kai: wear(coat, target=Kai)")), "ok", "target is yourself");
        assert_eq!(s.body("kai").unwrap().worn.len(), 1);
    }

    #[test]
    fn t3_pin_needs_the_target_down_and_traps_their_legs() {
        let mut s = scene();
        assert_eq!(reason(&run(&mut s, "Kai: pin(foot_l -> Vol.neck)")), "out-of-reach");
        run(&mut s, "Kai: step(toward=Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: pin(foot_l -> Vol.neck)")), "cant-pin-standing");
        run(&mut s, "Vol: assume(supine)");
        assert_eq!(reason(&run(&mut s, "Kai: pin(foot_l -> Vol.neck)")), "ok");
        assert_eq!(s.body("vol").unwrap().posture, "pinned");
        // T4: the pinned body's kick is refused with a reason the model can use.
        let v = run(&mut s, "Vol: kick(foot_r -> Kai.head)");
        assert_eq!(reason(&v), "pinned-legs-trapped");
        assert!(v.refusal.unwrap().say.contains("pinned down by Kai"));
        // Hands are free unless held.
        assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Kai.ankle_l)")), "ok");
        assert_eq!(reason(&run(&mut s, "Vol: stand()")), "pinned");
        // T5: release, and the pinned body is on its back and may rise.
        run(&mut s, "Kai: release(foot_l)");
        assert_eq!(s.body("vol").unwrap().posture, "supine");
        run(&mut s, "Vol: release(all)");
        assert_eq!(reason(&run(&mut s, "Vol: stand()")), "ok");
    }

    #[test]
    fn t6_support_limbs_are_committed_until_lifted() {
        let mut s = scene();
        run(&mut s, "Vol: assume(all_fours)");
        run(&mut s, "Kai: step(toward=Vol)");
        // Reaching out with a supporting hand lifts it: all fours minus the right hand.
        assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Kai.ankle_l)")), "ok");
        assert_eq!(s.body("vol").unwrap().support(pack::base()), vec!["hand_l", "knee_l", "knee_r"]);
        assert!(posture_words(s.body("vol").unwrap(), pack::base()).contains("right hand lifted"));
        // Letting go puts it back down.
        run(&mut s, "Vol: release(hand_r)");
        assert_eq!(s.body("vol").unwrap().support(pack::base()).len(), 4);
        assert_eq!(reason(&run(&mut s, "Vol: assume(standing - hand_r)")), "not-a-support");
        // The last support can't be used: hanging by one hand, that hand can't grab.
        run(&mut s, "Vol: assume(hanging - hand_l)");
        assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Kai.ankle_l)")), "support-limb-committed");
    }

    #[test]
    fn t7_the_thief_behind_you_can_be_felt_not_seen() {
        let mut s = scene();
        run(&mut s, "Kai: turn_away(Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: see(Vol)")), "not-facing-target");
        assert_eq!(reason(&run(&mut s, "Kai: feel(Vol)")), "not-in-contact");
        run(&mut s, "Vol: step(toward=Kai)");
        run(&mut s, "Vol: touch(hand_r -> Kai.back)");
        assert_eq!(reason(&run(&mut s, "Kai: feel(Vol)")), "ok");
        assert_eq!(reason(&run(&mut s, "Kai: punch(hand_r -> Vol.face)")), "behind-them");
        assert_eq!(reason(&run(&mut s, "Kai: elbow(elbow_r -> Vol.face)")), "ok");
        run(&mut s, "Kai: face(Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: see(Vol)")), "ok");
    }

    #[test]
    fn local_model_verbs_and_defence() {
        let mut s = State::default();
        for e in [
            Event::Track { on: true },
            Event::Enter { id: "a".into(), name: "Ana".into(), rig: None },
            Event::Enter { id: "b".into(), name: "Bo".into(), rig: None },
            Event::Range { a: "a".into(), b: "b".into(), range: Range::Adjacent },
        ] {
            s.apply(&e, 0, "gm", "");
        }
        let j = |s: &State, l: &str| judge(s, &parse_line(l).unwrap(), None);
        assert!(j(&s, "Ana: grapple(hand_r -> Bo.wrist_l)").refusal.is_none());
        assert!(j(&s, "Ana: tackle(Bo)").refusal.is_none());
        assert_eq!(j(&s, "Ana: parry()").refusal.unwrap().reason, "not-holding");
        assert!(j(&s, "Ana: block()").refusal.is_none(), "an arm can block");
        assert!(j(&s, "Ana: dodge()").refusal.is_none());
        for e in j(&s, "Ana: collapse()").events {
            s.apply(&e, 1, "gm", "");
        }
        assert_eq!(j(&s, "Ana: dodge()").refusal.unwrap().reason, "not-on-their-feet");
    }

    #[test]
    fn verbs_read_in_the_third_person() {
        assert_eq!(says_verb("parry"), "parries");
        assert_eq!(says_verb("punch"), "punches");
        assert_eq!(says_verb("cut"), "cuts");
        assert_eq!(says_verb("slay"), "slays");
    }

    #[test]
    fn parkour_needs_a_free_hand_and_a_glass_takes_one() {
        let mut s = State::default();
        for e in [Event::Track { on: true }, Event::Enter { id: "a".into(), name: "Ana".into(), rig: None }] {
            s.apply(&e, 0, "gm", "");
        }
        let j = |s: &State, l: &str| judge(s, &parse_line(l).unwrap(), None);
        let mut play = |s: &mut State, l: &str| {
            let v = j(s, l);
            assert!(v.refusal.is_none(), "{l}: {:?}", v.refusal);
            for e in v.events {
                s.apply(&e, 1, "gm", l);
            }
        };
        play(&mut s, "Ana: take(glass, hand_r)");
        play(&mut s, "Ana: vault(market stall)");
        play(&mut s, "Ana: climb(drainpipe)");
        assert_eq!(s.body("a").unwrap().posture, "climbing");
        assert_eq!(s.from("a").filter(|c| c.anchor() == Some("drainpipe")).count(), 1, "one hand on the pipe, the glass in the other");
        assert_eq!(j(&s, "Ana: take(dagger, hand_l)").refusal.map(|r| r.reason), Some("limb-committed".into()), "the free hand is on the pipe");
        // The pipe hand can move on to a ledge; a body with both hands full can't climb at all.
        assert!(j(&s, "Ana: roll()").refusal.is_none());
        // Up the pipe to a ledge, hang, pull up: never stuck hanging.
        play(&mut s, "Ana: hang(ledge)");
        assert_eq!(j(&s, "Ana: step(away=ledge)").refusal.map(|r| r.reason), Some("hanging".into()));
        play(&mut s, "Ana: mantle(balcony)");
        let a = s.body("a").unwrap();
        assert_eq!((a.posture.as_str(), a.held.len()), ("crouching", 1), "up, glass still in hand");
        assert!(s.from("a").all(|c| c.anchor() == Some("balcony")), "{:?}", s.contacts);
        assert_ne!(j(&s, "Ana: kick(foot_r -> ledge)").refusal.map(|r| r.reason), Some("limb-committed".into()), "a foot standing on the balcony can still kick");
        play(&mut s, "Ana: hang(ledge)");
        play(&mut s, "Ana: release(hand_l)");
        assert_eq!(s.body("a").unwrap().posture, "crouching", "letting go of the last grip drops you");
        play(&mut s, "Ana: release(hand_l)");
        assert_eq!(s.body("a").unwrap().held.len(), 1, "a named hand with nothing on it lets go of nothing");
        play(&mut s, "Ana: take(dagger, hand_l)");
        assert_eq!(j(&s, "Ana: climb(wall)").refusal.map(|r| r.reason), Some("hands-full".into()));
    }

    #[test]
    fn guards_are_plain_words_and_need_a_weapon() {
        let mut s = State::default();
        for e in [Event::Track { on: true }, Event::Enter { id: "a".into(), name: "Ana".into(), rig: None }] {
            s.apply(&e, 0, "gm", "");
        }
        let j = |s: &State, l: &str| judge(s, &parse_line(l).unwrap(), None);
        assert_eq!(j(&s, "Ana: guard(high)").refusal.unwrap().reason, "not-holding");
        assert!(j(&s, "Ana: guard()").refusal.is_none(), "on guard with bare hands");
        for e in j(&s, "Ana: draw(longsword, both)").events {
            s.apply(&e, 1, "gm", "");
        }
        for (claim, slug) in [("Ana: guard(high)", "high_guard"), ("Ana: assume(ochs)", "face_guard"), ("Ana: assume(chudan)", "middle_guard"), ("Ana: guard(low)", "low_guard"), ("Ana: stance(waki)", "hidden_guard")] {
            let v = j(&s, claim);
            assert!(v.refusal.is_none(), "{claim}: {:?}", v.refusal);
            assert!(matches!(&v.events[0], Event::Posture { slug: x, .. } if x == slug), "{claim}");
        }
        for e in j(&s, "Ana: kneel()").events {
            s.apply(&e, 2, "gm", "");
        }
        let v = j(&s, "Ana: guard(low)");
        assert!(matches!(&v.events[0], Event::Posture { slug, custom: Some(w), .. } if slug == "kneeling" && w.contains("low guard")), "{:?}", v.events);
    }

    #[test]
    fn weapons_have_reach_hands_and_weight() {
        let mut s = scene();
        assert_eq!(reason(&run(&mut s, "Kai: draw(spear, hand_r)")), "too-heavy-one-handed");
        assert_eq!(reason(&run(&mut s, "Kai: draw(spear)")), "ok");
        assert_eq!(s.body("kai").unwrap().held[0].hands.len(), 2);
        // Near: the spear reaches, a fist doesn't.
        assert_eq!(reason(&run(&mut s, "Kai: strike(spear -> Vol.chest)")), "ok");
        assert_eq!(reason(&run(&mut s, "Vol: punch(hand_r -> Kai.face)")), "out-of-reach");
        run(&mut s, "Vol: step(toward=Kai)");
        run(&mut s, "Vol: grab(hand_l -> Kai.wrist_r)");
        assert_eq!(reason(&run(&mut s, "Kai: strike(spear -> Vol.chest)")), "limb-held");
        assert_eq!(reason(&run(&mut s, "Kai: grab(hand_l -> Vol.wrist_l)")), "hand-full");
        run(&mut s, "Vol: release(all)");
        run(&mut s, "Vol: touch(hand_l -> Kai.shoulder_r)");
        assert_eq!(reason(&run(&mut s, "Kai: strike(spear -> Vol.chest)")), "too-close-for-weapon");
        assert_eq!(reason(&run(&mut s, "Vol: strike(dagger -> Kai.chest)")), "not-holding");
        // A longsword is hand-and-a-half: one hand or two.
        run(&mut s, "Vol: draw(longsword)");
        assert_eq!(s.body("vol").unwrap().held[0].hands, vec!["hand_r"]);
    }

    #[test]
    fn wearing_tolerates_the_weird_and_load_counts_weight() {
        let mut s = scene();
        run(&mut s, "Vol: wear(earrings@foot_r)");
        assert!(s.body("vol").unwrap().worn[0].weird);
        run(&mut s, "Vol: wear(mail_shirt)");
        run(&mut s, "Vol: wear(shield@back)");
        run(&mut s, "Vol: draw(halberd)");
        let v = s.body("vol").unwrap();
        assert_eq!(v.load_tier(pack::base()), "burdened", "16.7 kg of 30");
        run(&mut s, "Vol: wear(backpack)");
        for _ in 0..1 {}
        let mut heavy = s.clone();
        heavy.apply(&Event::Capacity { id: "vol".into(), kg: 10.0 }, 0, "gm", "");
        assert_eq!(heavy.body("vol").unwrap().load_tier(pack::base()), "overloaded");
        assert_eq!(reason(&run(&mut heavy, "Vol: jump()")), "overloaded");
        assert_eq!(reason(&run(&mut s, "Vol: take_off(cloak)")), "not-wearing");
    }

    #[test]
    fn clothes_layer_from_the_skin_out_and_pairs_cover_both_sides() {
        let mut s = scene();
        run(&mut s, "Vol: wear(gambeson)");
        run(&mut s, "Vol: wear(mail_shirt)");
        assert_eq!(reason(&run(&mut s, "Vol: wear(shirt)")), "layer-order", "no shirt over the mail");
        assert_eq!(reason(&run(&mut s, "Vol: take_off(gambeson)")), "layer-order", "the mail comes off first");
        run(&mut s, "Vol: wear(boots)");
        run(&mut s, "Vol: wear(cloak)");
        let v = s.body("vol").unwrap();
        let top = v.outermost();
        assert_eq!(top.get("foot_r").map(|w| w.item.as_str()), Some("boots"), "boots cover both feet");
        assert_eq!(top.get("chest").map(|w| w.item.as_str()), Some("mail_shirt"));
        assert_eq!(top.get("shoulder_l").map(|w| w.item.as_str()), Some("cloak"));
        assert!(!top.contains_key("head"));
        let words = super::super::wears_words(v);
        assert_eq!(words, "cloak (back, shoulders) over mail shirt (chest, waist, upper arms) over gambeson; boots (feet, ankles, shins, calves)");
        assert_eq!(reason(&run(&mut s, "Vol: take_off(mail_shirt)")), "layer-order", "the cloak lies over the mail's shoulders");
        run(&mut s, "Vol: take_off(cloak)");
        assert_eq!(reason(&run(&mut s, "Vol: take_off(mail_shirt)")), "ok");
        assert_eq!(reason(&run(&mut s, "Vol: wear(helmet@waist)")), "ok", "hung at the belt it's not a layer");
    }

    #[test]
    fn a_character_moves_only_itself_and_lying_down_limits_kicks() {
        let mut s = scene();
        let v = judge(&s, &parse_line("Kai: assume(kneeling)").unwrap(), Some("vol"));
        assert_eq!(reason(&v), "not-your-body");
        run(&mut s, "Vol: step(toward=Kai)");
        run(&mut s, "Vol: assume(prone)");
        assert_eq!(reason(&run(&mut s, "Vol: kick(foot_r -> Kai.head)")), "grounded-leg-reach");
        assert_eq!(reason(&run(&mut s, "Vol: kick(foot_r -> Kai.knee_l)")), "ok");
        // Free words where the library has no posture: kept, flagged.
        run(&mut s, "Kai: assume(half-turned on one heel)");
        assert!(s.body("kai").unwrap().custom.is_some());
    }

    #[test]
    fn grabbing_holds_and_stepping_away_needs_a_release() {
        let mut s = scene();
        run(&mut s, "Kai: step(toward=Vol)");
        run(&mut s, "Kai: grab(hand_r -> Vol.wrist_l)");
        assert_eq!(s.range("kai", "vol"), Range::Contact);
        assert_eq!(reason(&run(&mut s, "Vol: step(away=Kai)")), "held-by");
        assert_eq!(reason(&run(&mut s, "Kai: step(away=Vol)")), "still-holding");
        assert_eq!(reason(&run(&mut s, "Vol: punch(hand_l -> Kai.face)")), "limb-held");
        run(&mut s, "Kai: let_go(Vol)");
        assert_eq!(reason(&run(&mut s, "Vol: step(away=Kai)")), "ok");
        assert_eq!(s.range("kai", "vol"), Range::Near);
        assert_eq!(reason(&run(&mut s, "Kai: lean(back -> wall)")), "ok");
        assert!(s.anchors.contains(&"wall".to_string()));
        assert_eq!(s.body("kai").unwrap().posture, "leaning");
        assert_eq!(reason(&run(&mut s, "Kai: grab(hand_r -> Zed.wrist_l)")), "unknown-target");
    }

    #[test]
    fn clothing_words_land_on_the_verbs_they_mean() {
        let mut s = scene();
        for (claim, want) in [("Vol: slip_on(shirt)", "ok"), ("Vol: throw_on(cloak)", "ok"), ("Vol: button_up(shirt)", "ok")] {
            assert_eq!(reason(&run(&mut s, claim)), want, "{claim}");
        }
        assert_eq!(s.body("vol").unwrap().worn.len(), 2, "buttoning up a shirt already on adds nothing");
        assert_eq!(reason(&run(&mut s, "Vol: unbutton(shirt)")), "layer-order", "the cloak is over it");
        for claim in ["Vol: shrug_off(cloak)", "Vol: unbutton(shirt)"] {
            assert_eq!(reason(&run(&mut s, claim)), "ok", "{claim}");
        }
        assert!(s.body("vol").unwrap().worn.is_empty());
        run(&mut s, "Vol: wear(boots)");
        run(&mut s, "Kai: step(toward=Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: yank_off(boots, from=Vol)")), "ok");
        assert_eq!(s.body("kai").unwrap().held[0].item, "boots");
        // Still nothing the gate knows: dropped, and counted.
        assert_eq!(reason(&run(&mut s, "Vol: smooch(Kai)")), "unknown-verb");
    }

    #[test]
    fn pulled_down_stays_worn_and_comes_outside_in() {
        let mut s = scene();
        for c in ["Vol: wear(stockings)", "Vol: wear(trousers)", "Vol: wear(cloak)"] {
            assert_eq!(reason(&run(&mut s, c)), "ok", "{c}");
        }
        assert_eq!(reason(&run(&mut s, "Vol: pull_down(stockings)")), "layer-order", "the trousers are over them");
        assert_eq!(reason(&run(&mut s, "Vol: pull_down(trousers)")), "ok");
        let v = s.body("vol").unwrap();
        assert!(v.worn.iter().any(|w| w.item == "trousers" && w.down), "still worn");
        assert_eq!(v.outermost().get("thigh_l").map(|w| w.item.as_str()), Some("stockings"));
        assert!(super::super::wears_words(v).ends_with("trousers [pulled down]"), "{}", super::super::wears_words(v));
        assert_eq!(reason(&run(&mut s, "Vol: pull_down(stockings)")), "ok", "nothing up over them now");
        assert_eq!(reason(&run(&mut s, "Vol: pull_up(trousers)")), "ok");
        assert!(!s.body("vol").unwrap().worn.iter().find(|w| w.item == "trousers").unwrap().down);
        assert_eq!(reason(&run(&mut s, "Vol: pull_down(gloves)")), "not-wearing");
        // On someone else: in reach, with a free hand.
        assert_eq!(reason(&run(&mut s, "Kai: pull_down(trousers, from=Vol)")), "out-of-reach");
        run(&mut s, "Kai: step(toward=Vol)");
        assert_eq!(reason(&run(&mut s, "Kai: pull_down(trousers, from=Vol)")), "ok");
        // pull_up of a thing in the room is still a climb.
        assert_eq!(reason(&run(&mut s, "Kai: pull_up(ledge)")), "ok");
        assert_eq!(s.body("kai").unwrap().posture, "crouching");
    }

    #[test]
    fn sitting_on_someone_rests_on_their_part() {
        let mut s = scene();
        assert_eq!(reason(&run(&mut s, "Vol: sit_on(Kai.thigh_l)")), "out-of-reach");
        run(&mut s, "Kai: sit_on(bench)");
        run(&mut s, "Vol: step(toward=Kai)");
        assert_eq!(reason(&run(&mut s, "Vol: sit_on(Kai.thigh_l)")), "ok");
        let c = s.from("vol").next().unwrap();
        assert_eq!((c.to.as_str(), c.region.as_deref(), c.kind), ("kai", Some("thigh_l"), Kind::RestsOn));
        assert_eq!(s.body("vol").unwrap().posture, "sitting");
        assert_eq!(reason(&run(&mut s, "Vol: lean_on(back -> Kai.chest)")), "ok");
        assert_eq!(reason(&run(&mut s, "Vol: sit_on(chair)")), "ok", "furniture is unchanged");
    }
}
