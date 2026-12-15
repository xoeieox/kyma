//! Rigs (M4, D-190): the body plan a body is built on. The humanoid rig is
//! the base pack's regions and postures, and a body names no rig for it.
//! Every other rig is data in `data/body/rigs.json`:
//!
//! - its own core regions, in place of the humanoid's;
//! - **limbs** made N at a time (Tentacled: `tentacle_1`…`tentacle_n`), each
//!   with a length and a reach, gripping as hands do and moving the body;
//! - **mount points** that take **modules** (Construct): a module goes only on
//!   a free mount of its size, the weight is checked against the chassis's
//!   carry, and a lost module takes its grip or move with it;
//! - **members** (Swarm): many small bodies that act as one, kept as a
//!   single part with a count; nothing can get hold of it (`no_hold`);
//! - the postures it can take, and what bears its weight in each.
//!
//! Limbs and modules are the body's own parts (`state::Part`), so the gate
//! checks grips, holds and ties on them exactly as on extra limbs.

use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::pack::{self, Posture};
use super::state::{Body, Part};

const RIGS_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/rigs.json"));

/// The humanoid rig's id: the base pack's own regions. A body on it names no rig.
pub const HUMANOID: &str = "humanoid";

#[derive(Debug, Clone, Deserialize)]
pub struct RigPack {
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub version: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub provenance: String,
    #[serde(default)]
    pub verb_words: BTreeMap<String, Vec<String>>,
    /// Words that mean taking one of the rigs' own postures (`fly` is `flying`).
    #[serde(default)]
    pub posture_words: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub rigs: Vec<Rig>,
    #[serde(default)]
    pub modules: Vec<Module>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rig {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub help: String,
    /// The core regions, in place of the humanoid's.
    #[serde(default)]
    pub regions: Vec<RigRegion>,
    /// What it takes hold with when it has nothing that grips (a wolf's jaws,
    /// a serpent's coils): region stems, first free first. It can latch on
    /// with them, never carry a thing in them.
    #[serde(default)]
    pub holds_with: Vec<String>,
    /// The posture it enters in (default: standing).
    #[serde(default)]
    pub rest: Option<String>,
    #[serde(default)]
    pub limbs: Option<Limbs>,
    /// Many bodies as one (Swarm): one part, `members`, with their count.
    #[serde(default)]
    pub members: Option<Members>,
    /// Nothing can get hold of it: grabs, pins and ties on it are refused.
    #[serde(default)]
    pub no_hold: bool,
    #[serde(default)]
    pub mounts: Vec<Mount>,
    /// What the modules may weigh together.
    #[serde(default)]
    pub carry_kg: Option<f32>,
    /// The postures it can take. Empty: any.
    #[serde(default)]
    pub postures: Vec<RigPosture>,
}

/// Limbs made N at a time.
#[derive(Debug, Clone, Deserialize)]
pub struct Limbs {
    pub part: String,
    pub label: String,
    pub count: u32,
    #[serde(default = "one")]
    pub min: u32,
    pub max: u32,
    /// The limb class it acts as (`hand`: it grips).
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub moves: bool,
    #[serde(default)]
    pub length_cm: Option<u32>,
    /// How far it reaches: a `state::Range` word.
    #[serde(default)]
    pub reach: Option<String>,
}

fn one() -> u32 {
    1
}

/// A swarm's members: how many, and what each one is (a rat, a wasp).
#[derive(Debug, Clone, Deserialize)]
pub struct Members {
    pub part: String,
    pub label: String,
    pub count: u32,
    #[serde(default = "one")]
    pub min: u32,
    pub max: u32,
    pub each: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Mount {
    pub id: String,
    pub label: String,
    pub size: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Module {
    pub slug: String,
    pub label: String,
    /// The mount size it goes on.
    pub fits: String,
    #[serde(default)]
    pub kg: f32,
    /// The limb class it acts as (`hand`: a claw grips).
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub moves: bool,
    /// What else it adds: `weapon`, `sense`, `power`, `flies`.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A region of a rig: like the humanoid's (`pack::RegionDef`), with the limb
/// class it acts as (a hind paw kicks like a foot).
#[derive(Debug, Clone, Deserialize)]
pub struct RigRegion {
    pub id: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    pub class: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RigPosture {
    pub slug: String,
    /// Regions or parts that bear weight; `limbs` is every part that moves the body.
    pub support: Vec<String>,
    /// A posture of the rig's own (flying, coiled), not in the base pack:
    /// the base pose the rules key on, its words and its height.
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub height: Option<String>,
    /// Regions that must be free to take it (both wings to fly).
    #[serde(default)]
    pub needs: Vec<String>,
    /// A part must add this to take it (a construct flies on rotors, a swarm of bats flies).
    #[serde(default)]
    pub needs_tag: Option<String>,
}

/// The family a module's part carries.
pub const MODULE: &str = "module";

pub fn rigs() -> &'static RigPack {
    static P: OnceLock<RigPack> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(RIGS_JSON).expect("data/body/rigs.json parses"))
}

/// A rig by id. None: the humanoid rig (or an unknown id, read as humanoid).
pub fn get(id: &str) -> Option<&'static Rig> {
    rigs().rigs.iter().find(|r| r.id == id)
}

/// The rig this body is built on, unless it's humanoid.
pub fn of(b: &Body) -> Option<&'static Rig> {
    get(&b.rig)
}

pub fn module(slug: &str) -> Option<&'static Module> {
    rigs().modules.iter().find(|m| m.slug == slug)
}

/// The rig ids a body can be built on, the humanoid first.
pub fn ids() -> Vec<String> {
    std::iter::once(HUMANOID.to_string()).chain(rigs().rigs.iter().map(|r| r.id.clone())).collect()
}

impl Rig {
    /// Its regions as a body has them: a paired one as `_l` and `_r`.
    pub fn region_ids(&self) -> Vec<String> {
        self.regions.iter().flat_map(|r| if r.paired { vec![format!("{}_l", r.id), format!("{}_r", r.id)] } else { vec![r.id.clone()] }).collect()
    }
    pub fn has_region(&self, id: &str) -> bool {
        self.region_ids().iter().any(|r| r == id)
    }
    /// The class a region of this rig acts as, if it says.
    pub fn class(&self, id: &str) -> Option<&str> {
        self.regions.iter().find(|r| r.id == id || (r.paired && (id == format!("{}_l", r.id) || id == format!("{}_r", r.id)))).and_then(|r| r.class.as_deref())
    }
    /// Stems as region ids on this rig (a paired stem gives both sides, right first).
    pub fn expand(&self, stems: &[String]) -> Vec<String> {
        stems.iter().flat_map(|s| if self.has_region(s) { vec![s.clone()] } else { [format!("{s}_r"), format!("{s}_l")].into_iter().filter(|x| self.has_region(x)).collect() }).collect()
    }
    pub fn posture(&self, slug: &str) -> Option<&RigPosture> {
        self.postures.iter().find(|x| x.slug == slug)
    }
    /// Can a body on this rig take that posture.
    pub fn takes(&self, slug: &str) -> bool {
        self.postures.is_empty() || self.posture(slug).is_some()
    }
    pub fn mount(&self, id: &str) -> Option<&Mount> {
        self.mounts.iter().find(|m| m.id == id)
    }
}

/// N limbs, numbered from 1, each with its length and reach.
pub fn limbs(l: &Limbs, count: u32, length_cm: Option<u32>, reach: Option<&str>) -> Vec<Part> {
    let mut attrs = BTreeMap::new();
    if let Some(cm) = length_cm.or(l.length_cm) {
        attrs.insert("length".to_string(), format!("{cm} cm"));
    }
    if let Some(r) = reach.or(l.reach.as_deref()) {
        attrs.insert("reach".to_string(), r.to_string());
    }
    (1..=count)
        .map(|i| Part {
            id: format!("{}_{i}", l.part),
            def: l.part.clone(),
            label: l.label.clone(),
            family: "rig".into(),
            tier: None,
            class: l.class.clone(),
            gives: Vec::new(),
            accepts: Vec::new(),
            attrs: attrs.clone(),
            card: None,
            moves: l.moves,
        })
        .collect()
}

/// A swarm's members as its one part: the count, what each is, and whether they fly.
pub fn members(m: &Members, count: u32, each: Option<&str>, flies: bool) -> Part {
    let mut attrs = BTreeMap::new();
    attrs.insert("count".to_string(), count.to_string());
    attrs.insert("each".to_string(), each.unwrap_or(&m.each).to_string());
    if flies {
        attrs.insert("adds".to_string(), "flies".to_string());
    }
    Part { id: m.part.clone(), def: m.part.clone(), label: m.label.clone(), family: "rig".into(), tier: None, class: None, gives: Vec::new(), accepts: Vec::new(), attrs, card: None, moves: true }
}

/// The parts a body on this rig enters with: its usual limbs, or its members.
pub fn usual(r: &Rig) -> Vec<Part> {
    let mut out = r.limbs.as_ref().map(|l| limbs(l, l.count, None, None)).unwrap_or_default();
    out.extend(r.members.as_ref().map(|m| members(m, m.count, None, false)));
    out
}

/// Does a part of this body add that (`flies`: rotors, a swarm of bats).
pub fn adds(b: &Body, tag: &str) -> bool {
    b.parts.iter().any(|x| x.attrs.get("adds").is_some_and(|a| a.split(',').any(|t| t.trim() == tag)))
}

/// Nothing can get hold of this body (a swarm).
pub fn no_hold(b: &Body) -> bool {
    of(b).is_some_and(|r| r.no_hold)
}

/// A swarm's words: "swarm of 30 rats".
pub fn swarm_words(b: &Body) -> Option<String> {
    let r = of(b)?;
    let m = r.members.as_ref()?;
    let x = b.part(&m.part)?;
    let n = x.attrs.get("count").cloned().unwrap_or_default();
    let each = x.attrs.get("each").cloned().unwrap_or_else(|| m.each.clone());
    let each = if n == "1" || each.ends_with('s') { each } else { format!("{each}s") };
    Some(format!("{} of {n} {each}", r.label.to_lowercase()))
}

/// Modules on mount points, as parts (one per mount, the mount's id), or why
/// the build doesn't hold together.
pub fn mounted(r: &Rig, on: &BTreeMap<String, String>) -> Result<Vec<Part>, String> {
    let mut out = Vec::new();
    let mut kg = 0.0;
    for (at, slug) in on {
        let m = r.mount(at).ok_or_else(|| format!("a {} has no mount point \"{at}\"", r.label.to_lowercase()))?;
        let x = module(slug).ok_or_else(|| format!("there's no module called \"{slug}\""))?;
        if x.fits != m.size {
            return Err(format!("the {} is {}, and the {} takes {}", x.label, x.fits, m.label, m.size));
        }
        kg += x.kg;
        let mut attrs = BTreeMap::new();
        if !x.tags.is_empty() {
            attrs.insert("adds".to_string(), x.tags.join(", "));
        }
        out.push(Part {
            id: m.id.clone(),
            def: x.slug.clone(),
            label: x.label.clone(),
            family: MODULE.into(),
            tier: None,
            class: x.class.clone(),
            gives: Vec::new(),
            accepts: Vec::new(),
            attrs,
            card: None,
            moves: x.moves,
        });
    }
    if let Some(carry) = r.carry_kg.filter(|c| kg > *c) {
        return Err(format!("the modules weigh {} kg, and the chassis carries {} kg", pack::trim_kg(kg), pack::trim_kg(carry)));
    }
    Ok(out)
}

/// One module onto a body already built: on a free mount of its size (the
/// one named, else the first free one), within the carry. The body's parts after.
pub fn fit(b: &Body, at: Option<&str>, slug: &str) -> Result<Vec<Part>, String> {
    let r = of(b).filter(|r| !r.mounts.is_empty()).ok_or_else(|| format!("{} has no mount points", b.name))?;
    let size = module(slug).map(|m| m.fits.as_str()).unwrap_or("");
    let at = match at {
        Some(a) => a,
        None => r.mounts.iter().find(|m| m.size == size && b.part(&m.id).is_none()).or_else(|| r.mounts.iter().find(|m| m.size == size)).map(|m| m.id.as_str()).unwrap_or(""),
    };
    if b.part(at).is_some() {
        return Err(format!("{}'s {} already has the {} on it", b.name, r.mount(at).map(|m| m.label.as_str()).unwrap_or(at), b.part(at).map(|x| x.label.as_str()).unwrap_or("")));
    }
    let mut on: BTreeMap<String, String> = b.parts.iter().filter(|x| x.family == MODULE).map(|x| (x.id.clone(), x.def.clone())).collect();
    on.insert(at.to_string(), slug.to_string());
    let modules = mounted(r, &on)?;
    let mut parts: Vec<Part> = b.parts.iter().filter(|x| x.family != MODULE).cloned().collect();
    parts.extend(modules);
    Ok(parts)
}

/// The parts that grip, as hands: the humanoid's two hands, or the rig's.
pub fn grips(b: &Body) -> Vec<String> {
    match of(b) {
        None => vec!["hand_r".into(), "hand_l".into()],
        Some(_) => b.parts.iter().filter(|x| x.class.as_deref() == Some("hand")).map(|x| x.id.clone()).collect(),
    }
}

/// The parts that move the body (a rig's limbs or modules; none on a humanoid, whose legs are its rig).
pub fn movers(b: &Body) -> Vec<String> {
    b.parts.iter().filter(|x| x.moves).map(|x| x.id.clone()).collect()
}

/// A posture as this body takes it: the base pack's, or its rig's own.
pub fn posture_def(b: &Body, slug: &str) -> Option<Posture> {
    let own = of(b).and_then(|r| r.posture(slug)).filter(|x| x.base.is_some());
    match own {
        Some(x) => Some(Posture {
            slug: x.slug.clone(),
            base: x.base.clone().unwrap_or_default(),
            label: x.label.clone().unwrap_or_else(|| x.slug.replace('_', " ")),
            support: x.support.clone(),
            height: x.height.clone().unwrap_or_else(|| "high".into()),
            method: String::new(),
            guard: false,
            aka: Vec::new(),
        }),
        None => pack::base().posture(slug).cloned(),
    }
}

/// The posture a word means among the rigs' own (`fly` is `flying`).
pub fn posture_word(w: &str) -> Option<&'static str> {
    rigs().posture_words.iter().find(|(_, ws)| ws.iter().any(|x| x == w)).map(|(k, _)| k.as_str())
}

/// Regions and parts of a class on this rig body (`foot`: hind paws, talons).
pub fn by_class(b: &Body, class: &str) -> Vec<String> {
    let Some(r) = of(b) else { return Vec::new() };
    let mut out: Vec<String> = r.region_ids().into_iter().filter(|x| r.class(x) == Some(class)).collect();
    out.extend(b.parts.iter().filter(|x| x.class.as_deref() == Some(class)).map(|x| x.id.clone()));
    out
}

/// What it takes hold with when nothing grips: the rig's `holds_with`, as region ids.
pub fn holds(b: &Body) -> Vec<String> {
    of(b).map(|r| r.expand(&r.holds_with)).unwrap_or_default()
}

/// Why this body can't take that rig posture for want of a part that adds
/// what it needs (no rotors to fly on), if it can't.
pub fn lacks(b: &Body, slug: &str) -> Option<String> {
    let tag = of(b)?.posture(slug)?.needs_tag.as_deref()?;
    (!adds(b, tag)).then(|| format!("nothing on {} {tag}", b.name))
}

/// What bears a rig body's weight in its posture (`limbs` is every mover).
pub fn support(r: &Rig, b: &Body) -> Option<Vec<String>> {
    let x = r.posture(&b.posture)?;
    // With nothing left to move on, it rests on its core (a construct without treads sits on its chassis).
    let limbs = || {
        let m = movers(b);
        if m.is_empty() {
            r.regions.iter().filter(|g| g.parent.is_empty() && !g.paired).map(|g| g.id.clone()).collect()
        } else {
            m
        }
    };
    Some(x.support.iter().flat_map(|s| if s == "limbs" { limbs() } else { vec![s.clone()] }).collect())
}

// ───────────────────────── the body facet ─────────────────────────

/// The body facet's `rig` section, read loosely: a bare id (`"tentacled"`) or
/// `{rig, limbs, length, reach}` with each mount point's module (`mount.arm_l`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub rig: String,
    pub limbs: Option<u32>,
    pub length_cm: Option<u32>,
    pub reach: Option<String>,
    pub mounts: BTreeMap<String, String>,
    /// A swarm's: how many members, what each is, and whether they fly.
    pub members: Option<u32>,
    pub each: Option<String>,
    pub flies: bool,
}

const MOUNT: &str = "mount.";

fn num(v: Option<&Value>) -> Option<u32> {
    match v? {
        Value::Number(n) => n.as_u64().map(|x| x as u32),
        Value::String(s) => s.trim().trim_end_matches("cm").trim().parse().ok(),
        _ => None,
    }
}

fn truth(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "true" | "yes" | "y"),
        _ => false,
    }
}

pub fn plan_of(v: &Value) -> Plan {
    match v {
        Value::String(s) => Plan { rig: s.trim().to_lowercase(), ..Default::default() },
        Value::Object(o) => Plan {
            rig: o.get("rig").and_then(Value::as_str).unwrap_or("").trim().to_lowercase(),
            limbs: num(o.get("limbs")),
            length_cm: num(o.get("length")),
            reach: o.get("reach").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()),
            members: num(o.get("members")),
            each: o.get("each").and_then(Value::as_str).map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()),
            flies: truth(o.get("flies")),
            mounts: o
                .iter()
                .filter_map(|(k, v)| Some((k.strip_prefix(MOUNT)?.to_string(), v.as_str()?.trim().to_lowercase())))
                .filter(|(_, m)| !m.is_empty() && m != "none")
                .collect(),
        },
        _ => Plan::default(),
    }
}

/// The `rig` section checked: a known rig, a limb count in its range, a reach
/// the gate reads, and modules that fit. Given back with only what it had.
pub fn check_plan(v: &Value) -> Result<Value, String> {
    let p = plan_of(v);
    if p.rig.is_empty() || p.rig == HUMANOID {
        if !p.mounts.is_empty() || p.limbs.is_some() || p.members.is_some() {
            return Err("a humanoid body has no limbs to count, members or mount points to fill".into());
        }
        return Ok(v.clone());
    }
    let r = get(&p.rig).ok_or_else(|| format!("there's no rig called \"{}\" (there are: {})", p.rig, ids().join(", ")))?;
    if let Some(n) = p.limbs {
        let l = r.limbs.as_ref().ok_or_else(|| format!("a {} body has no limbs to count", r.label.to_lowercase()))?;
        if n < l.min || n > l.max {
            return Err(format!("a {} body has {} to {} {}s", r.label.to_lowercase(), l.min, l.max, l.label));
        }
    }
    if p.members.is_some() || p.each.is_some() || p.flies {
        let m = r.members.as_ref().ok_or_else(|| format!("a {} body isn't a swarm: it has no members to count", r.label.to_lowercase()))?;
        if let Some(n) = p.members.filter(|n| *n < m.min || *n > m.max) {
            return Err(format!("a {} has {} to {} members, not {n}", r.label.to_lowercase(), m.min, m.max));
        }
    }
    if let Some(w) = &p.reach {
        if super::state::Range::parse(w).is_none() {
            return Err(format!("\"{w}\" isn't a reach (contact, adjacent, near or far)"));
        }
    }
    mounted(r, &p.mounts)?;
    let mut o = Map::new();
    o.insert("rig".into(), json!(r.id));
    if let Value::Object(given) = v {
        for k in ["limbs", "length", "members"] {
            if let Some(n) = num(given.get(k)) {
                o.insert(k.into(), json!(n));
            }
        }
        if let Some(w) = &p.reach {
            o.insert("reach".into(), json!(w));
        }
        if let Some(w) = &p.each {
            o.insert("each".into(), json!(w));
        }
        if p.flies {
            o.insert("flies".into(), json!(true));
        }
        for (at, m) in &p.mounts {
            o.insert(format!("{MOUNT}{at}"), json!(m));
        }
    }
    Ok(Value::Object(o))
}

/// The parts a plan gives a body: its limbs, then its modules.
pub fn parts_of(p: &Plan) -> Result<Vec<Part>, String> {
    let Some(r) = get(&p.rig) else { return Ok(Vec::new()) };
    let mut out = match &r.limbs {
        Some(l) => limbs(l, p.limbs.unwrap_or(l.count), p.length_cm, p.reach.as_deref()),
        None => Vec::new(),
    };
    if let Some(m) = &r.members {
        out.push(members(m, p.members.unwrap_or(m.count), p.each.as_deref(), p.flies));
    }
    out.extend(mounted(r, &p.mounts)?);
    Ok(out)
}

/// A comma list or a JSON list, as trimmed words.
pub fn list_of(v: &Value) -> Vec<String> {
    let words: Vec<String> = match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        Value::String(s) => s.split(',').map(str::to_string).collect(),
        Value::Object(o) => o.get("list").map(list_of).unwrap_or_default(),
        _ => Vec::new(),
    };
    words.into_iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect()
}

/// The first JSON object in a model's reply.
pub fn json_in(text: &str) -> Option<Value> {
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str::<Value>(text.get(a..=b)?).ok().filter(Value::is_object)
}

/// The body's slot on a monster kind: `rig` (the rig, its limbs, and a module
/// on each mount point), `parts` (its own parts past the rig, from the loaded
/// packs) and `gear` (what it holds, D-219).
pub fn facet() -> crate::kinds::Facet {
    use crate::engine::fields::FieldDef;
    use crate::kinds::{Facet, Section};
    let f = |id: &str, label: &str, kind: &str, values: Vec<String>, help: &str| FieldDef { id: id.into(), label: label.into(), kind: kind.into(), values, help: Some(help.into()), ..Default::default() };
    let mut rig_fields = vec![
        f("rig", "Rig", "word", ids(), "The body plan: humanoid, or one of the rigs"),
        f("limbs", "Limbs", "number", vec![], "How many limbs, on a rig that has them (a tentacled body's tentacles)"),
        f("length", "Limb length (cm)", "number", vec![], "How long each limb is"),
        f("reach", "Limb reach", "word", ["contact", "adjacent", "near", "far"].map(String::from).to_vec(), "How far a limb reaches to take hold"),
        f("members", "Members", "number", vec![], "How many, for a swarm"),
        f("each", "Each one is", "word", vec![], "What each member of a swarm is (rat, bat, wasp)"),
        f("flies", "Flies", "word", vec!["true".into(), "false".into()], "Whether a swarm's members fly"),
    ];
    for r in &rigs().rigs {
        for m in &r.mounts {
            let fits: Vec<String> = rigs().modules.iter().filter(|x| x.fits == m.size).map(|x| x.slug.clone()).collect();
            rig_fields.push(f(&format!("{MOUNT}{}", m.id), &format!("{}: {}", r.label, m.label), "word", fits, &format!("A {} module on the {}", m.size, m.label)));
        }
    }
    let rig_ask = format!(
        "You pick the body plan for one kind of monster from what the author says it is. The rigs are: humanoid (two arms, two legs){}. Reply with one JSON object {{\"rig\"}} and, for a rig with limbs, \"limbs\" (a count) and \"length\" (cm); for a swarm, \"members\" (a count), \"each\" (what one member is, singular) and \"flies\" (true or false); for a rig with mount points, one \"mount.<point>\" per point that has a module. Nothing else.",
        rigs().rigs.iter().map(|r| format!("; {} ({})", r.id, r.help)).collect::<String>()
    );
    let mounts: String = rigs().rigs.iter().flat_map(|r| r.mounts.iter().map(move |m| format!(" {}.{} ({}: {})", r.id, m.id, m.size, rigs().modules.iter().filter(|x| x.fits == m.size).map(|x| x.slug.as_str()).collect::<Vec<_>>().join(", ")))).collect();
    Facet {
        slot: "body",
        label: "Body",
        sections: vec![
            Section { id: "rig", label: "Rig", help: "What it's built on. A construct takes one module per mount point, within its carry.", fields: rig_fields, ask: format!("{rig_ask} Mount points and what fits them:{mounts}."), drafted: true },
            Section { id: "parts", label: "Parts", help: "Its own parts past the rig, by the loaded packs' names (tail, ...), comma separated.", fields: vec![f("list", "Parts", "text", vec![], "Comma separated")], ask: String::new(), drafted: false },
            Section { id: "gear", label: "Gear", help: "What it holds in hand (D-219): weapons and things, comma separated. Natural weapons are parts.", fields: vec![f("list", "Holds", "text", vec![], "Comma separated")], ask: String::new(), drafted: false },
        ],
    }
}

/// One section of the body slot, checked: the rig's build holds together,
/// every part is one a loaded, ungated pack declares (a monster has no Age),
/// and gear is a tidy list.
pub fn check_section(section: &str, v: &Value) -> Result<Value, String> {
    match section {
        "rig" => check_plan(v),
        "parts" => {
            let words = list_of(v);
            for w in &words {
                let row = super::port::Row { part: w.clone(), count: None, attrs: Default::default(), text: None };
                if super::port::from_rows(&[row], false, false).is_empty() {
                    return Err(format!("no loaded pack has an ungated part called \"{w}\""));
                }
            }
            Ok(json!({ "list": words.join(", ") }))
        }
        "gear" => Ok(json!({ "list": list_of(v).join(", ") })),
        _ => Ok(v.clone()),
    }
}
