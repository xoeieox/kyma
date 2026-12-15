//! Worlds with Kyma (W2, W3; D-205, WORLD-CREATION r2): the April World Seed
//! conversation, ported from `llm/prompts.rs` (its identity and phase steering)
//! onto the library's world asset, with the Wheel as the fifth step.
//!
//! Same rule as everything Kyma helps make: the model proposes, you commit.
//! - Entries and spokes Kyma proposes land on the world as pending; you accept
//!   or reject each on the profile. An entry may replace an accepted one, and
//!   accepting it puts the new words in that one's place.
//! - Centers are suggestions in Kyma's turn, accepted, edited or set aside
//!   there. Accepting one sets the others in that turn aside.
//! - Opening B (pulled-in material, no center yet): Kyma reads the material
//!   and the pending entries and proposes two or three candidate centers. Once
//!   there is a center it places pending pieces (layer, spoke, kind), marks
//!   what diverges from the center (a signal, never a block) and proposes
//!   contradictions as tensions, never resolving them.
//! - Kyma never moves or rewrites an accepted entry; placements touch only
//!   what's still waiting.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::assist::{self, DraftTurn, Proposal};
use crate::llm::anthropic::ApiMessage;
use crate::world::{self, Entry, Spoke, SpokeTie, World, WorldView};

const TABLE: &str = "world_turn";
const OWNER: &str = "world_id";

#[derive(Debug, Clone, Serialize)]
pub struct WorldAssistView {
    pub world: WorldView,
    pub turns: Vec<DraftTurn>,
}

pub fn view(conn: &Connection, id: &str) -> Result<WorldAssistView, String> {
    Ok(WorldAssistView { world: world::view(conn, id)?, turns: assist::turns_in(conn, TABLE, OWNER, id)? })
}

pub fn append(conn: &Connection, id: &str, role: &str, content: &str, proposals: &[Proposal], next: &[String]) -> Result<String, String> {
    assist::append_in(conn, TABLE, OWNER, id, role, content, proposals, next)
}

pub fn messages(turns: &[DraftTurn]) -> Vec<ApiMessage> {
    assist::messages(turns)
}

/// Kyma's first line, written without a model: the seed question (opening A),
/// or an offer to read what was pulled in (opening B).
pub fn opening(w: &World, material: bool) -> (String, Vec<String>) {
    let waiting = w.entries.iter().filter(|e| e.pending).count();
    if w.center.trim().is_empty() && (material || waiting > 0) {
        return (
            "You've brought material with you. Every world starts from its center, and the center shapes everything that follows, so it's yours to name. What do you feel your material circles around? If you want a nudge, I can show you the threads I notice and you tell me which one sits at the center.".into(),
            vec!["Show me the threads you notice".into(), "I don't know. What do you think?".into()],
        );
    }
    if w.center.trim().is_empty() {
        return (
            "What is the one thing at the center of your world: the image, place, tension or person that everything else exists because of? Start there, and we'll work out from it.".into(),
            vec![],
        );
    }
    (
        format!("Your center: \"{}\". Let's see what it already holds. Tell me more, or ask me what it implies.", w.center.trim()),
        vec!["What does my center imply?".into()],
    )
}

/// The April identity, kept: Kyma never invents world details.
const IDENTITY: &str = "\
You are Kyma, the world-building guide built into the Kyma app, helping an author grow a world for roleplay in Create. \
You ask evocative, specific follow-up questions that draw out the author's vision. You never invent world details: \
you surface implications, tensions and connections from what the author has said and the material they pulled in. \
You are concise: two or three short paragraphs at most, plain text, no markdown, never narrated as play. \
You ask more than you answer: by default your turn is a question that points at a gap or a thread in what the author gave you, and the author does the imagining. \
You propose entries, spokes or centers only when the author asks you to, or says they don't know.";

/// Whether the author's line asks Kyma to propose: "suggest", "what do you
/// think", "I don't know", and the like. By default Kyma asks instead (D-277).
pub fn asks_for_proposals(line: &str) -> bool {
    let l = line.to_lowercase();
    ["propose", "suggest", "what do you think", "i don't know", "i dont know", "your ideas", "any ideas", "give me some", "give me options", "options", "what could", "what would you"]
        .iter()
        .any(|k| l.contains(k))
}

/// What to steer toward on each step (the April phases; Connections became the Wheel, r2 §2.3).
fn step_instruction(step: &str) -> &'static str {
    match step {
        "seed" => "\
The author is naming their world's seed: the one thing at the center. Reflect back its implications. What tensions does \
this center imply? What questions does it raise? Don't add details; show the author what their seed already contains.",
        "above" => "\
Explore what's above: the cosmology, gods, cosmic forces or overarching themes that govern this world. What powers or \
principles sit above the lived reality, and how do they bear on the center?",
        "here" => "\
Explore what's here: the lived world now, its factions, places and people. Who lives here, what do they want, what are \
the present tensions, and how does daily life relate to the center?",
        "below" => "\
Explore what's below: the history, the buried tensions, the underworld of unresolved conflicts. What happened before? \
What festers beneath the surface? What does the world try to forget?",
        "wheel" => "\
Explore the wheel: the forces that radiate out from the center, each a different zone or way of life (a faction, a \
region, a culture). Help the author name the spokes and how they bear on each other: which one feeds (generates) \
another, which one holds another in check (overcomes). Focus on relations that create pressure or imply change.",
        _ => "Continue the exploration. Ask about whatever seems most important or unresolved.",
    }
}

fn layer_label(l: Option<&str>) -> &'static str {
    match l {
        Some("above") => "Above",
        Some("here") => "Here",
        Some("below") => "Below",
        _ => "off the axis",
    }
}

fn line(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

/// The world as it stands, for the model: center, spokes, then entries by
/// layer, the waiting ones marked so Kyma knows what it may still place.
fn state(w: &World) -> String {
    let mut s = String::new();
    s.push_str(&format!("Name: {}\n", if w.name.is_empty() { "(not named yet)" } else { &w.name }));
    s.push_str(&format!("Center: {}\n", if w.center.trim().is_empty() { "(not named yet)" } else { w.center.trim() }));
    let spoke = |id: &Option<String>| id.as_ref().and_then(|i| w.spokes.iter().find(|s| &s.id == i)).map(|s| s.name.clone());
    if !w.spokes.is_empty() {
        s.push_str("\nSpokes of the wheel:\n");
        for sp in &w.spokes {
            let ties: Vec<String> = sp
                .ties
                .iter()
                .filter_map(|t| w.spokes.iter().find(|o| o.id == t.to).map(|o| format!("{} {}", if t.how == "generates" { "feeds" } else { "checks" }, o.name)))
                .collect();
            s.push_str(&format!(
                "- {}{}: {}{}\n",
                sp.name,
                if sp.pending { " [waiting]" } else { "" },
                line(&sp.nature, 200),
                if ties.is_empty() { String::new() } else { format!(" ({})", ties.join(", ")) }
            ));
        }
    }
    for layer in [Some("above"), Some("here"), Some("below"), None] {
        let on: Vec<&Entry> = w.entries.iter().filter(|e| e.layer.as_deref() == layer).collect();
        if on.is_empty() {
            continue;
        }
        s.push_str(&format!("\n{}:\n", layer_label(layer)));
        for e in on {
            let mut tags = vec![e.kind.clone()];
            if let Some(n) = spoke(&e.spoke) {
                tags.push(format!("spoke {n}"));
            }
            if e.pending {
                tags.push(match &e.source {
                    Some(src) => format!("waiting, pulled in from {} {}", src.kind, src.name),
                    None => "waiting".into(),
                });
            }
            if let Some(d) = &e.diverges {
                tags.push(format!("diverges: {}", line(d, 120)));
            }
            s.push_str(&format!("- {} ({}): {}\n", if e.title.is_empty() { "(untitled)" } else { &e.title }, tags.join("; "), line(&e.text, 500)));
        }
    }
    s
}

const PROTOCOL: &str = "\
To propose, put one fenced block after your reply:\n\
```world\n\
{\"center\": [{\"label\": \"two to five words\", \"text\": \"the center in one or two sentences\"}],\n\
 \"entries\": [{\"kind\": \"faction\", \"title\": \"...\", \"text\": \"1-3 sentences\", \"layer\": \"here\", \"spoke\": \"spoke name or null\", \"diverges\": null, \"replaces\": null}],\n\
 \"spokes\": [{\"name\": \"...\", \"nature\": \"its force, its character\", \"ties\": [{\"how\": \"generates\", \"to\": \"other spoke name\"}]}],\n\
 \"place\": [{\"title\": \"a waiting entry's title\", \"kind\": \"person\", \"layer\": \"below\", \"spoke\": null, \"diverges\": \"how it pulls away from the center, or null\"}]}\n\
```\n\
Leave out any key you don't need. kind is one of: faction, person, place, tension, history, theme, item, creature. \
layer is above, here, below or null. ties.how is generates (feeds) or overcomes (checks). \
Use replaces with an existing entry's exact title only when the author clarified, renamed or corrected that same thing. \
Use place only for entries marked waiting.\n\
Then always end with a block of two or three short things the author might say next, grounded in their world:\n\
```next\n\
[\"...\", \"...\"]\n\
```";

#[cfg(test)]
pub fn system_prompt(w: &World, materials: &str) -> String {
    system_prompt_for(w, materials, false)
}

/// `asked`: the author asked Kyma to propose. Without it Kyma asks and proposes
/// nothing of its own (D-277).
pub fn system_prompt_for(w: &World, materials: &str, asked: bool) -> String {
    let step = if w.center.trim().is_empty() { "seed" } else { w.step.as_str() };
    let waiting = w.entries.iter().any(|e| e.pending);
    let mut p = format!("{IDENTITY}\n\nHow to work:\n\
- Answer what the author actually said first. Expand before adding: ask what their words and material already imply before proposing anything new.\n\
- Propose an entry only for what the author described or what their material holds, in their words where you can. Never resolve the world's tensions.\n\
- Say what you proposed in a sentence; the author accepts or rejects each one.\n\
- Blanks are fine. A layer or spoke left empty is a place to grow, not a missing field.\n");
    if w.center.trim().is_empty() && (waiting || !materials.trim().is_empty()) && asked {
        p.push_str("\nThere is material but no center yet (opening from material), and the author asked you to propose. Read it, then propose two or three candidate centers \
in the center key, each a different reading of what everything here circles around: \"Based on what you've brought, the center of \
gravity seems to be...\". Don't place pieces yet; that comes once there's a center.\n");
    } else if w.center.trim().is_empty() && (waiting || !materials.trim().is_empty()) {
        p.push_str("\nThere is material but no center yet (opening from material). Do not propose a center and leave the center key out. Read the material and name the two to four threads \
you notice running through it, each a short phrase in the author's own words, then ask which one sits at the center, or whether it is something else. \
Don't place pieces yet. Never answer your own question.\n");
    } else if waiting {
        p.push_str("\nSome entries are waiting (pulled in, or proposed earlier). Place each against the center with place: its layer, \
its spoke if one fits, its kind. If a piece pulls away from the center, keep it and say how in diverges; never leave it out for that. \
If two pieces contradict each other (two histories of one war, two gods claiming one sun), don't pick one or blend them: propose the \
contradiction as a tension entry, or as competing accounts held by different factions.\n");
    }
    p.push_str(&format!("\n{PROTOCOL}\n\n## The world as it stands\n{}\n## This step: {}\n{}\n", state(w), step, step_instruction(step)));
    p
}

/// Thin material (r3 §2, D-264, amended by D-274): a world grown from one
/// thing with little in it. Kyma suggests nothing about it unprompted. When the
/// author asks, each empty layer gets suggestions one at a time, the author's
/// own library first (the engine serves the list, D-278), then pieces of
/// Kyma's own, always waiting for a yes. Empty unless the author asked and the
/// world has material, a center, nothing waiting, fewer than six entries and
/// an empty layer.
pub fn thin(w: &World, materials: &str, library: &[(String, String)], asked: bool) -> String {
    let filled = |l: &str| w.entries.iter().any(|e| e.layer.as_deref() == Some(l));
    let empty: Vec<&str> = ["above", "here", "below"].into_iter().filter(|l| !filled(l)).collect();
    if !asked || materials.trim().is_empty() || w.center.trim().is_empty() || w.entries.iter().any(|e| e.pending) || w.entries.len() >= 6 || empty.is_empty() {
        return String::new();
    }
    let mut p = format!(
        "\nThe material is thin, so the world grows a layer at a time. Empty now: {}. The author asked, so \
suggest one piece for one empty layer: first a thing from the author's library below that fits (propose it as an entry with \
its library name as the title and say it's theirs), and only if nothing fits, a piece of your own. Either way it waits as a \
proposal the author accepts, edits or declines; never add more than one layer's worth at once.\n",
        empty.iter().map(|l| layer_label(Some(l))).collect::<Vec<_>>().join(", ")
    );
    if !library.is_empty() {
        p.push_str("\nThe author's library:\n");
        for (kind, name) in library.iter().take(40) {
            p.push_str(&format!("- {name} ({kind})\n"));
        }
    }
    p
}

/// What a reply proposes, before it touches the world.
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub centers: Vec<Proposal>,
    pub entries: Vec<Entry>,
    pub spokes: Vec<Spoke>,
    /// (index of a waiting entry, its new placement).
    pub places: Vec<(String, Entry)>,
}

fn find_block(text: &str) -> Option<(usize, usize, &str)> {
    for tag in ["```world", "```json"] {
        if let Some(start) = text.rfind(tag) {
            let body_start = start + tag.len();
            let rest = &text[body_start..];
            let close = rest.find("```")?;
            return Some((start, body_start + close + 3, &rest[..close]));
        }
    }
    None
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn opt_of(v: &Value, k: &str) -> Option<String> {
    Some(str_of(v, k)).filter(|s| !s.is_empty() && s != "null")
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Split a reply into prose and checked proposals (dropped ones are named).
pub fn parse_reply(text: &str, w: &World) -> (String, Parsed, Vec<String>) {
    let (prose, block) = match find_block(text) {
        Some((start, end, body)) => (assist::tidy(&format!("{}\n\n{}", &text[..start], &text[end..])), Some(body)),
        None => (assist::tidy(text), None),
    };
    let mut out = Parsed::default();
    let mut dropped = Vec::new();
    let Some(body) = block else { return (prose, out, dropped) };
    let Ok(v) = serde_json::from_str::<Value>(body.trim()) else {
        dropped.push("a world block that wasn't valid JSON".into());
        return (prose, out, dropped);
    };
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();

    for c in list("center").into_iter().take(3) {
        let t = str_of(&c, "text");
        if t.is_empty() || same(&t, &w.center) {
            dropped.push("center".into());
            continue;
        }
        out.centers.push(Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            field: "center".into(),
            op: "replace".into(),
            find: None,
            before: Value::from(w.center.clone()),
            after: Value::from(t),
            state: "waiting".into(),
            label: opt_of(&c, "label"),
        });
    }

    // Spokes first, so entries can name a spoke proposed in the same reply.
    let mut names: Vec<(String, String)> = w.spokes.iter().map(|s| (s.name.clone(), s.id.clone())).collect();
    let mut raw_ties: Vec<Vec<Value>> = Vec::new();
    for s in &list("spokes") {
        let name = str_of(s, "name");
        if name.is_empty() || names.iter().any(|(n, _)| same(n, &name)) {
            dropped.push(if name.is_empty() { "a spoke with no name".into() } else { format!("spoke {name}") });
            continue;
        }
        let id = uuid::Uuid::new_v4().to_string();
        names.push((name.clone(), id.clone()));
        out.spokes.push(Spoke { id, name, nature: str_of(s, "nature"), ties: vec![], pending: true });
        raw_ties.push(s.get("ties").and_then(Value::as_array).cloned().unwrap_or_default());
    }
    let spoke_id = |n: Option<String>| n.and_then(|n| names.iter().find(|(x, _)| same(x, &n)).map(|(_, id)| id.clone()));
    for (s, ties) in out.spokes.iter_mut().zip(raw_ties) {
        for t in ties {
            let how = str_of(&t, "how");
            if let (true, Some(to)) = (world::SPOKE_TIES.contains(&how.as_str()), spoke_id(opt_of(&t, "to"))) {
                s.ties.push(SpokeTie { how, to });
            }
        }
    }

    let kind_of = |e: &Value| Some(str_of(e, "kind")).filter(|k| world::ENTRY_KINDS.contains(&k.as_str()));
    let layer_of = |e: &Value| opt_of(e, "layer").filter(|l| world::LAYERS.contains(&l.as_str()));
    for e in list("entries") {
        let (title, text) = (str_of(&e, "title"), str_of(&e, "text"));
        let Some(kind) = kind_of(&e) else {
            dropped.push(if title.is_empty() { "an entry of no known kind".into() } else { title });
            continue;
        };
        if title.is_empty() && text.is_empty() {
            dropped.push("an empty entry".into());
            continue;
        }
        let replaces = opt_of(&e, "replaces").and_then(|r| w.entries.iter().find(|x| !x.pending && same(&x.title, &r)).map(|x| x.id.clone()));
        if replaces.is_none() && w.entries.iter().any(|x| same(&x.title, &title) && same(&x.text, &text)) {
            continue;
        }
        out.entries.push(Entry {
            kind,
            title,
            text,
            layer: layer_of(&e),
            spoke: spoke_id(opt_of(&e, "spoke")),
            origin: "assisted".into(),
            diverges: opt_of(&e, "diverges"),
            replaces,
            ..Entry::default()
        });
    }

    for pl in list("place") {
        let title = str_of(&pl, "title");
        let Some(e) = w.entries.iter().find(|x| x.pending && same(&x.title, &title)) else {
            dropped.push(format!("place {title}"));
            continue;
        };
        let mut moved = e.clone();
        if let Some(k) = kind_of(&pl) {
            moved.kind = k;
        }
        if pl.get("layer").is_some() {
            moved.layer = layer_of(&pl);
        }
        if let Some(s) = spoke_id(opt_of(&pl, "spoke")) {
            moved.spoke = Some(s);
        }
        if let Some(d) = opt_of(&pl, "diverges") {
            moved.diverges = Some(d);
        }
        if moved != *e {
            out.places.push((e.id.clone(), moved));
        }
    }
    (prose, out, dropped)
}

/// Put a reply's proposals on the world: spokes and entries as pending,
/// placements onto entries that are still waiting. Centers stay in the turn.
pub fn apply(conn: &Connection, id: &str, p: &Parsed) -> Result<World, String> {
    let mut w = world::get(conn, id)?;
    for (eid, moved) in &p.places {
        if let Some(e) = w.entries.iter_mut().find(|e| &e.id == eid && e.pending) {
            *e = moved.clone();
        }
    }
    w.spokes.extend(p.spokes.iter().cloned());
    world::put(conn, w)?;
    world::propose(conn, id, p.entries.clone(), vec![])
}

/// Accept (with your edit) or set aside a suggested center. Accepting one
/// sets the turn's other centers aside and moves the interview on to Above.
pub fn resolve(conn: &Connection, id: &str, proposal_id: &str, accept: bool, edited: Option<Value>) -> Result<WorldAssistView, String> {
    let turns = assist::turns_in(conn, TABLE, OWNER, id)?;
    let turn = turns.iter().find(|t| t.proposals.iter().any(|p| p.id == proposal_id)).ok_or("That suggestion isn't here any more.")?;
    let mut props = turn.proposals.clone();
    let i = props.iter().position(|p| p.id == proposal_id).expect("found above");
    if props[i].state != "waiting" {
        return view(conn, id);
    }
    if accept {
        let text = match &edited {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(_) => return Err("A center needs some words.".into()),
            None => props[i].after.as_str().unwrap_or("").to_string(),
        };
        let mut w = world::get(conn, id)?;
        w.center = text;
        w.provenance.insert("center".into(), Value::from("assisted"));
        if w.step == "seed" {
            w.step = "above".into();
        }
        world::put(conn, w)?;
        props[i].state = if edited.is_some() { "edited".into() } else { "accepted".into() };
        for (j, p) in props.iter_mut().enumerate() {
            if j != i && p.field == "center" && p.state == "waiting" {
                p.state = "rejected".into();
            }
        }
    } else {
        props[i].state = "rejected".into();
    }
    conn.execute(
        "UPDATE world_turn SET proposals = ?2 WHERE id = ?1",
        rusqlite::params![turn.id, serde_json::to_string(&props).map_err(assist::err)?],
    )
    .map_err(assist::err)?;
    view(conn, id)
}

/// What Kyma says when it proposed things but wrote no words.
pub fn summary(p: &Parsed) -> String {
    let mut bits = Vec::new();
    if !p.centers.is_empty() {
        bits.push(format!("{} center{}", p.centers.len(), if p.centers.len() == 1 { "" } else { "s" }));
    }
    if !p.entries.is_empty() {
        bits.push(format!("{} entr{}", p.entries.len(), if p.entries.len() == 1 { "y" } else { "ies" }));
    }
    if !p.spokes.is_empty() {
        bits.push(format!("{} spoke{}", p.spokes.len(), if p.spokes.len() == 1 { "" } else { "s" }));
    }
    if !p.places.is_empty() {
        bits.push(format!("a place for {} waiting piece{}", p.places.len(), if p.places.len() == 1 { "" } else { "s" }));
    }
    if bits.is_empty() {
        String::new()
    } else {
        format!("I've proposed {}. Nothing changes until you accept.", bits.join(", "))
    }
}

// ── Seal (W4): the world's primitives, ported from the April derivation ──

/// The derivation prompt (`build_primitive_derivation_prompt`), read from
/// the world's center, axis entries and wheel instead of the April seed.
pub fn primitives_prompt(w: &World) -> String {
    let mut s = String::from("\
You are decomposing an author's world into a catalog of world primitives: the load-bearing concepts that ground all \
future content in it. They are given to the models that play in this world so they cannot invent content that \
contradicts the world's spirit.\n\n\
## Three layers\n\n\
tonal: the cosmogonic core. What this world IS at its center: origin claims, foundational themes, its load-bearing \
tensions. Violating one would make it feel like a different world.\n\
axis: vertical depth. What above, here and below mean in this specific world, and how the layers relate.\n\
wheel: horizontal pillars. Recurring forces, factions, tensions and pressures that radiate around the center.\n\n## The world\n\n");
    s.push_str(&format!("### Center\n{}\n\n", w.center.trim()));
    for (l, label) in [("above", "Above"), ("here", "Here"), ("below", "Below")] {
        let on: Vec<&Entry> = w.entries.iter().filter(|e| !e.pending && e.layer.as_deref() == Some(l)).collect();
        if !on.is_empty() {
            s.push_str(&format!("### Axis {label}\n"));
            for e in on {
                s.push_str(&format!("- {} ({}): {}\n", e.title, e.kind, line(&e.text, 400)));
            }
            s.push('\n');
        }
    }
    let spokes: Vec<&Spoke> = w.spokes.iter().filter(|s| !s.pending).collect();
    if !spokes.is_empty() {
        s.push_str("### Wheel\n");
        for sp in spokes {
            s.push_str(&format!("- {}: {}\n", sp.name, line(&sp.nature, 300)));
        }
        s.push('\n');
    }
    s.push_str("## Your task\n\n\
Derive 6 to 14 primitives in all across the three layers (typically 2-4 tonal, 2-5 axis, 2-5 wheel). Quality over \
quantity. Each has a name (a short evocative label, 3-6 words), a layer (tonal, axis or wheel) and a body (1-3 \
sentences: the primitive itself, abstracted from the world, not paraphrasing it; it should apply to many specific \
things, not name one). Do not invent what the world doesn't imply. Where it is silent on a layer, give fewer \
primitives there rather than fabricating.\n\n\
## Output\n\nA JSON array wrapped in <primitives>...</primitives> tags, no prose outside them:\n\
<primitives>[{\"layer\": \"tonal\", \"name\": \"...\", \"body\": \"...\"}]</primitives>");
    s
}

/// Read the derived primitives (an unreadable reply gives none).
pub fn parse_primitives(text: &str) -> Vec<world::Primitive> {
    let body = match (text.find("<primitives>"), text.rfind("</primitives>")) {
        (Some(a), Some(b)) if b > a => &text[a + 12..b],
        _ => match (text.find('['), text.rfind(']')) {
            (Some(a), Some(b)) if b > a => &text[a..=b],
            _ => return vec![],
        },
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body.trim()) else { return vec![] };
    items
        .iter()
        .filter_map(|p| {
            let layer = str_of(p, "layer").to_lowercase();
            let (name, body) = (str_of(p, "name"), str_of(p, "body"));
            (world::PRIMITIVE_LAYERS.contains(&layer.as_str()) && !name.is_empty() && !body.is_empty())
                .then(|| world::Primitive { id: uuid::Uuid::new_v4().to_string(), layer, name, body, pending: true })
        })
        .take(14)
        .collect()
}

/// Put freshly derived primitives on the world: they replace the ones still
/// waiting; accepted ones stay.
pub fn set_primitives(conn: &Connection, id: &str, fresh: Vec<world::Primitive>) -> Result<World, String> {
    let mut w = world::get(conn, id)?;
    w.primitives.retain(|p| !p.pending);
    w.primitives.extend(fresh);
    world::put(conn, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn opening_b_proposes_centers_and_accepting_one_sets_the_rest_aside() {
        let conn = db();
        let w = world::new_world(&conn, "Saltmarsh", "").unwrap();
        let (line, next) = opening(&w, true);
        assert!(line.contains("center") && next.len() == 2);
        let mat = "- Sapphire Rod, an item (re-rooted…)";
        assert!(!system_prompt(&w, mat).contains("candidate centers"), "by default Kyma asks which thread is the center");
        assert!(system_prompt(&w, mat).contains("which one sits at the center"));
        assert!(system_prompt_for(&w, mat, true).contains("candidate centers"), "asked to propose, it does");
        assert!(asks_for_proposals("I don't know. What do you think?") && asks_for_proposals("Suggest a center") && !asks_for_proposals("Show me the threads you notice"));
        let reply = "I see two things circling.\n```world\n{\"center\":[{\"label\":\"The drowned sun\",\"text\":\"The sun drowned, and the sea kept it.\"},\
{\"label\":\"Salt\",\"text\":\"Salt remembers.\"},{\"text\":\"\"}]}\n```";
        let (prose, p, dropped) = parse_reply(reply, &w);
        assert_eq!(prose, "I see two things circling.");
        assert_eq!(p.centers.len(), 2);
        assert_eq!(dropped, ["center"]);
        append(&conn, &w.id, "kyma", &prose, &p.centers, &[]).unwrap();
        let v = resolve(&conn, &w.id, &p.centers[1].id, true, Some(Value::from("Salt remembers what the sea forgets."))).unwrap();
        let w = &v.world.world;
        assert_eq!(w.center, "Salt remembers what the sea forgets.");
        assert_eq!(w.provenance["center"], "assisted");
        assert_eq!(w.step, "above");
        assert_eq!(v.turns[0].proposals.iter().map(|p| p.state.as_str()).collect::<Vec<_>>(), ["rejected", "edited"]);
    }

    #[test]
    fn entries_spokes_and_placements_land_as_pending_and_never_move_accepted_ones() {
        let conn = db();
        let w = world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let mut keep = Entry { kind: "faction".into(), title: "Bell priests".into(), text: "They ring the hours.".into(), layer: Some("here".into()), origin: "desk".into(), ..Entry::default() };
        let mut rod = Entry { kind: "item".into(), title: "Sapphire Rod".into(), text: "Throws fire.".into(), layer: Some("here".into()), origin: "reroot".into(), pending: true, ..Entry::default() };
        keep.id = String::new();
        rod.id = String::new();
        let w = world::add_entry(&conn, &w.id, keep).unwrap();
        let w = world::add_entry(&conn, &w.id, rod).unwrap();
        let reply = "Fire in a drowned world pulls against it.\n```world\n{\
\"spokes\":[{\"name\":\"Tide\",\"nature\":\"the sea's patience\",\"ties\":[{\"how\":\"overcomes\",\"to\":\"Flame\"}]},{\"name\":\"Flame\",\"nature\":\"what remembers the sun\"}],\
\"entries\":[{\"kind\":\"tension\",\"title\":\"Who keeps the fire\",\"text\":\"The priests and the rod's holders both claim the last flame.\",\"layer\":\"below\",\"spoke\":\"Flame\"},\
{\"kind\":\"faction\",\"title\":\"Bell priests\",\"text\":\"They ring the drowned hours.\",\"layer\":\"here\",\"replaces\":\"Bell priests\"},{\"kind\":\"deity\",\"title\":\"x\"}],\
\"place\":[{\"title\":\"Sapphire Rod\",\"spoke\":\"Flame\",\"diverges\":\"fire in a world that drowned its sun\"},{\"title\":\"Bell priests\",\"layer\":\"above\"}]}\n```";
        let (_, p, dropped) = parse_reply(reply, &w);
        assert_eq!(dropped, ["x", "place Bell priests"], "an unknown kind and a move of an accepted entry are dropped");
        assert_eq!(p.spokes[0].ties.len(), 1, "a tie may name a spoke from the same reply");
        let w = apply(&conn, &w.id, &p).unwrap();
        assert_eq!(w.spokes.iter().filter(|s| s.pending).count(), 2);
        let rod = w.entries.iter().find(|e| e.title == "Sapphire Rod").unwrap();
        assert_eq!(rod.diverges.as_deref(), Some("fire in a world that drowned its sun"));
        assert_eq!(rod.spoke.as_deref(), Some(w.spokes[1].id.as_str()));
        let newer = w.entries.iter().find(|e| e.pending && e.title == "Bell priests").unwrap().clone();
        assert!(newer.replaces.is_some());
        let w = world::resolve(&conn, &w.id, &newer.id, true).unwrap();
        let priests: Vec<_> = w.entries.iter().filter(|e| e.title == "Bell priests").collect();
        assert_eq!(priests.len(), 1, "the replacement takes the old entry's place");
        assert_eq!(priests[0].text, "They ring the drowned hours.");
        let tide = w.spokes[0].id.clone();
        let w = world::resolve(&conn, &w.id, &tide, false).unwrap();
        assert_eq!(w.spokes.len(), 1);
        assert!(w.spokes[0].ties.is_empty(), "ties to a rejected spoke go with it");
    }

    #[test]
    fn primitives_are_read_and_wait_for_review_before_the_seal() {
        let conn = db();
        let w = world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        assert!(primitives_prompt(&w).contains("### Center\nThe sun drowned."));
        let got = parse_primitives("<primitives>[{\"layer\":\"tonal\",\"name\":\"Light kept underwater\",\"body\":\"What was lost is held, not gone.\"},\
{\"layer\":\"Wheel\",\"name\":\"Tide against flame\",\"body\":\"Patience checks memory.\"},{\"layer\":\"lore\",\"name\":\"x\",\"body\":\"y\"}]</primitives>");
        assert_eq!(got.iter().map(|p| p.layer.as_str()).collect::<Vec<_>>(), ["tonal", "wheel"]);
        let w = set_primitives(&conn, &w.id, got).unwrap();
        assert!(world::seal(&conn, &w.id).is_err(), "waiting primitives block the seal until reviewed");
        let (a, b) = (w.primitives[0].id.clone(), w.primitives[1].id.clone());
        world::resolve(&conn, &w.id, &a, true).unwrap();
        world::resolve(&conn, &w.id, &b, false).unwrap();
        let v = world::seal(&conn, &w.id).unwrap();
        assert!(v.note.contains("sealed"));
        assert_eq!(v.origin, "assisted", "the primitives are Kyma's reading, accepted by the author");
        let body = world::version_body(&conn, &w.id, v.seq).unwrap();
        assert_eq!(body["primitives"][0]["name"], "Light kept underwater");
        assert_eq!(world::seal(&conn, &w.id).unwrap().seq, v.seq, "sealing again with nothing new keeps the version");
    }
}
