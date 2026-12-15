//! Items that grow by accept (Final VM Run slice 2b). A claim that names an
//! item no loaded pack has is not refused and not guessed into the record: it
//! becomes a **pending item**. The refusal is held like any waiting claim, the
//! story carries on as narration, and the table sees a "new item?" chip. The
//! person accepts it (the item is written to their own "My items" pack by the
//! host, and the held claims land through `recheck`, so the hold, the pass, the
//! set-down get their body rows) or declines it (it stays narration, "not
//! tracked"). Never silent either way. This file owns the words: which claim
//! brings an item in, a small default guess for it, and the pending list.

use serde::Serialize;

use super::claims::{self, Claim};
use super::pack;
use super::state::State;

/// The waiting refusal's reason for a claim naming an item nobody has.
pub const REASON: &str = "new-item";

/// Verbs that bring an item into someone's hands or onto their body: these are
/// the ones that can name something new. Giving, dropping and putting away need
/// it held already, so they follow once it is.
const TAKES: &[&str] = &["draw", "wield", "ready", "pick_up", "take", "unsheathe", "hold", "carry", "grasp", "lift", "wear", "put_on", "don", "equip", "fit"];

/// The name of the item a claim brings in, if it brings one in (`wear(cloak@back)`,
/// `put_on(ring -> Mara.hand_l)`, `pick_up(glass of lemonade)`).
pub fn introduced(c: &Claim) -> Option<String> {
    let v = pack::verb_word(&c.verb).unwrap_or(&c.verb);
    if !TAKES.contains(&v) {
        return None;
    }
    let a0 = c.args.first()?.trim();
    let name = a0.split("->").next().unwrap_or(a0).split('@').next().unwrap_or(a0).trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// A small default for an item Kyma has never met, from the words in its name.
/// It is a guess the person can change after accepting it; `small` marks the
/// ones that are plain props (a cup, a letter, a key), the only kind the
/// optional auto-accept takes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Guess {
    pub slug: String,
    pub label: String,
    pub kg: f32,
    pub hands: String,
    pub usual: String,
    pub allowed: Vec<String>,
    pub tags: Vec<String>,
    pub small: bool,
    /// Why this guess, in words ("a drinking vessel: small, one hand, light").
    pub basis: String,
}

const VESSELS: &[&str] = &["cup", "glass", "mug", "goblet", "tankard", "flagon", "bottle", "flask", "vial", "bowl", "jug", "pitcher", "chalice", "tumbler", "ladle", "plate", "spoon", "fork"];
const PAPER: &[&str] = &["letter", "note", "scroll", "book", "map", "ledger", "page", "parchment", "tome", "journal", "pamphlet", "seal", "envelope"];
const TRINKETS: &[&str] = &["key", "coin", "ring", "bell", "candle", "pen", "quill", "token", "dice", "charm", "amulet", "pouch", "purse", "locket", "badge", "whistle", "apple", "bread", "loaf", "cheese", "pie", "sweet", "bone", "chalk"];
const WEAPONISH: &[&str] = &["blade", "sword", "spear", "bow", "club", "staff", "hammer", "hook", "whip", "axe", "pike", "lance", "dirk", "cudgel", "cleaver", "crossbow", "sling", "bludgeon", "mace", "flail", "shield", "pick", "pistol", "gun"];
const WORN: &[&str] = &["cloak", "hat", "hood", "cap", "scarf", "gloves", "glove", "boots", "boot", "belt", "coat", "robe", "vest", "mask", "veil", "crown", "circlet", "armour", "armor", "helm", "helmet", "gauntlet", "tunic", "shirt", "sash"];

pub fn guess(label: &str) -> Guess {
    let label = label.trim().to_string();
    let slug = pack::slugify(&label);
    let words: Vec<String> = slug.split('_').map(str::to_string).collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(&w.as_str()) || set.iter().any(|s| w.strip_suffix('s') == Some(*s)));
    let hand = |kg: f32, tags: &[&str], small: bool, basis: &str| Guess {
        slug: slug.clone(),
        label: label.clone(),
        kg,
        hands: "1".into(),
        usual: "hand_r".into(),
        allowed: vec!["hand_l".into(), "hand_r".into()],
        tags: tags.iter().map(|t| t.to_string()).collect(),
        small,
        basis: basis.to_string(),
    };
    if has(WEAPONISH) {
        let mut g = hand(1.2, &["weapon"], false, "it sounds like a weapon or a shield, so it is not added without a look: one hand, 1.2 kg");
        g.usual = "waist".into();
        g.allowed = vec!["waist".into(), "back".into(), "hand_l".into(), "hand_r".into()];
        return g;
    }
    if has(WORN) {
        let mut g = hand(0.5, &["clothing"], false, "it is worn, so it is not added without a look: it can be held or worn anywhere until you say where it goes");
        g.usual = "chest".into();
        g.allowed = vec!["chest".into(), "head".into(), "back".into(), "waist".into(), "hand_l".into(), "hand_r".into()];
        return g;
    }
    if has(VESSELS) {
        return hand(0.3, &["held", "container"], true, "a vessel or tableware: small, one hand, light");
    }
    if has(PAPER) {
        return hand(0.2, &["held", "paper"], true, "paper or a book: small, one hand, light");
    }
    if has(TRINKETS) {
        return hand(0.1, &["held", "small"], true, "a small thing: one hand, nearly weightless");
    }
    hand(0.5, &["held"], false, "no word in the name says what it is, so: one hand, 0.5 kg; check it before adding")
}

/// A waiting claim that wanted an item, as the chip and the Bodies tab show it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HeldClaim {
    pub n: i64,
    pub who: String,
    pub claim: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pending {
    pub slug: String,
    pub label: String,
    pub guess: Guess,
    /// The claims held for it, oldest first: one entry per item however often it is named.
    pub claims: Vec<HeldClaim>,
}

/// The pending items now: every waiting `new-item` refusal, grouped by item.
pub fn pending(s: &State) -> Vec<Pending> {
    let mut out: Vec<Pending> = Vec::new();
    for w in s.waiting.iter().filter(|w| w.reason == REASON) {
        let Some(name) = claims::parse_line(&w.claim).and_then(|c| introduced(&c)) else { continue };
        let g = guess(&name);
        let held = HeldClaim { n: w.n, who: s.name(&w.actor), claim: w.claim.clone() };
        match out.iter_mut().find(|p| p.slug == g.slug) {
            Some(p) => p.claims.push(held),
            None => out.push(Pending { slug: g.slug.clone(), label: name, guess: g, claims: vec![held] }),
        }
    }
    out
}

/// The item as a body-pack entry (`Item` in `pack.rs`), for the "My items" pack.
pub fn as_entry(g: &Guess) -> serde_json::Value {
    let mut v = serde_json::json!({ "slug": g.slug, "label": g.label, "usual": g.usual, "allowed": g.allowed, "tags": g.tags, "kg": g.kg, "hands": g.hands });
    if g.tags.iter().any(|t| t == "weapon") {
        v["strikes"] = "blunt".into();
        v["reach"] = "adjacent".into();
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(s: &str) -> Claim {
        claims::parse_line(s).expect("a claim")
    }

    #[test]
    fn only_verbs_that_bring_an_item_in_name_one() {
        assert_eq!(introduced(&claim("Mara: pick_up(glass of lemonade)")).as_deref(), Some("glass of lemonade"));
        assert_eq!(introduced(&claim("Mara: wear(cloak@back)")).as_deref(), Some("cloak"));
        assert_eq!(introduced(&claim("Mara: put_on(ring -> Bram.hand_l)")).as_deref(), Some("ring"));
        assert_eq!(introduced(&claim("Mara: hold(cup)")).as_deref(), Some("cup"));
        assert_eq!(introduced(&claim("Mara: give(cup -> Bram)")), None, "giving needs it held already");
        assert_eq!(introduced(&claim("Mara: drop(cup)")), None);
        assert_eq!(introduced(&claim("Mara: step(toward=Bram)")), None);
    }

    #[test]
    fn a_default_guess_comes_from_the_words_in_the_name() {
        let g = guess("glass of lemonade");
        assert_eq!((g.slug.as_str(), g.hands.as_str(), g.small), ("glass_of_lemonade", "1", true));
        assert!(g.kg < 0.5 && g.basis.contains("vessel"));
        assert!(guess("sealed letter").small && guess("brass key").small);
        assert!(!guess("bell-hammer").small, "a weapon is looked at first");
        assert!(guess("bell-hammer").tags.contains(&"weapon".to_string()));
        assert!(!guess("velvet cloak").small, "clothing is looked at first");
        assert!(!guess("thingamajig").small, "an unknown word is looked at first");
    }
}
