//! Body state and its events. State is folded from `body_event` rows the
//! gate wrote, so it is always the fold of an append-only log (v0.2 §2.2).

use serde::{Deserialize, Serialize};

use super::pack::{self, Pack};

/// How far apart two bodies are (v0.2's proximity ladder).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Range {
    Contact,
    Adjacent,
    Near,
    Far,
}

impl Range {
    pub fn parse(s: &str) -> Option<Range> {
        match s.trim().to_lowercase().as_str() {
            "contact" | "touching" => Some(Range::Contact),
            "adjacent" | "close" | "arm's reach" | "arms_reach" | "melee" => Some(Range::Adjacent),
            "near" | "nearby" => Some(Range::Near),
            "far" | "across" | "away" | "distant" => Some(Range::Far),
            _ => None,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Range::Contact => "in contact",
            Range::Adjacent => "within arm's reach",
            Range::Near => "near",
            Range::Far => "far apart",
        }
    }
    pub fn closer(self) -> Range {
        match self {
            Range::Far => Range::Near,
            Range::Near | Range::Adjacent => Range::Adjacent,
            // Already touching: a step in keeps the contact.
            Range::Contact => Range::Contact,
        }
    }
    pub fn farther(self) -> Range {
        match self {
            Range::Contact => Range::Adjacent,
            Range::Adjacent => Range::Near,
            Range::Near | Range::Far => Range::Far,
        }
    }
}

/// The contact kinds (v0.2 §1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Holds,
    HandOn,
    FootOn,
    RestsOn,
    /// One part in another (contact mode `insert`, ruling 7): a part or a held
    /// thing that `gives` it into a part that `accepts` it.
    Inside,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Holds => "holds",
            Kind::HandOn => "touches",
            Kind::FootOn => "has a foot on",
            Kind::RestsOn => "rests against",
            Kind::Inside => "is in",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worn {
    pub item: String,
    pub label: String,
    pub region: String,
    /// Not where it usually goes: allowed, and flagged (earrings on toes).
    #[serde(default)]
    pub weird: bool,
    /// Every region it covers (both feet for boots); empty means just `region`.
    #[serde(default)]
    pub covers: Vec<String>,
    /// Clothes and armour layer (pack `layer`): higher sits over lower.
    #[serde(default)]
    pub layer: Option<u8>,
    /// Pulled down (or aside): still worn, but it covers nothing until pulled back up.
    #[serde(default, skip_serializing_if = "is_false")]
    pub down: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Worn {
    pub fn covering(&self) -> Vec<&str> {
        if self.down {
            return Vec::new();
        }
        if self.covers.is_empty() { vec![self.region.as_str()] } else { self.covers.iter().map(|s| s.as_str()).collect() }
    }
    pub fn overlaps(&self, other: &Worn) -> bool {
        let mine = self.covering();
        other.covering().iter().any(|r| mine.contains(r))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub item: String,
    pub label: String,
    /// `hand_l`, `hand_r`, or both.
    pub hands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contact {
    /// Whose limb.
    pub from: String,
    pub limb: String,
    pub kind: Kind,
    /// A body id, or `anchor:<name>`.
    pub to: String,
    /// The target body's region, if a body.
    #[serde(default)]
    pub region: Option<String>,
    /// This contact pins the target down.
    #[serde(default)]
    pub pin: bool,
    /// The held thing that makes the contact, if not the part itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// The gated family this contact is in (a part or thing in it is); it
    /// exists only while that family is in play for both bodies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gated: Option<String>,
    /// The finer place on `region` that was named: a spot's id (`collarbone_l`)
    /// or, when the word fell back to the nearest parent, the phrase kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<String>,
}

impl Contact {
    pub fn anchor(&self) -> Option<&str> {
        self.to.strip_prefix("anchor:")
    }
}

/// One end of a tie: a thing in the room, or a body's part or worn/held item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct End {
    /// A body id, or `anchor:<name>`; empty for a loose object (a rope's free end).
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
}

impl End {
    pub fn anchor(&self) -> Option<&str> {
        self.to.strip_prefix("anchor:")
    }
    pub fn body(&self) -> Option<&str> {
        (!self.to.is_empty() && self.anchor().is_none()).then_some(self.to.as_str())
    }
}

/// Something fastened to something (the attach primitive, the anchor tier):
/// a part or an item tied to a thing in the room, another item, or a part.
/// It persists until untied, and what is tied can't be moved away from it.
/// Anchors are furniture, never actors: nothing here moves a body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// What is tied: at least a part or an item.
    pub what: End,
    pub to: End,
    /// The rope, lead or chain doing it, if there is one (an item slug).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// The farthest the two ends' bodies can be apart (none: anchors, or the same body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Range>,
    /// Who tied it.
    pub by: String,
}

impl Attachment {
    /// Does this tie hold this body's part (directly, or by an item worn there).
    pub fn holds(&self, b: &Body, region: &str) -> bool {
        [&self.what, &self.to].iter().any(|e| {
            e.to == b.id
                && (e.part.as_deref() == Some(region) || e.item.as_ref().is_some_and(|i| b.worn.iter().any(|w| &w.item == i && w.region == region)))
        })
    }
    pub fn touches(&self, id: &str) -> bool {
        self.what.to == id || self.to.to == id
    }
}

/// A thing in the room by one spelling: "the Low_Wall" and "low wall" are one wall.
pub fn anchor_name(s: &str) -> String {
    let t = s.trim().to_lowercase().replace('_', " ");
    t.trim_start_matches("the ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One of a body's own parts beyond the base rig (the lab note's ruling 2):
/// the registry is per body, and each part carries its definition with it, so
/// a body stays readable if a pack changes. Extras past the standard pair are
/// `_l2` / `_r2`; an unpaired extra is `_2`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// The instance: `part_a_l`, `shoulder_l2`, `tail`.
    pub id: String,
    /// The definition it is an instance of (`part_a`, or a rig region for extra limbs).
    pub def: String,
    pub label: String,
    /// The family it came from (`rig` for an extra limb).
    pub family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gives: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepts: Vec<String>,
    /// Optional attributes (ruling 4); a missing key is untracked.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    /// The card's own words for it, verbatim (ruling 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// It moves the body (a rig's limb, a module's treads): M4 rigs.
    #[serde(default, skip_serializing_if = "is_false")]
    pub moves: bool,
}

/// What a scene has in play (ruling 1): enabled means trackable, declared
/// means in the scene. Families with no tier are always in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Gated families declared in.
    #[serde(default)]
    pub families: Vec<String>,
    /// Bodies kept out of the gated families this scene (their limits, or the table's call).
    #[serde(default)]
    pub out: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub id: String,
    pub name: String,
    /// The rig it is built on (`rig::get`); empty: the humanoid.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rig: String,
    /// A posture slug from the pack.
    pub posture: String,
    /// Support regions lifted off the posture's support set (`all_fours − hand_r`).
    #[serde(default)]
    pub lifted: Vec<String>,
    /// A free-text posture where no named one fits (shown `[freeform]`).
    #[serde(default)]
    pub custom: Option<String>,
    /// Who or what this body faces.
    #[serde(default)]
    pub face: Option<String>,
    /// Who or what is behind this body.
    #[serde(default)]
    pub back_to: Option<String>,
    #[serde(default)]
    pub worn: Vec<Worn>,
    #[serde(default)]
    pub held: Vec<Held>,
    /// What they can carry before they are overloaded.
    #[serde(default = "default_capacity")]
    pub capacity_kg: f32,
    /// Its own parts past the base rig.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// A stated age of 18 or over (D-188). Not stated is not adult: nothing in
    /// a gated tier touches this body.
    #[serde(default)]
    pub adult: bool,
    /// The youngest age this body's species counts as an adult (D-297): it can
    /// raise 18, never lower it. 0: no species asks for more.
    #[serde(default)]
    pub adult_from: u32,
    /// The stated age: from the card, or stated at the table.
    #[serde(default)]
    pub age: Option<u32>,
    /// Where the age was stated: `card`, or `story` (told in play, D-272).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_by: Option<String>,
    /// The card's gated details that name no part (D-189), shown in the
    /// block only where their family is in play.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<crate::engine::fields::Detail>,
    /// The card's parts were ported once this session.
    #[serde(default)]
    pub ported: bool,
    /// Whether they would resist being moved: `asleep`, `yielding`, or
    /// (none) awake and able to. Read by the contest (Lab follow-up item 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub will: Option<String>,
    /// The act classes this character's card denies (T7, Erah ruling
    /// 2026-11-29): consent is per-character and author-anchored, so the card
    /// is authoritative for the limits exactly as it is for the body. Empty is
    /// no-limits authoring: the engine says nothing. The engine never lifts
    /// one — the card is the sole change path — and no profile opens the age
    /// gate. `rules::consent_check` reads these at the tier_check sites.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denies: Vec<String>,
    /// Hurt in a fight (D-291): one row per limb or region, summed over blows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wounds: Vec<Wound>,
    /// Healed wounds that left a mark; the engine holds where, so a story can't move them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scars: Vec<Scar>,
}

/// What blows have done to one limb or region of a body (`wounds.rs` grades it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wound {
    /// `arm_l`, `leg_r`, `head`, `torso`.
    pub zone: String,
    /// Where the last blow landed, in words ("left forearm").
    pub label: String,
    /// HP of damage this limb has taken, over the wearer's max HP.
    pub taken: i32,
    pub max: i32,
    /// A cut or a thrust that is still open: it costs HP each round until tended (`Mend`).
    #[serde(default)]
    pub bleeds: bool,
}

/// What a healed wound leaves (D-291): where, and in whose words it came.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scar {
    pub zone: String,
    pub label: String,
}

/// A rig posture's base or height word, as the static word the rules key on.
fn base_word(w: &str) -> &'static str {
    ["standing", "sitting", "kneeling", "crouching", "prone", "supine", "all_fours", "pinned", "held", "high", "mid", "low"].into_iter().find(|x| *x == w).unwrap_or("standing")
}

pub fn default_capacity() -> f32 {
    30.0
}

impl Body {
    pub fn new(id: &str, name: &str) -> Body {
        Body {
            id: id.into(),
            name: name.into(),
            rig: String::new(),
            posture: "standing".into(),
            lifted: Vec::new(),
            custom: None,
            face: None,
            back_to: None,
            worn: Vec::new(),
            held: Vec::new(),
            capacity_kg: default_capacity(),
            will: None,
            parts: Vec::new(),
            adult: false,
            adult_from: 0,
            age: None,
            age_by: None,
            details: Vec::new(),
            ported: false,
            denies: Vec::new(),
            wounds: Vec::new(),
            scars: Vec::new(),
        }
    }
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|x| x.id == id)
    }
    /// Does this character's card deny this act class (T7). The engine only
    /// ever reads these; nothing lifts one but the card.
    pub fn denies(&self, class: &str) -> bool {
        self.denies.iter().any(|d| d == class)
    }
    /// Is this a region of this body: on the rig, or one of its own parts.
    pub fn has(&self, p: &Pack, id: &str) -> bool {
        match super::rig::of(self) {
            Some(r) => r.has_region(id) || self.part(id).is_some(),
            None => p.has_region(id) || self.part(id).is_some() || super::pack::default_part(id).is_some(),
        }
    }
    pub fn base<'a>(&'a self, p: &'a Pack) -> &'a str {
        if super::rig::of(self).is_some() {
            return super::rig::posture_def(self, &self.posture).map(|x| base_word(&x.base)).unwrap_or("standing");
        }
        p.posture(&self.posture).map(|x| x.base.as_str()).unwrap_or("standing")
    }
    pub fn height<'a>(&'a self, p: &'a Pack) -> &'a str {
        if super::rig::of(self).is_some() {
            return super::rig::posture_def(self, &self.posture).map(|x| base_word(&x.height)).unwrap_or("high");
        }
        p.posture(&self.posture).map(|x| x.height.as_str()).unwrap_or("high")
    }
    /// Regions bearing weight: the posture's support set minus what's lifted.
    pub fn support(&self, p: &Pack) -> Vec<String> {
        if let Some(r) = super::rig::of(self) {
            return super::rig::support(r, self).unwrap_or_default().into_iter().filter(|r| !self.lifted.contains(r)).collect();
        }
        p.posture(&self.posture)
            .map(|x| x.support.iter().filter(|r| !self.lifted.contains(r)).cloned().collect())
            .unwrap_or_default()
    }
    pub fn holding(&self, hand: &str) -> Option<&Held> {
        self.held.iter().find(|h| h.hands.iter().any(|x| x == hand))
    }
    pub fn load_kg(&self, p: &Pack) -> f32 {
        let kg = |slug: &str| p.item(slug).map(|i| i.kg).unwrap_or(0.0);
        self.worn.iter().map(|w| kg(&w.item)).sum::<f32>() + self.held.iter().map(|h| kg(&h.item)).sum::<f32>()
    }
    /// What is outermost on each region a garment covers. Regions not in the map are bare.
    pub fn outermost(&self) -> std::collections::BTreeMap<String, &Worn> {
        let mut m: std::collections::BTreeMap<String, &Worn> = std::collections::BTreeMap::new();
        for w in &self.worn {
            for r in w.covering() {
                let over = m.get(r).is_none_or(|o| w.layer.unwrap_or(0) >= o.layer.unwrap_or(0));
                if over {
                    m.insert(r.to_string(), w);
                }
            }
        }
        m
    }
    /// The worn piece over this one, if any (the mail over the gambeson).
    pub fn worn_over(&self, w: &Worn) -> Option<&Worn> {
        let l = w.layer?;
        self.worn.iter().filter(|o| o.item != w.item && o.layer.is_some_and(|x| x > l) && o.overlaps(w)).min_by_key(|o| o.layer)
    }
    /// light (up to half), burdened (up to capacity), overloaded.
    pub fn load_tier(&self, p: &Pack) -> &'static str {
        let l = self.load_kg(p);
        if l > self.capacity_kg {
            "overloaded"
        } else if l > self.capacity_kg / 2.0 {
            "burdened"
        } else {
            "light"
        }
    }

    /// What this part's family declares for a number attribute, in its own
    /// units, if the pack declares the attribute at all and this part states
    /// it. An attribute no loaded pack declares is not a limit and not a
    /// counter either (the declaration rule): nothing is measured.
    pub fn declared_cm(&self, p: &Pack, part: &str, key: &str) -> Option<f32> {
        let x = self.part(part)?;
        let f = p.family(&x.family)?;
        if !f.attrs.iter().any(|a| a.id == key && a.kind == "number") {
            return None;
        }
        x.attrs.get(key)?.trim().parse::<f32>().ok().filter(|v| *v > 0.0)
    }

    /// The capacity factor this part's elasticity rung gives (T5): the pack
    /// declares the rungs and their factors, the engine multiplies by the one
    /// this part stands at. A part with no elasticity rung gives 1.0.
    fn elasticity_factor(&self, p: &Pack, part: &str) -> f32 {
        let Some(x) = self.part(part) else { return 1.0 };
        let Some(w) = self.part_word(p, part, ELASTICITY) else { return 1.0 };
        match p.family(&x.family).and_then(|f| f.attrs.iter().find(|a| a.id == ELASTICITY)) {
            Some(a) => a.factor(w),
            None => 1.0,
        }
    }

    /// The word this part stands at on one of its family's word attributes.
    fn part_word<'a>(&'a self, p: &'a Pack, part: &str, key: &str) -> Option<&'a str> {
        let x = self.part(part)?;
        let w = x.attrs.get(key)?;
        let f = p.family(&x.family)?;
        f.attrs.iter().any(|a| a.id == key && a.words().iter().any(|v| v == w)).then(|| w.as_str())
    }

    /// The rung a claimed measure reaches against what this part declares it
    /// can take, scaled by its elasticity (`load_tier`'s twin, T5): snug,
    /// full, maxed, or over-edge. None: this part declares no such measure,
    /// so nothing is measured and nothing is refused. Only these words ever
    /// print — the centimetres stay inside (numbers doctrine, Erah 10-22).
    ///
    /// The rung boundaries (0.5 / 0.75 / 1.0 of capacity) are engine
    /// constants, not pack-declared: a pack declares the capacity numbers and
    /// the elasticity rung factors, and the engine reads the rung they make.
    /// A pack cannot retune where snug/full/maxed/over-edge fall, only how
    /// much capacity a rung opens. That is deliberate for wave1 (the spec's
    /// "pack declares elasticity rungs and their capacity factors" is
    /// satisfied); if a pack ever needs its own boundaries, the rung ladder
    /// gains per-rung thresholds the same way `factors` does.
    fn capacity_tier(&self, p: &Pack, part: &str, key: &str, claimed_cm: f32) -> Option<&'static str> {
        let d = self.declared_cm(p, part, key)?;
        let cap = d * self.elasticity_factor(p, part);
        if claimed_cm <= 0.0 {
            return None;
        }
        let x = claimed_cm / cap;
        Some(if x > 1.0 {
            "over-edge"
        } else if x > 0.75 {
            "maxed"
        } else if x > 0.5 {
            "full"
        } else {
            "snug"
        })
    }

    /// The rung a claimed depth reaches against what this part declares it
    /// takes, times its elasticity rung (T5, Erah 2026-11-29). `over-edge` is
    /// a physics refusal: HARD, and no one's force lever waves it through
    /// (`rules::is_physics`).
    pub fn depth_tier(&self, p: &Pack, part: &str, claimed_cm: f32) -> Option<&'static str> {
        self.capacity_tier(p, part, DEPTH, claimed_cm)
    }

    /// The same twin for width against an opening (Erah extension
    /// 2026-11-29): the opening declares its usable width, a penetrating
    /// part's girth is measured against it, elasticity scales it.
    pub fn width_tier(&self, p: &Pack, part: &str, girth_cm: f32) -> Option<&'static str> {
        self.capacity_tier(p, part, WIDTH, girth_cm)
    }
}

/// The capacity attributes a pack may declare (T5): the numbers stay in the
/// pack and in the fold, the engine reads the rung they make.
pub const DEPTH: &str = "depth";
pub const WIDTH: &str = "width";
pub const LENGTH: &str = "length";
pub const GIRTH: &str = "girth";
/// The capacity ladder: its rungs and their factors are the pack's, and it is
/// read as a multiplier, never printed.
pub const ELASTICITY: &str = "elasticity";

/// What one part feels on one ladder (the stim loop): an internal counter,
/// never printed; the block says the ladder's word for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sense {
    pub id: String,
    pub part: String,
    pub key: String,
    /// The counter as the last stim left it.
    pub step: i32,
    /// The beat of that stim.
    pub at: i64,
    /// Where it stood just before (what a change is told against).
    pub was: i32,
}

impl Sense {
    /// The counter now: it falls a step every few beats nothing raises it.
    pub fn now(&self, beat: i64) -> i32 {
        (self.step - ((beat - self.at).max(0) / super::sense::FADE) as i32).max(0)
    }
}

impl State {
    /// A sense's counter now: held where a contact that raises it stays on
    /// the part, falling back otherwise.
    pub fn level(&self, x: &Sense) -> i32 {
        if super::sense::held(self, &x.id, &x.part, &x.key) {
            x.step
        } else {
            x.now(self.beat)
        }
    }
}

/// An attribute set by hand on a part of the rig (no own part to hold it):
/// a ladder's word the GM set, which wins over the engine's own until cleared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Override {
    pub id: String,
    pub part: String,
    pub key: String,
    pub value: String,
}

/// What became of an item that was pending (slice 2b).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemNote {
    pub slug: String,
    pub label: String,
    /// `added` or `declined`.
    pub state: String,
    pub n: i64,
}

/// A claim the gate refused that waits on the player or GM (allow or let it go).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    /// The event row that holds the refusal.
    pub n: i64,
    pub actor: String,
    pub claim: String,
    pub reason: String,
    pub say: String,
    pub source: String,
}

/// Everything that changes body state. Each is a settled fact once written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    /// Body tracking on or off for this session.
    Track { on: bool },
    Enter {
        id: String,
        name: String,
        /// The rig it is built on (M4); none: the humanoid. A rig with limbs
        /// gives the body its usual count of them, which a `Parts` may change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rig: Option<String>,
    },
    Leave { id: String },
    Anchor { name: String },
    Posture {
        id: String,
        slug: String,
        #[serde(default)]
        lifted: Vec<String>,
        #[serde(default)]
        custom: Option<String>,
    },
    Face {
        id: String,
        #[serde(default)]
        toward: Option<String>,
        #[serde(default)]
        away: Option<String>,
    },
    Range { a: String, b: String, range: Range },
    Touch { contact: Contact },
    Release {
        id: String,
        /// One limb, or every contact this body makes.
        #[serde(default)]
        limb: Option<String>,
        /// Only contacts onto this body or anchor.
        #[serde(default)]
        to: Option<String>,
    },
    Wear { id: String, worn: Worn },
    Hold { id: String, held: Held },
    /// Take an item off or out of the hands.
    Unhold { id: String, item: String },
    TakeOff { id: String, item: String },
    /// Something tied to something.
    Attach { tie: Attachment },
    /// A tie undone: every tie whose tied end is this one.
    Detach { what: End },
    /// A worn piece pulled down (or aside), or back up: it stays worn.
    Shift { id: String, item: String, down: bool },
    Capacity { id: String, kg: f32 },
    /// Something done that changes no state but is on the record (a strike, a look).
    /// A touch of one's own body carries the touch, which the stim loop reads.
    /// A blow landed on a limb or region: `hp` of damage (D-291).
    Wound {
        id: String,
        zone: String,
        label: String,
        hp: i32,
        max: i32,
        #[serde(default)]
        bleeds: bool,
    },
    /// Rest or magic mends every wound on the body.
    /// Tended: bleeding stops. `full`: rested, so the wounds heal, the bad ones into scars.
    Mend {
        id: String,
        #[serde(default)]
        full: bool,
    },
    Did {
        id: String,
        what: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        touch: Option<Contact>,
    },
    /// Asleep, yielding, or (none) awake and able to resist.
    Will {
        id: String,
        #[serde(default)]
        will: Option<String>,
    },
    /// The body's own parts, all at once (the card's port, or the table's
    /// edit). A later one mid-session is where a morph would go (ruling 8,
    /// not built): contacts on parts the body no longer has fall away.
    Parts {
        id: String,
        parts: Vec<Part>,
        /// From the card's port (marks the body ported).
        #[serde(default)]
        port: bool,
    },
    /// A touch raised (or eased) what a part feels on one ladder. Written by
    /// the engine beside the touch, with its source; never claimed.
    Stim { id: String, part: String, key: String, sign: i32 },
    /// What a body (or one part) feels goes back to rest: the GM's reset.
    Ease {
        id: String,
        #[serde(default)]
        part: Option<String>,
    },
    /// Set or clear one attribute on a part.
    Attr { id: String, part: String, key: String, value: Option<String> },
    /// The body's stated age (none: not stated). Adult is 18 or over.
    /// `by`: where it was stated, `card` or `story` (told in play); none for the table's own.
    Age {
        id: String,
        age: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
    },
    /// The age this body's species asks for before it counts as an adult
    /// (never below 18, D-188; D-297).
    AdultFrom { id: String, from: u32 },
    /// The card's gated details that name no part (from the port).
    Details { id: String, details: Vec<crate::engine::fields::Detail> },
    /// The act classes this character's card denies (T7), written by the
    /// engine at the port. The model can never claim one, and nothing lifts
    /// one but the card: there is no verb and no force for it.
    Deny { id: String, denies: Vec<String> },
    /// What this scene has in play.
    Scene { scene: Scene },
    /// The gate said no; `waiting` holds it for the player or GM.
    Refused {
        id: String,
        claim: String,
        reason: String,
        say: String,
        #[serde(default)]
        waiting: bool,
    },
    /// A waiting refusal closed: allowed (its effect follows as events) or let go.
    Settle { n: i64, allowed: bool },
    /// A pending item was accepted into the person's own pack (slice 2b).
    ItemAdded { slug: String, label: String },
    /// A pending item was declined: the story keeps it as narration only.
    ItemDeclined { slug: String, label: String },
}

/// One stored row: the event and where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Logged {
    pub n: i64,
    /// `gm`, `pc`, `npc` (a character's reply), or `engine`.
    pub source: String,
    pub message_id: Option<String>,
    pub claim: String,
    pub created_at: String,
    pub event: Event,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub on: bool,
    pub bodies: Vec<Body>,
    pub anchors: Vec<String>,
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub ties: Vec<Attachment>,
    /// Pairs set apart from the default (near), keyed low id first.
    pub ranges: Vec<(String, String, Range)>,
    pub waiting: Vec<Waiting>,
    /// What became of each item that was pending (slice 2b): the chip's later states.
    #[serde(default)]
    pub item_notes: Vec<ItemNote>,
    #[serde(default)]
    pub scene: Scene,
    /// Kyma's settings allow gated tiers (read by `body::state_of`, not folded:
    /// it is the install's opt-in, not the story's).
    #[serde(default)]
    pub adult_ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub senses: Vec<Sense>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<Override>,
    /// The story's clock for fading: one beat per line of the log (the rows a
    /// line made are one beat; a row on no line is its own).
    #[serde(skip)]
    pub beat: i64,
    /// The line the last row was on (what a new beat is counted against).
    #[serde(skip)]
    pub line: Option<Option<String>>,
}

fn pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

impl State {
    pub fn body(&self, id: &str) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }
    /// Adult is a stated age of 18 or over, or the species' higher age (D-188,
    /// D-297). Not adult: no gated part stays on the body and every gated contact on or by it ends.
    fn settle_adult(&mut self, id: &str) {
        let adult = self.bodies.iter().find(|b| b.id == id).is_some_and(|b| b.age.is_some_and(|y| y >= super::port::ADULT_AGE.max(b.adult_from)));
        if let Some(b) = self.body_mut(id) {
            b.adult = adult;
            if !adult {
                b.parts.retain(|x| x.tier.is_none());
                b.details.clear();
            }
        }
        if !adult {
            self.contacts.retain(|c| c.gated.is_none() || (c.from != *id && c.to != *id));
        }
    }
    fn body_mut(&mut self, id: &str) -> Option<&mut Body> {
        self.bodies.iter_mut().find(|b| b.id == id)
    }
    pub fn name(&self, id: &str) -> String {
        if let Some(a) = id.strip_prefix("anchor:") {
            return format!("the {a}");
        }
        self.body(id).map(|b| b.name.clone()).unwrap_or_else(|| id.to_string())
    }
    pub fn range(&self, a: &str, b: &str) -> Range {
        if self.touching(a, b) {
            return Range::Contact;
        }
        let k = pair(a, b);
        self.ranges.iter().find(|(x, y, _)| *x == k.0 && *y == k.1).map(|(_, _, r)| *r).unwrap_or(Range::Near)
    }
    fn set_range(&mut self, a: &str, b: &str, r: Range) {
        let k = pair(a, b);
        self.ranges.retain(|(x, y, _)| !(*x == k.0 && *y == k.1));
        if r != Range::Near {
            self.ranges.push((k.0, k.1, r));
        }
    }
    pub fn touching(&self, a: &str, b: &str) -> bool {
        self.contacts.iter().any(|c| (c.from == a && c.to == b) || (c.from == b && c.to == a))
    }
    /// Contacts other bodies make onto `id`.
    pub fn onto<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Contact> + 'a {
        self.contacts.iter().filter(move |c| c.to == id)
    }
    /// Contacts `id` makes.
    pub fn from<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Contact> + 'a {
        self.contacts.iter().filter(move |c| c.from == id)
    }
    /// Ties on this body (as the tied thing or the other end).
    pub fn ties_on<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Attachment> + 'a {
        self.ties.iter().filter(move |t| t.touches(id))
    }
    /// The tie that keeps this body where it is, if any: one to a thing in the room.
    pub fn tied_down(&self, id: &str) -> Option<&Attachment> {
        self.ties.iter().find(|t| (t.what.to == id && t.to.anchor().is_some()) || (t.to.to == id && t.what.anchor().is_some()))
    }
    /// How far apart the ties let two bodies be (none: nothing ties them).
    pub fn tether(&self, a: &str, b: &str) -> Option<Range> {
        self.ties
            .iter()
            .filter(|t| (t.what.to == a && t.to.to == b) || (t.what.to == b && t.to.to == a))
            .map(|t| t.reach.unwrap_or(Range::Contact))
            .min()
    }
    pub fn pinned_by(&self, id: &str) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.to == id && c.pin)
    }
    /// What faces where, in v0.2's four words: facing, behind, side.
    pub fn relative(&self, from: &str, to: &str) -> &'static str {
        match self.body(from) {
            Some(b) if b.back_to.as_deref() == Some(to) => "behind",
            Some(b) if b.face.as_deref() == Some(to) => "facing",
            _ => "side",
        }
    }

    /// A lead this body held in hand, let go of: its tie ends.
    fn drop_lead(&mut self, id: &str, item: &str) {
        if self.body(id).is_some_and(|b| b.held.iter().any(|h| h.item == item)) {
            self.ties.retain(|t| !(t.with.as_deref() == Some(item) && t.to.to == id));
        }
    }

    /// Contacts by or onto parts this body doesn't have (any more) fall away.
    fn prune(&mut self, id: &str) {
        let p = pack::base();
        let Some(b) = self.body(id).cloned() else { return };
        self.contacts.retain(|c| !(c.from == id && !b.has(p, &c.limb)) && !(c.to == id && c.region.as_ref().is_some_and(|r| !b.has(p, r))));
        self.ties.retain(|t| ![&t.what, &t.to].iter().any(|e| e.to == id && e.part.as_ref().is_some_and(|r| !b.has(p, r))));
    }

    pub fn apply(&mut self, e: &Event, n: i64, source: &str, claim: &str) {
        match e {
            Event::Track { on } => self.on = *on,
            Event::Enter { id, name, rig } => {
                if self.body(id).is_none() {
                    let mut b = Body::new(id, name);
                    if let Some(r) = rig.as_deref().and_then(super::rig::get) {
                        b.rig = r.id.clone();
                        if let Some(rest) = &r.rest {
                            b.posture = rest.clone();
                        }
                        b.parts = super::rig::usual(r);
                    }
                    self.bodies.push(b);
                } else if let Some(b) = self.body_mut(id) {
                    b.name = name.clone();
                }
            }
            Event::Leave { id } => {
                self.bodies.retain(|b| b.id != *id);
                self.contacts.retain(|c| c.from != *id && c.to != *id);
                self.ties.retain(|t| !t.touches(id));
                self.ranges.retain(|(a, b, _)| a != id && b != id);
                self.senses.retain(|x| x.id != *id);
                self.overrides.retain(|o| o.id != *id);
            }
            Event::Anchor { name } => {
                let name = &anchor_name(name);
                if !self.anchors.iter().any(|a| a == name) {
                    self.anchors.push(name.clone());
                }
            }
            Event::Posture { id, slug, lifted, custom } => {
                let freed = pack::base().posture(slug).is_some_and(|p| p.base != "pinned");
                if let Some(b) = self.body_mut(id) {
                    b.posture = slug.clone();
                    b.lifted = lifted.clone();
                    b.custom = custom.clone();
                }
                // Off the seat: standing, kneeling or lying, nobody still sits on the wall.
                if pack::base().posture(slug).is_some_and(|p| p.base != "sitting") && custom.is_none() {
                    self.contacts.retain(|c| !(c.from == *id && c.limb == "waist" && matches!(c.kind, Kind::RestsOn)));
                }
                // Up and out of a pin: whatever pinned them no longer does.
                if freed {
                    for c in self.contacts.iter_mut().filter(|c| c.to == *id) {
                        c.pin = false;
                    }
                }
            }
            Event::Face { id, toward, away } => {
                if let Some(b) = self.body_mut(id) {
                    if toward.is_some() {
                        b.face = toward.clone();
                        if b.back_to == *toward {
                            b.back_to = None;
                        }
                    }
                    if away.is_some() {
                        b.back_to = away.clone();
                        if b.face == *away {
                            b.face = None;
                        }
                    }
                }
            }
            Event::Range { a, b, range } => {
                if *range != Range::Contact {
                    let (x, y) = (a.clone(), b.clone());
                    self.contacts.retain(|c| !((c.from == x && c.to == y) || (c.from == y && c.to == x)));
                }
                self.set_range(a, b, *range);
            }
            Event::Touch { contact } => {
                self.contacts.retain(|c| !(c.from == contact.from && c.limb == contact.limb));
                if let Some(a) = contact.anchor() {
                    if !self.anchors.iter().any(|x| x == a) {
                        self.anchors.push(a.to_string());
                    }
                } else {
                    let (a, b) = (contact.from.clone(), contact.to.clone());
                    self.set_range(&a, &b, Range::Adjacent);
                }
                self.contacts.push(contact.clone());
                if contact.pin {
                    let to = contact.to.clone();
                    if let Some(b) = self.body_mut(&to) {
                        b.posture = "pinned".into();
                        b.lifted.clear();
                        b.custom = None;
                    }
                }
            }
            Event::Release { id, limb, to } => {
                let gone: Vec<Contact> = self
                    .contacts
                    .iter()
                    .filter(|c| c.from == *id && limb.as_ref().is_none_or(|l| c.limb == *l) && to.as_ref().is_none_or(|t| c.to == *t))
                    .cloned()
                    .collect();
                self.contacts.retain(|c| !gone.contains(c));
                // A limb that let go goes back to bearing weight if it did.
                if let Some(b) = self.body_mut(id) {
                    b.lifted.retain(|l| !gone.iter().any(|g| g.limb == *l));
                }
                // A pin let go: the pinned body is on its back, free to rise.
                for g in gone.iter().filter(|g| g.pin) {
                    if self.pinned_by(&g.to).is_none() {
                        if let Some(b) = self.body_mut(&g.to) {
                            if b.posture == "pinned" {
                                b.posture = "supine".into();
                            }
                        }
                    }
                }
            }
            Event::Wear { id, worn } => {
                if let Some(b) = self.body_mut(id) {
                    b.held.retain(|h| h.item != worn.item);
                    b.worn.retain(|w| !(w.item == worn.item && w.region == worn.region));
                    b.worn.push(worn.clone());
                }
            }
            Event::Hold { id, held } => {
                if let Some(b) = self.body_mut(id) {
                    if let Some(i) = b.worn.iter().position(|w| w.item == held.item) {
                        b.worn.remove(i);
                    }
                    b.held.retain(|h| h.item != held.item && !h.hands.iter().any(|x| held.hands.contains(x)));
                    b.held.push(held.clone());
                }
            }
            Event::Unhold { id, item } => {
                self.drop_lead(id, item);
                if let Some(b) = self.body_mut(id) {
                    b.held.retain(|h| h.item != *item);
                }
            }
            Event::TakeOff { id, item } => {
                self.drop_lead(id, item);
                // A tied piece taken off (a collar unbuckled) takes its tie with it.
                self.ties.retain(|t| ![&t.what, &t.to].iter().any(|e| e.to == *id && e.item.as_deref() == Some(item.as_str())));
                if let Some(b) = self.body_mut(id) {
                    if let Some(i) = b.worn.iter().position(|w| w.item == *item) {
                        b.worn.remove(i);
                    } else {
                        b.held.retain(|h| h.item != *item);
                    }
                }
            }
            Event::Attach { tie } => {
                if let Some(a) = tie.to.anchor() {
                    let a = anchor_name(a);
                    if !self.anchors.contains(&a) {
                        self.anchors.push(a);
                    }
                }
                self.ties.retain(|t| !(t.what == tie.what && t.to == tie.to));
                self.ties.push(tie.clone());
            }
            Event::Detach { what } => {
                // The tied end named, or (a whole body named) every tie on it.
                let all = what.part.is_none() && what.item.is_none();
                self.ties.retain(|t| if all { !t.touches(&what.to) } else { t.what != *what && t.to != *what });
            }
            Event::Shift { id, item, down } => {
                if let Some(w) = self.body_mut(id).and_then(|b| b.worn.iter_mut().find(|w| w.item == *item)) {
                    w.down = *down;
                }
            }
            Event::Capacity { id, kg } => {
                if let Some(b) = self.body_mut(id) {
                    b.capacity_kg = kg.clamp(1.0, 500.0);
                }
            }
            Event::Wound { id, zone, label, hp, max, bleeds } => {
                if let Some(b) = self.body_mut(id) {
                    match b.wounds.iter_mut().find(|w| w.zone == *zone) {
                        Some(w) => {
                            w.taken += hp;
                            w.max = *max;
                            w.label = label.clone();
                            w.bleeds |= *bleeds;
                        }
                        None => b.wounds.push(Wound { zone: zone.clone(), label: label.clone(), taken: *hp, max: *max, bleeds: *bleeds }),
                    }
                }
            }
            Event::Mend { id, full } => {
                if let Some(b) = self.body_mut(id) {
                    if *full {
                        for w in std::mem::take(&mut b.wounds) {
                            if super::wounds::level(&w) >= 2 {
                                b.scars.retain(|s| s.zone != w.zone);
                                b.scars.push(Scar { zone: w.zone, label: w.label });
                            }
                        }
                    } else {
                        b.wounds.iter_mut().for_each(|w| w.bleeds = false);
                    }
                }
            }
            Event::Did { .. } => {}
            Event::Parts { id, parts, port } => {
                if let Some(b) = self.body_mut(id) {
                    b.parts = parts.clone();
                    b.ported |= *port;
                }
                self.prune(id);
            }
            Event::Attr { id, part, key, value } => {
                if let Some(x) = self.body_mut(id).and_then(|b| b.parts.iter_mut().find(|x| x.id == *part)) {
                    match value {
                        Some(v) => {
                            x.attrs.insert(key.clone(), v.clone());
                        }
                        None => {
                            x.attrs.remove(key);
                        }
                    }
                } else if self.body(id).is_some() {
                    // A part of the rig: kept beside the bodies, where the block finds it.
                    self.overrides.retain(|o| !(o.id == *id && o.part == *part && o.key == *key));
                    if let Some(v) = value {
                        self.overrides.push(Override { id: id.clone(), part: part.clone(), key: key.clone(), value: v.clone() });
                    }
                }
            }
            Event::Stim { id, part, key, sign } => {
                let (beat, top) = (self.beat, super::sense::top(key));
                let level = self.senses.iter().find(|x| x.id == *id && x.part == *part && x.key == *key).map(|x| self.level(x));
                match self.senses.iter_mut().find(|x| x.id == *id && x.part == *part && x.key == *key) {
                    Some(x) => {
                        let now = level.unwrap_or(0);
                        x.was = now;
                        x.step = (now + sign).clamp(0, top);
                        x.at = beat;
                    }
                    None => self.senses.push(Sense { id: id.clone(), part: part.clone(), key: key.clone(), step: (*sign).clamp(0, top), at: beat, was: 0 }),
                }
            }
            Event::Will { id, will } => {
                if let Some(b) = self.body_mut(id) {
                    b.will = will.clone();
                }
            }
            Event::Ease { id, part } => self.senses.retain(|x| !(x.id == *id && part.as_ref().is_none_or(|p| *p == x.part))),
            Event::Age { id, age, by } => {
                if let Some(b) = self.body_mut(id) {
                    b.age = *age;
                    b.age_by = by.clone();
                }
                self.settle_adult(id);
            }
            Event::AdultFrom { id, from } => {
                if let Some(b) = self.body_mut(id) {
                    b.adult_from = *from;
                }
                self.settle_adult(id);
            }
            Event::Details { id, details } => {
                if let Some(b) = self.body_mut(id) {
                    b.details = if b.adult { details.clone() } else { Vec::new() };
                }
            }
            // The card's limits land on the body at the port (T7). Nothing
            // else writes one: `judge` never makes this event, so no claim and
            // no force can set or lift a deny — the card is the change path.
            Event::Deny { id, denies } => {
                if let Some(b) = self.body_mut(id) {
                    b.denies = denies.clone();
                }
            }
            Event::Scene { scene } => {
                self.scene = scene.clone();
                // A family declared out of the scene, or a body kept out, takes its contacts with it.
                self.contacts.retain(|c| match &c.gated {
                    None => true,
                    Some(f) => scene.families.contains(f) && !scene.out.contains(&c.from) && !scene.out.contains(&c.to),
                });
            }
            Event::Refused { id, claim: c, reason, say, waiting } => {
                if *waiting {
                    self.waiting.push(Waiting { n, actor: id.clone(), claim: c.clone(), reason: reason.clone(), say: say.clone(), source: source.to_string() });
                }
                let _ = claim;
            }
            Event::Settle { n: k, .. } => self.waiting.retain(|w| w.n != *k),
            Event::ItemAdded { slug, label } => self.item_notes.push(ItemNote { slug: slug.clone(), label: label.clone(), state: "added".into(), n }),
            Event::ItemDeclined { slug, label } => self.item_notes.push(ItemNote { slug: slug.clone(), label: label.clone(), state: "declined".into(), n }),
        }
    }
}

pub fn fold(rows: &[Logged]) -> State {
    let mut s = State::default();
    for r in rows {
        s.feed(r);
    }
    s
}

impl State {
    /// One stored row into the state, on the story's clock.
    pub fn feed(&mut self, r: &Logged) {
        let line = Some(r.message_id.clone());
        // A stim rides on its touch's beat; it never moves the clock itself.
        if !matches!(r.event, Event::Stim { .. }) && (r.message_id.is_none() || self.line != line) {
            self.beat += 1;
            self.line = line;
            // A contact that stays keeps what it raised where it is: the fall starts when it ends.
            let held: Vec<bool> = self.senses.iter().map(|x| super::sense::held(self, &x.id, &x.part, &x.key)).collect();
            for (x, h) in self.senses.iter_mut().zip(held) {
                if h {
                    x.at = self.beat;
                }
            }
        }
        self.apply(&r.event, r.n, &r.source, &r.claim);
    }
}
