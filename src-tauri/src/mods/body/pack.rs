//! The body pack: rig regions, postures, items and reach rows, as data
//! (D-171: poses, gear and reach rows are packs that name the body mod).
//! The base pack is compiled in; its numbers are tunable without code.

use serde::Deserialize;
use std::sync::{OnceLock, RwLock};

const BASE_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/base.json"));

#[derive(Debug, Clone, Deserialize)]
pub struct Pack {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub provenance: String,
    /// The rig, the postures and the reach rows come from the base pack only:
    /// an overlay's are not read (`ignored` says so when a pack has them).
    #[serde(default)]
    pub regions: Vec<RegionDef>,
    #[serde(default)]
    pub postures: Vec<Posture>,
    pub items: Vec<Item>,
    #[serde(default)]
    pub reach: Vec<ReachRow>,
    /// The pack this one adds to (an overlay names `body-base`).
    #[serde(default)]
    pub extends: Option<String>,
    /// Part families: catalogs a body draws its own parts from (the lab note's
    /// ruling 2). The base rig above is the standard body; families add to it.
    #[serde(default)]
    pub families: Vec<Family>,
    /// Card fields this pack's mechanics read (D-189): Create shows them while
    /// the pack is loaded. A field in a gated family, or any field of a gated
    /// pack that names no family, is gated.
    #[serde(default)]
    pub fields: Vec<crate::engine::fields::FieldDef>,
    /// Furniture: named places in a scene, never parts of a body (Erah 10-23:
    /// the nightstand). An item may name one among the places it goes.
    #[serde(default)]
    pub furniture: Vec<Furniture>,
    /// Words that mean one of the body mod's verbs (`"grab": ["grapple", …]`):
    /// what local models reach for, read as the verb they mean (split S5).
    #[serde(default)]
    pub verb_words: std::collections::BTreeMap<String, Vec<String>>,
    /// Words that mean taking a posture (`"sitting": ["sit", "sit_down"]`).
    #[serde(default)]
    pub posture_words: std::collections::BTreeMap<String, Vec<String>>,
    /// Spots (D-299): finer places on a limb or region that every humanoid
    /// body has. They are targets only; the limb they sit in does the acting.
    /// Read from the base pack alone.
    #[serde(default)]
    pub spots: Vec<SpotDef>,
    /// Where a blow lands when nobody aimed it (D-291): regions of a humanoid
    /// body and how likely each is. A first cut, tuned in play (D-293). Read
    /// from the base pack alone.
    #[serde(default)]
    pub hit_table: Vec<HitRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HitRow {
    pub region: String,
    pub weight: u32,
}

/// A spot on a body: the collarbone, the palm, the throat. Never gated here
/// (everyone's body is whole in the record); the gated family is the overlay's.
#[derive(Debug, Clone, Deserialize)]
pub struct SpotDef {
    pub id: String,
    pub label: String,
    /// The rig region it sits in. A paired region gives the spot its side.
    pub within: String,
    /// Left and right of it (`collarbone_l`). A spot within a paired region is paired.
    #[serde(default)]
    pub paired: bool,
    /// The words models and cards use for it.
    #[serde(default)]
    pub aka: Vec<String>,
    /// How small a target it is when aimed at: `part` or `small` (a region is the `area`).
    /// Read by the fight packs for called shots (P4).
    #[allow(dead_code)]
    pub size: String,
    /// The neighbours a miss spills onto: spot or region ids, on the same side (P4).
    #[serde(default)]
    #[allow(dead_code)]
    pub near: Vec<String>,
}

/// The word's meaning in a word table of any loaded pack, the base first.
fn word_in(w: &str, table: impl Fn(&'static Pack) -> &'static std::collections::BTreeMap<String, Vec<String>>) -> Option<&'static str> {
    std::iter::once(base()).chain(overlays()).find_map(|p| table(p).iter().find(|(_, ws)| ws.iter().any(|x| x == w)).map(|(k, _)| k.as_str()))
}

/// The verb a word means (`grapple` is `grab`), if a loaded pack says.
pub fn verb_word(w: &str) -> Option<&'static str> {
    word_in(w, |p| &p.verb_words).or_else(|| super::rig::rigs().verb_words.iter().find(|(_, ws)| ws.iter().any(|x| x == w)).map(|(k, _)| k.as_str()))
}

/// The posture a word means (`kneel` is `kneeling`), if a loaded pack says.
pub fn posture_word(w: &str) -> Option<&'static str> {
    word_in(w, |p| &p.posture_words)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Furniture {
    pub slug: String,
    pub label: String,
    #[serde(default)]
    pub aka: Vec<String>,
}

/// Furniture any loaded pack declares, by slug, label or one of its words.
pub fn furniture_named(name: &str) -> Option<&'static Furniture> {
    let key = slugify(name);
    std::iter::once(base()).chain(overlays()).flat_map(|p| p.furniture.iter()).find(|f| f.slug == key || slugify(&f.label) == key || f.aka.iter().any(|w| slugify(w) == key))
}

/// A part family: a catalog of parts and the optional attributes they take.
/// A family with a `tier` is gated: it is in play only when Kyma's settings
/// allow that tier, the scene declares the family, and every body it touches
/// is marked adult (`rules::tier_check`). Undeclared is never permission.
#[derive(Debug, Clone, Deserialize)]
pub struct Family {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub tier: Option<String>,
    /// Every body has these parts, like the rig's regions (Erah 10-23:
    /// lower_back, nape). Never gated, never listed on a body; they can be
    /// named, touched and worn on all the same.
    #[serde(default)]
    pub default: bool,
    pub parts: Vec<PartDef>,
    #[serde(default)]
    pub attrs: Vec<AttrDef>,
}

/// One part a body can have. Paired parts come as `_l` / `_r`; anything past
/// the standard pair is an extra, `_l2` / `_r2` (or `_2` unpaired).
#[derive(Debug, Clone, Deserialize)]
pub struct PartDef {
    pub id: String,
    pub label: String,
    /// The rig region it sits on (for a later geometry phase, and covering).
    #[serde(default)]
    pub on: String,
    #[serde(default)]
    pub paired: bool,
    /// Other words a card may use for it (the port matches these).
    #[serde(default)]
    pub aka: Vec<String>,
    /// The limb class it acts as in reach rows and verbs (hand, foot, head...); none: other.
    #[serde(default)]
    pub class: Option<String>,
    /// Contact modes it can make (`insert`), beyond touch and grip which any part can.
    #[serde(default)]
    pub gives: Vec<String>,
    /// Contact modes it can receive (`insert`).
    #[serde(default)]
    pub accepts: Vec<String>,
    /// The family attributes that apply to it; empty: all of them.
    #[serde(default)]
    pub attrs: Vec<String>,
    /// Declared but hidden (Erah 10-23): the engine carries it, a body's
    /// "Also has" doesn't list it.
    #[serde(default)]
    pub hidden: bool,
    /// Present on a body exactly when one of these parts is: a part that
    /// comes with an anatomy (and only with it), added when the card is read.
    #[serde(default)]
    pub with: Vec<String>,
}

/// An optional attribute (ruling 4): blank means untracked.
#[derive(Debug, Clone, Deserialize)]
pub struct AttrDef {
    pub id: String,
    pub label: String,
    /// number, word or flag.
    pub kind: String,
    #[serde(default)]
    pub unit: Option<String>,
    /// For a word attribute: the words it takes.
    #[serde(default)]
    pub values: Vec<String>,
    /// A sensing ladder (the stim loop, Option B): touch walks it up, time
    /// walks it down. `true` walks `values`; a list is its own words, lowest first.
    #[serde(default)]
    pub ladder: Option<Ladder>,
    /// A ladder every part of every body feels (the universal layer), not
    /// only this family's parts. Gated with its family all the same.
    #[serde(default)]
    pub universal: bool,
    /// The contacts that raise it (holds, touches, foot, rests, inside); empty: any.
    #[serde(default)]
    pub raised_by: Vec<String>,
    /// A capacity ladder's factor per rung (`elasticity`, T5): what a declared
    /// depth or width is multiplied by at that rung. One factor per word,
    /// lowest first; a rung with no factor listed gives 1.0. Read as a
    /// multiplier only — these numbers never print.
    #[serde(default)]
    pub factors: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Ladder {
    On(bool),
    Words(Vec<String>),
}

impl AttrDef {
    /// Its ladder's words, lowest first, if it is a ladder.
    pub fn ladder(&self) -> Option<&[String]> {
        let w: &[String] = match self.ladder.as_ref()? {
            Ladder::On(true) => &self.values,
            Ladder::On(false) => return None,
            Ladder::Words(w) => w,
        };
        (w.len() >= 2).then_some(w)
    }

    /// The words this attribute takes, lowest first: its ladder's where it has
    /// one, the plain word list otherwise. Empty for a number or a flag.
    pub fn words(&self) -> &[String] {
        self.ladder().unwrap_or(&self.values)
    }

    /// The capacity factor of one rung (T5): what a declared depth or width is
    /// multiplied by while the part stands at this word. A rung with no factor
    /// declared gives 1.0.
    pub fn factor(&self, word: &str) -> f32 {
        match self.words().iter().position(|w| w == word) {
            Some(i) => self.factors.get(i).copied().unwrap_or(1.0),
            None => 1.0,
        }
    }
}

/// What a worn item does (ruling 6): grants named effects and refuses verbs on
/// parts while it is on, the way a pin refuses getting up.
#[derive(Debug, Clone, Deserialize)]
pub struct Effect {
    #[allow(dead_code)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Named effects it grants, on the record for packs' own rules (a meter, a stat); the gate reads only `blocks`.
    #[serde(default)]
    #[allow(dead_code)]
    pub grants: Vec<String>,
    #[serde(default)]
    pub blocks: Vec<Block>,
    /// The actions that end it (taking the item off always does).
    #[serde(default)]
    #[allow(dead_code)]
    pub removed_by: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Block {
    /// Verbs, or classes: `contact` (touch, grab, insert), `insert`, `strike`, `move`, `*`.
    pub verbs: Vec<String>,
    /// Part stems it blocks; empty: the regions the item covers.
    #[serde(default)]
    pub parts: Vec<String>,
    /// `act` (the wearer using the part), `receive` (someone using it), or `both`.
    #[serde(default = "both")]
    pub side: String,
    pub reason: String,
    pub say: String,
}

fn both() -> String {
    "both".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct RegionDef {
    pub id: String,
    /// The region it hangs from (the rig tree, for a later geometry phase).
    #[serde(default)]
    #[allow(dead_code)]
    pub parent: String,
    #[serde(default)]
    pub paired: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Posture {
    pub slug: String,
    /// One of the nine base poses (Q4): what the rules key on.
    pub base: String,
    pub label: String,
    /// Regions that bear weight in this posture.
    pub support: Vec<String>,
    /// How high the body stands: high, mid, low. Reach rows key on it.
    pub height: String,
    #[serde(default)]
    pub method: String,
    /// A fighting guard (fencing, medieval, Japanese stances).
    #[serde(default)]
    pub guard: bool,
    /// Other names the same posture goes by (a school's word for a guard:
    /// "ochs", "chudan"). Claims may use them; the player sees `label`.
    #[serde(default)]
    pub aka: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    pub slug: String,
    pub label: String,
    /// Where it reasonably goes first.
    pub usual: String,
    /// Everywhere it reasonably goes. Anywhere else is allowed, flagged weird.
    pub allowed: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kg: f32,
    /// Length, for weapons and tools held in the hand.
    #[serde(default)]
    pub cm: Option<u32>,
    /// "1", "1.5" (hand-and-a-half) or "2".
    #[serde(default)]
    pub hands: Option<String>,
    /// Where the weight sits: hilt (quick), even, blade (heavy at the tip, slower).
    #[serde(default)]
    pub balance: Option<String>,
    /// The farthest range it strikes at: contact, adjacent, near, far.
    #[serde(default)]
    pub reach: Option<String>,
    /// Restraints: a limb wearing it can't strike or grab freely.
    #[serde(default)]
    pub binds: bool,
    /// A rope, lead or chain: it ties things (`tie`, `leash`), and `cm` is
    /// how long it is, so how far apart it lets the tied ends be.
    #[serde(default)]
    pub tether: bool,
    /// How a weapon hurts: `cut`, `pierce` or `blunt` (fists and anything
    /// unnamed are blunt). Armour's `stops` is read against it.
    #[serde(default)]
    pub strikes: Option<String>,
    /// Armour: the percent of a blow of each kind it turns aside where it covers.
    #[serde(default)]
    pub stops: std::collections::BTreeMap<String, u32>,
    /// Clothes and armour: how far out it sits, 1 (socks, stockings) to 6
    /// (a cloak). Higher goes on over lower, and comes off first.
    #[serde(default)]
    pub layer: Option<u8>,
    /// Every region it covers when worn where it usually goes (both feet for boots).
    #[serde(default)]
    pub covers: Vec<String>,
    /// The family it belongs to; a gated family's items are gated with it.
    #[serde(default)]
    pub family: Option<String>,
    /// Contact modes it can make when held (`insert`).
    #[serde(default)]
    pub gives: Vec<String>,
    #[serde(default)]
    pub effects: Vec<Effect>,
}

impl Item {
    pub fn is_weapon(&self) -> bool {
        self.tags.iter().any(|t| t == "weapon" || t == "shield")
    }
    pub fn hands_needed(&self) -> &str {
        self.hands.as_deref().unwrap_or("1")
    }
    /// Plain words for the block: "longsword (1.4 kg, 115 cm, hand-and-a-half, quick in the hand)".
    pub fn profile(&self) -> String {
        let mut bits = vec![format!("{} kg", trim_kg(self.kg))];
        if let Some(cm) = self.cm {
            bits.push(format!("{cm} cm"));
        }
        match self.hands_needed() {
            "2" => bits.push("two-handed".into()),
            "1.5" => bits.push("hand-and-a-half".into()),
            _ => {}
        }
        match self.balance.as_deref() {
            Some("hilt") => bits.push("quick in the hand".into()),
            Some("blade") => bits.push("heavy at the head, slow to recover".into()),
            _ => {}
        }
        if let Some(r) = &self.reach {
            if self.is_weapon() {
                bits.push(match r.as_str() {
                    "contact" => "only at grappling range".to_string(),
                    "adjacent" => "reaches within arm's reach".to_string(),
                    "near" => "reaches a step beyond arm's reach".to_string(),
                    "far" => "reaches across the room".to_string(),
                    x => format!("reaches {x}"),
                });
            }
        }
        format!("{} ({})", self.label, bits.join(", "))
    }
}

pub fn trim_kg(kg: f32) -> String {
    let s = format!("{kg:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReachRow {
    /// Base poses of the actor this row applies to.
    pub actor: Vec<String>,
    /// Limb class: hand, foot, knee, elbow, head, weapon.
    pub limb: String,
    /// The target's posture height, when the row cares.
    #[serde(default)]
    pub target_height: Option<String>,
    /// Target regions, when the row cares.
    #[serde(default)]
    pub regions: Vec<String>,
    pub verdict: String,
    pub reason: String,
    #[serde(default)]
    pub say: String,
}

/// The base pack as the loader lists it (D-178): the body mod's own default,
/// which it can't run without.
pub fn builtin() -> crate::packs::Found {
    let b = base();
    let m = crate::packs::Manifest { name: b.name.clone(), version: b.version.clone(), for_mod: Some("body".into()), provenance: b.provenance.clone(), ..Default::default() };
    crate::packs::Found::builtin(m, true, &[("data/body/base.json", BASE_JSON)])
}

/// The body mod reads the packs the loader hands it: every overlay file is
/// checked (`parse_overlay`) and put in play, a gated one only with gated
/// content on. Built-in packs are the base, already in. Overlays from before
/// are taken out first, so this is also a reload.
pub fn take(packs: &[&crate::packs::Found], gated_on: bool) -> crate::packs::Taken {
    clear_overlays();
    let mut out = crate::packs::Taken::default();
    out.loaded.extend(packs.iter().filter(|f| f.origin == crate::packs::Origin::Builtin).map(|f| f.name().to_string()));
    for f in packs.iter().filter(|f| f.origin != crate::packs::Origin::Builtin) {
        for (file, text) in &f.texts {
            match parse_overlay(text) {
                Err(e) => out.errors.push(format!("{file}: {e}")),
                Ok(p) => {
                    if p.gated() && !gated_on {
                        out.held_back.push(p.name.clone());
                    } else {
                        out.loaded.push(p.name.clone());
                        load_overlay(p);
                    }
                }
            }
        }
    }
    // With everything in, what each pack leans on another for.
    out.warnings = overlays().into_iter().flat_map(|p| ignored(p).into_iter().chain(cross_refs(p))).collect();
    out
}

pub fn base() -> &'static Pack {
    static P: OnceLock<Pack> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(BASE_JSON).expect("data/body/base.json is valid"))
}

/// Packs loaded on top of the base (an adult overlay, a monster pack), as data
/// from the app's packs folder. They are looked up after the base and never
/// change it. Loading is the host's call; a gated family only loads when the
/// settings allow its tier (`commands::body::load_packs`).
fn overlay_list() -> &'static RwLock<Vec<&'static Pack>> {
    static O: OnceLock<RwLock<Vec<&'static Pack>>> = OnceLock::new();
    O.get_or_init(|| RwLock::new(Vec::new()))
}

pub fn overlays() -> Vec<&'static Pack> {
    overlay_list().read().map(|o| o.clone()).unwrap_or_default()
}

/// Read an overlay pack. It must extend the base and keep to its rules: part
/// ids that don't clash with the rig, attributes the family declares.
pub fn parse_overlay(json: &str) -> Result<Pack, String> {
    let p: Pack = serde_json::from_str(json).map_err(|e| format!("not a body pack: {e}"))?;
    if p.extends.as_deref() != Some(base().name.as_str()) {
        return Err(format!("{} must extend {}", p.name, base().name));
    }
    let rig = base().region_ids();
    for f in &p.families {
        if f.default && f.tier.is_some() {
            return Err(format!("{}: a family every body has can't be gated", f.id));
        }
        for a in &f.attrs {
            // A capacity ladder's factors are per rung (T5): a pack that
            // declares the wrong number of them is a loader reject, not a
            // silent 1.0 for the rungs past the end.
            if !a.factors.is_empty() && a.factors.len() != a.words().len() {
                return Err(format!("{}: attribute {} declares {} factors for {} words", f.id, a.id, a.factors.len(), a.words().len()));
            }
            if !a.factors.is_empty() && a.factors.iter().any(|x| !x.is_finite() || *x <= 0.0) {
                return Err(format!("{}: attribute {} declares a capacity factor that is not a positive number", f.id, a.id));
            }
        }
        for d in &f.parts {
            if f.default && !d.with.is_empty() {
                return Err(format!("{}: part {} is on every body, so it can't come with another part", f.id, d.id));
            }
            if rig.iter().any(|r| stem_of(r) == d.id) || base().regions.iter().any(|r| r.id == d.id) {
                return Err(format!("{}: part {} is already on the rig", f.id, d.id));
            }
            if base().spots.iter().any(|x| x.id == d.id) {
                return Err(format!("{}: part {} is already a spot every body has", f.id, d.id));
            }
            if !d.on.is_empty() && !base().has_region(&d.on) && !base().regions.iter().any(|r| r.id == d.on) {
                return Err(format!("{}: part {} sits on {}, which isn't on the rig", f.id, d.id, d.on));
            }
            for a in &d.attrs {
                if !f.attrs.iter().any(|x| &x.id == a) {
                    return Err(format!("{}: part {} names attribute {a}, which the family doesn't declare", f.id, d.id));
                }
            }
        }
    }
    for f in &p.furniture {
        if f.slug.trim().is_empty() || rig.iter().any(|r| stem_of(r) == f.slug) || p.families.iter().any(|x| x.parts.iter().any(|d| d.id == f.slug)) {
            return Err(format!("furniture \"{}\" needs a slug that is no part of a body", f.slug));
        }
    }
    for i in &p.items {
        if let Some(f) = &i.family {
            if !p.families.iter().any(|x| &x.id == f) && base().family(f).is_none() {
                return Err(format!("item {} is in family {f}, which no pack declares", i.slug));
            }
        }
    }
    let canonical = crate::engine::fields::canonical();
    for x in &p.fields {
        if x.id.trim().is_empty() || x.label.trim().is_empty() {
            return Err("a field needs an id and a label".into());
        }
        if canonical.iter().any(|c| c.id == x.id) || x.id.starts_with("own.") {
            return Err(format!("field {} is one of Kyma's own; a pack can't declare it", x.id));
        }
        let fam = match &x.family {
            Some(f) => Some(p.families.iter().find(|y| &y.id == f).ok_or_else(|| format!("field {}: family {f} isn't in this pack", x.id))?),
            None => None,
        };
        if let Some(part) = &x.part {
            let defs: Vec<&PartDef> = match fam {
                Some(f) => f.parts.iter().collect(),
                None => p.families.iter().flat_map(|f| f.parts.iter()).collect(),
            };
            let d = defs.into_iter().find(|d| &d.id == part).ok_or_else(|| format!("field {}: part {part} isn't in its family", x.id))?;
            if let Some(a) = &x.attr {
                if !d.attrs.contains(a) {
                    return Err(format!("field {}: part {part} takes no attribute {a}", x.id));
                }
            }
        } else if x.attr.is_some() {
            return Err(format!("field {}: an attribute needs a part", x.id));
        }
    }
    Ok(p)
}

/// Put an overlay in play (replacing one of the same name). Leaked on purpose:
/// packs load a handful of times per run, and lookups hand out `&'static`.
pub fn load_overlay(p: Pack) {
    let p: &'static Pack = Box::leak(Box::new(p));
    if let Ok(mut o) = overlay_list().write() {
        o.retain(|x| x.name != p.name);
        o.push(p);
    }
}

/// The card fields every loaded overlay declares (D-189).
pub fn overlay_fields() -> Vec<crate::engine::fields::FieldDef> {
    overlays().into_iter().flat_map(|o| o.card_fields()).collect()
}

/// Take every overlay out of play (settings turned a tier off, or a reload).
pub fn clear_overlays() {
    if let Ok(mut o) = overlay_list().write() {
        o.clear();
    }
}

/// The suite-wide lock around the overlay list (test hygiene only). Tests
/// whose words come from a loaded overlay hold it across their whole run, and
/// so does every test that can wipe or reload the list (`packs::load` through
/// `take`, and the direct `clear_overlays` in the suite). A wipe can then
/// never land mid-test, and a test-side reload never lands while a
/// pack-loading test reads the list. Poison is carried through: one failing
/// test must not cascade into every later guarded test.
#[cfg(test)]
pub fn overlay_guard() -> std::sync::MutexGuard<'static, ()> {
    static G: std::sync::Mutex<()> = std::sync::Mutex::new(());
    G.lock().unwrap_or_else(|e| e.into_inner())
}

/// Names in this overlay that only another pack gives meaning to (Lab's E):
/// an effect's parts, an item's slots, an item's family, that neither the rig
/// nor this pack declares. Never an error: the pack loads, and the warning
/// says which loaded pack it leans on, or that none does.
pub fn cross_refs(p: &Pack) -> Vec<String> {
    let rig: Vec<String> = base().region_ids().iter().map(|r| stem_of(r).to_string()).collect();
    // A part a pack declares, by its id or one of its words.
    let declares = |q: &Pack, stem: &str| q.families.iter().any(|f| f.parts.iter().any(|d| d.id == stem || d.aka.iter().any(|w| slugify(w) == stem)));
    let own = |stem: &str| declares(p, stem);
    let lent_by = |stem: &str| overlays().into_iter().filter(|o| o.name != p.name).find(|o| declares(o, stem)).map(|o| o.name.clone());
    // (lender or none, stem, the items naming it)
    let mut refs: Vec<(Option<String>, String, Vec<String>)> = Vec::new();
    let mut note = |item: &str, part: &str| {
        let part = part.rsplit('@').next().unwrap_or(part);
        let slug = slugify(part);
        let stem = stem_of(&slug);
        if rig.iter().any(|r| r == stem) || own(stem) || p.furniture.iter().any(|f| [&f.slug, &f.label].into_iter().chain(&f.aka).any(|w| slugify(w) == slugify(part))) || furniture_named(part).is_some() || default_part(&slug).is_some() {
            return;
        }
        match refs.iter_mut().find(|r| r.1 == stem) {
            Some(r) if !r.2.iter().any(|x| x == item) => r.2.push(item.to_string()),
            Some(_) => {}
            None => refs.push((lent_by(stem), stem.to_string(), vec![item.to_string()])),
        }
    };
    for i in &p.items {
        for s in std::iter::once(&i.usual).chain(&i.allowed).chain(i.effects.iter().flat_map(|e| e.blocks.iter().flat_map(|b| &b.parts))) {
            note(&i.slug, s);
        }
    }
    let mut out = Vec::new();
    let mut lenders: Vec<&String> = Vec::new();
    for l in refs.iter().filter_map(|r| r.0.as_ref()) {
        if !lenders.contains(&l) {
            lenders.push(l);
        }
    }
    for l in lenders {
        let stems: Vec<&str> = refs.iter().filter(|r| r.0.as_ref() == Some(l)).map(|r| r.1.as_str()).collect();
        out.push(format!("{} leans on {l} for {}; those do nothing while it isn't loaded", p.name, stems.join(", ")));
    }
    for (_, stem, items) in refs.iter().filter(|r| r.0.is_none()) {
        out.push(format!("{}: \"{stem}\" (named by {}) is no part any loaded pack declares", p.name, items.join(", ")));
    }
    for i in &p.items {
        if let Some(f) = i.family.as_ref().filter(|f| !p.families.iter().any(|x| x.id == **f) && !base().families.iter().any(|x| x.id == **f)) {
            match overlays().into_iter().filter(|o| o.name != p.name).find(|o| o.families.iter().any(|x| x.id == *f)) {
                Some(o) => out.push(format!("{}: {} is in family {f} from {}, and gated with it", p.name, i.slug, o.name)),
                None => out.push(format!("{}: {} is in family {f}, which no loaded pack declares (so it stays gated)", p.name, i.slug)),
            }
        }
    }
    out
}

/// What an overlay carries that Kyma doesn't read from overlays: regions,
/// postures and reach rows are the base pack's alone.
pub fn ignored(p: &Pack) -> Vec<String> {
    let mut out = Vec::new();
    for (n, what) in [(p.regions.len(), "regions"), (p.postures.len(), "postures"), (p.reach.len(), "reach rows"), (p.spots.len(), "spots")] {
        if n > 0 {
            out.push(format!("{}: its {n} {what} are not read; an overlay adds families, items and fields, and the rest comes from the base pack", p.name));
        }
    }
    out
}

/// A part every body has (a default family's, from any loaded pack), by
/// instance id: `lower_back`, `nape`, or `<def>_l` / `_r` when paired.
pub fn default_part(id: &str) -> Option<(&'static Family, &'static PartDef)> {
    base().all_families().into_iter().filter(|f| f.default).find_map(|f| {
        f.parts.iter().find(|d| if d.paired { stem_of(id) == d.id && id != d.id } else { id == d.id }).map(|d| (f, d))
    })
}

fn stem_of(r: &str) -> &str {
    let t = r.trim_end_matches(|c: char| c.is_ascii_digit());
    t.strip_suffix("_l").or_else(|| t.strip_suffix("_r")).unwrap_or(r)
}

impl Pack {
    /// Every region id on the rig, paired ones as `_l` / `_r`.
    pub fn region_ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        for r in &self.regions {
            if r.paired {
                out.push(format!("{}_l", r.id));
                out.push(format!("{}_r", r.id));
            } else {
                out.push(r.id.clone());
            }
        }
        out
    }
    pub fn has_region(&self, id: &str) -> bool {
        self.region_ids().iter().any(|r| r == id)
    }
    pub fn posture(&self, slug: &str) -> Option<&Posture> {
        self.postures.iter().find(|p| p.slug == slug).or_else(|| self.postures.iter().find(|p| p.aka.iter().any(|a| a == slug)))
    }
    /// An item by slug, here or in a loaded overlay.
    pub fn item(&self, slug: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.slug == slug).or_else(|| overlays().into_iter().find_map(|o| o.items.iter().find(|i| i.slug == slug)))
    }
    /// An item named loosely ("long sword", "Longsword") to its slug.
    pub fn item_named(&self, name: &str) -> Option<&Item> {
        let key = slugify(name).replace('_', "");
        let flat = |s: &str| slugify(s).replace('_', "");
        if let Some(i) = self.items.iter().find(|i| flat(&i.slug) == key || flat(&i.label) == key) {
            return Some(i);
        }
        overlays().into_iter().find_map(|o| o.items.iter().find(|i| flat(&i.slug) == key || flat(&i.label) == key))
    }
    /// Does it hold anything gated (a gated family, or an item in one).
    pub fn gated(&self) -> bool {
        self.families.iter().any(|x| x.tier.is_some()) || self.items.iter().any(|i| i.family.as_ref().is_some_and(|fam| self.families.iter().find(|x| &x.id == fam).is_none_or(|x| x.tier.is_some())))
    }
    /// This pack's card fields, marked with where they come from and whether
    /// they're gated.
    pub fn card_fields(&self) -> Vec<crate::engine::fields::FieldDef> {
        let gated_pack = self.gated();
        self.fields
            .iter()
            .map(|x| {
                let mut x = x.clone();
                x.gated = match &x.family {
                    Some(f) => self.families.iter().find(|y| &y.id == f).is_none_or(|y| y.tier.is_some()),
                    None => gated_pack,
                };
                x.source = self.name.clone();
                x
            })
            .collect()
    }
    /// A family by id, here or in a loaded overlay.
    pub fn family(&self, id: &str) -> Option<&Family> {
        self.families.iter().find(|f| f.id == id).or_else(|| overlays().into_iter().find_map(|o| o.families.iter().find(|f| f.id == id)))
    }
    /// Every family in play: the base's, then each overlay's.
    pub fn all_families(&self) -> Vec<&Family> {
        let mut out: Vec<&Family> = self.families.iter().collect();
        for o in overlays() {
            out.extend(o.families.iter());
        }
        out
    }
}

/// Every word a loaded overlay's gated families answer to (ids, labels and
/// `aka`), slugged. A gated word is never read as a base spot or fallen back
/// to a nearby one, whether or not its family is in play.
pub fn gated_words() -> Vec<String> {
    overlays()
        .into_iter()
        .flat_map(|o| o.families.iter())
        .filter(|f| f.tier.is_some())
        .flat_map(|f| f.parts.iter())
        .flat_map(|d| std::iter::once(d.id.clone()).chain(std::iter::once(d.label.clone())).chain(d.aka.iter().cloned()))
        .map(|w| slugify(&w))
        .filter(|w| !w.is_empty())
        .collect()
}

impl Pack {
    /// A spot by id (`collarbone`), sides off.
    pub fn spot(&self, id: &str) -> Option<&SpotDef> {
        self.spots.iter().find(|s| s.id == id)
    }
    /// A spot by any word it answers to: id, label or `aka`, slugged.
    pub fn spot_named(&self, slug: &str) -> Option<&SpotDef> {
        self.spots.iter().find(|s| s.id == slug || slugify(&s.label) == slug || s.aka.iter().any(|w| slugify(w) == slug))
    }
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_pack_loads_with_the_full_rig_and_nine_bases() {
        let p = base();
        let ids = p.region_ids();
        for r in ["head", "ear_l", "fingers_r", "knee_l", "calf_r", "shin_l", "waist", "back", "chest"] {
            assert!(ids.iter().any(|x| x == r), "{r} missing");
        }
        let bases: std::collections::BTreeSet<&str> = p.postures.iter().map(|x| x.base.as_str()).collect();
        for b in ["standing", "sitting", "kneeling", "crouching", "prone", "supine", "pinned", "held", "all_fours"] {
            assert!(bases.contains(b), "{b}");
        }
        assert!((15..=25).contains(&p.postures.iter().filter(|x| !x.guard).count()), "seed is 15 to 25 named postures (§13), guards aside");
        assert_eq!(p.postures.iter().filter(|x| x.guard).count(), 7, "seven plain-word guards");
        // Every posture's support and every item's regions are on the rig.
        for x in &p.postures {
            for s in &x.support {
                assert!(p.has_region(s), "{} supports on {s}", x.slug);
            }
        }
        for i in &p.items {
            assert!(p.has_region(&i.usual), "{} usual {}", i.slug, i.usual);
            for c in &i.covers {
                assert!(p.has_region(c), "{} covers {c}", i.slug);
            }
            assert_eq!(i.layer.is_some(), !i.covers.is_empty(), "{}: a layer covers something", i.slug);
            for a in &i.allowed {
                assert!(p.has_region(a), "{} allowed {a}", i.slug);
            }
        }
    }

    #[test]
    fn items_are_found_by_loose_names_and_say_their_weight() {
        let p = base();
        assert_eq!(p.item_named("Long Sword").map(|i| i.slug.as_str()), Some("longsword"));
        assert_eq!(p.item_named("war hammer").map(|i| i.slug.as_str()), Some("warhammer"));
        let ls = p.item("longsword").unwrap().profile();
        assert!(ls.contains("1.4 kg") && ls.contains("hand-and-a-half"), "{ls}");
    }

    #[test]
    fn verb_and_posture_words_are_pack_data() {
        assert_eq!(verb_word("grapple"), Some("grab"));
        assert_eq!(verb_word("unbuckle"), Some("take_off"));
        assert_eq!(verb_word("fasten"), Some("put_on"), "fasten with an arrow ties; that is a rule, in code");
        assert_eq!(verb_word("bind"), None, "a fencer's bind stays a parry");
        assert_eq!(posture_word("kneel"), Some("kneeling"));
        assert_eq!(posture_word("fall"), Some("prone"));
        assert_eq!(verb_word("grab"), None);
    }

    #[test]
    fn the_base_is_the_body_mods_required_pack() {
        let f = builtin();
        assert_eq!((f.name(), f.manifest.for_mod.as_deref(), f.required), ("body-base", Some("body"), true));
    }
}
