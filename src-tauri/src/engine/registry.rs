//! The settings registry (Final VM Run slice 1). Every setting is declared as
//! data: an id, a label, which group and section of Settings it belongs in,
//! its kind, its default, and which scopes may hold a value. The Settings page
//! and the in-session menu render from this list, so a later mod, pack or
//! tracker adds an entry and nothing else.
//!
//! A value comes from the most specific scope that set it:
//!
//!   default -> app -> bundle -> world -> session
//!
//! (Erah 11-04: no story level. A session's settings are carried into the next
//! session of a story by `carry`.) The source is always returned beside the
//! value, so the screen can say "wounds: fantasy, from world w1".
//!
//! Storage is the one `kyma_setting` table: `set.app.<id>`,
//! `set.bundle.<bundle>.<id>`, `set.world.<world>.<id>` hold the plain value;
//! `set.session.<session>.<id>` holds `value<TAB>source` (source `session` or
//! `preset:<id>`). A setting may keep its app-level value under an older key
//! (`legacy_key`), so nothing already saved moves. A `Client` setting lives in
//! the app window (per-viewer look and feel); the registry only describes it.
//!
//! Gated settings (the adult opt-in) are described here but never set through
//! the registry and never exported: their own command keeps the attestation.

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    App,
    Bundle,
    World,
    Session,
}

impl Scope {
    pub fn parse(s: &str) -> Result<Scope, String> {
        match s {
            "app" => Ok(Scope::App),
            "bundle" => Ok(Scope::Bundle),
            "world" => Ok(Scope::World),
            "session" => Ok(Scope::Session),
            o => Err(format!("There's no settings level called {o}. Use app, bundle, world or session.")),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Scope::App => "app",
            Scope::Bundle => "bundle",
            Scope::World => "world",
            Scope::Session => "session",
        }
    }
}

pub const ALL_SCOPES: &[Scope] = &[Scope::App, Scope::Bundle, Scope::World, Scope::Session];
pub const APP_ONLY: &[Scope] = &[Scope::App];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Connect,
    Play,
    Content,
    Agents,
    /// Your Seams account and node (slice 7).
    Account,
    Advanced,
}

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// `on` / `off`.
    Bool,
    Choice(&'static [&'static str]),
    Int { lo: i64, hi: i64 },
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    /// The engine keeps the value in `kyma_setting`.
    Engine,
    /// The app window keeps it (per viewer); the registry only describes it.
    Client,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ui {
    /// The page draws it from the kind.
    Generic,
    /// A screen of its own draws it (models, reading menu, packs folder ...).
    Custom(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub struct SettingDef {
    /// `<area>.<name>`, e.g. `play.rolls`, `combat.wounds`.
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub group: Group,
    pub section: &'static str,
    pub kind: Kind,
    /// Empty string: "no value" (a blank number takes the engine's own default).
    pub default: &'static str,
    pub scopes: &'static [Scope],
    pub store: Store,
    pub legacy_key: Option<&'static str>,
    pub gated: bool,
    pub ui: Ui,
}

const fn d(id: &'static str, label: &'static str, group: Group, section: &'static str, kind: Kind, default: &'static str) -> SettingDef {
    SettingDef { id, label, help: "", group, section, kind, default, scopes: ALL_SCOPES, store: Store::Engine, legacy_key: None, gated: false, ui: Ui::Generic }
}

impl SettingDef {
    const fn help(mut self, h: &'static str) -> Self {
        self.help = h;
        self
    }
    const fn app_only(mut self) -> Self {
        self.scopes = APP_ONLY;
        self
    }
    const fn client(mut self) -> Self {
        self.store = Store::Client;
        self.scopes = APP_ONLY;
        self
    }
    const fn legacy(mut self, k: &'static str) -> Self {
        self.legacy_key = Some(k);
        self
    }
    const fn custom(mut self, name: &'static str) -> Self {
        self.ui = Ui::Custom(name);
        self
    }
    const fn gated(mut self) -> Self {
        self.gated = true;
        self
    }
}

const ON_OFF: Kind = Kind::Bool;
const THOUGHTS: &[&str] = &["subtext", "hidden"];
const CANON: &[&str] = &["hybrid", "strict", "off"];
const WHO: &[&str] = &["room", "last"];

/// Every setting the app itself declares. Mods add theirs through `from_rule`
/// (table rules) or their own entries; packs add saved values, not entries.
pub static APP_DEFS: &[SettingDef] = &[
    // Connect
    d("connect.models", "Models and saved setups", Group::Connect, "Models", Kind::Text, "").app_only().custom("models").help("Which server and model each lane uses. A saved setup is never swapped for another model behind your back."),
    // Play: reading is per viewer
    d("reading.text_size", "Text size", Group::Play, "Reading", Kind::Choice(&["smaller", "book", "larger"]), "smaller").client().custom("reading"),
    d("reading.measure", "Line width", Group::Play, "Reading", Kind::Choice(&["narrow", "book", "wide"]), "wide").client().custom("reading"),
    d("reading.long_replies", "Long replies", Group::Play, "Reading", Kind::Choice(&["short", "preview", "all"]), "all").client().custom("reading"),
    d("reading.reply_length", "Reply length", Group::Play, "Reading", Kind::Choice(&["brief", "measured", "long"]), "measured").client().custom("reading"),
    d("reading.skin", "Skin", Group::Play, "Reading", Kind::Choice(&["light", "dark"]), "light").client().custom("reading"),
    d("reading.voices", "Colour speech and emotes", Group::Play, "Reading", Kind::Choice(&["colour", "plain"]), "colour").client().custom("reading"),
    // Play: group sessions, rolls, turns, canon
    d("play.who_speaks", "Who answers", Group::Play, "Group sessions", Kind::Choice(WHO), "room")
        .help("With nobody picked or named: whoever your line stirs most (room), or whoever spoke last."),
    d("play.rolls", "Let characters ask for rolls", Group::Play, "Rolls", ON_OFF, "on")
        .help("When a character tries something risky, the model stops at the attempt and Kyma rolls for it."),
    d("play.read_turns", "Read what I didn't mark", Group::Play, "Your turns", ON_OFF, "on")
        .help("Kyma splits your unmarked writing into what you say, do and think. Off, it reaches the characters as narration."),
    d("play.thoughts", "Your thoughts", Group::Play, "Your turns", Kind::Choice(THOUGHTS), "subtext")
        .help("subtext: the model can play off your thoughts. hidden: it is told only that you had thoughts."),
    d("play.canon", "Canon", Group::Play, "Canon", Kind::Choice(CANON), "hybrid")
        .help("hybrid records as we play; strict waits for you to accept what the characters establish; off records nothing."),
    d("play.auto_items", "Add small props myself", Group::Play, "Items", ON_OFF, "off")
        .help("When a character handles something Kyma has never met (a cup, a letter, a key), add it to My items without asking. Weapons, clothes and anything gated always wait for you."),
    d("trackers.use", "Trackers in play", Group::Play, "Trackers", Kind::Text, "")
        .help("Which tracker types this story keeps, by id and separated by commas (popularity, hunger), or all. Blank: none. A bundle usually sets this for you."),
    d("powers.use", "Powers in play", Group::Play, "Powers", Kind::Text, "")
        .help("Which abilities this story lets characters use, by id and separated by commas (swordwork, chime-warmth), or all. Blank: none. A bundle usually sets this for you."),
    // Play: context
    d("ctx.lines", "Lines in view", Group::Play, "Context", Kind::Int { lo: 2, hi: 200 }, "").help("Most lines the characters see, newest first. Blank: 60."),
    d("ctx.tokens", "Prompt budget", Group::Play, "Context", Kind::Int { lo: 500, hi: 250000 }, "").help("Tokens the prompt may use; the meter's line. Blank: 24000."),
    d("ctx.compaction", "Summarize what falls out of view", Group::Play, "Context", ON_OFF, "on"),
    d("ctx.compact_min", "Summarize after", Group::Play, "Context", Kind::Int { lo: 1, hi: 200 }, "").help("Lines out of view before a summary is written. Blank: 6."),
    d("ctx.compact_max", "Each summary covers", Group::Play, "Context", Kind::Int { lo: 1, hi: 200 }, "").help("Most lines one summary covers. Blank: 30."),
    d("ctx.summary_tokens", "Summaries told", Group::Play, "Context", Kind::Int { lo: 50, hi: 12000 }, "").help("Tokens of summaries the characters are told. Blank: 750."),
    d("ctx.show_meter", "Show the meter", Group::Play, "Context", ON_OFF, "on").client(),
    // Content
    d("content.adult", "Gated content", Group::Content, "Gated content", ON_OFF, "off")
        .app_only()
        .gated()
        .custom("adult")
        .help("Off until you confirm you are an adult, each time you switch it on. Never exported."),
    d("render.auto_portrait", "Draft a portrait when I save a character", Group::Content, "Images", ON_OFF, "off")
        .app_only()
        .help("Off by default. On, saving a new character queues a first batch of pictures for you to look at; nothing is put on the card until you accept one."),
    d("render.auto_rerender", "Draft a new portrait when a character's looks change", Group::Content, "Images", ON_OFF, "off")
        .app_only()
        .help("Off by default. On, a new version with a different look queues a fresh batch for you to look at; it never replaces the portrait on its own."),
    d("render.batch", "Pictures per round", Group::Content, "Images", Kind::Int { lo: 1, hi: 8 }, "3").app_only().help("How many pictures each round of a portrait session draws. Blank: 3."),
    d("content.packs_dir", "Packs folder", Group::Content, "Packs", Kind::Text, "").app_only().legacy("packs.dir").custom("packs"),
    // Agents and export
    d("agents.carry_default", "Carry my edits over a linked source's recompile or re-read", Group::Agents, "Linked agents", ON_OFF, "off")
        .app_only()
        .legacy(super::agent::CARRY_DEFAULT_KEY)
        .help("Whether Kyma edits to an agent's character carry over its next recompile, unless that character says otherwise. For a world whose notes folder is the source, on keeps Kyma's words when both changed; off lets the note's words win unless you untick them."),
    d("digest.folder", "Session digest folder", Group::Agents, "Session digests", Kind::Text, "").app_only().legacy(super::digest::FOLDER_KEY),
    d("digest.auto_write", "Write a digest when a chapter ends", Group::Agents, "Session digests", Kind::Choice(&["on", "off"]), "off").app_only().legacy(super::digest::AUTO_WRITE_KEY),
    d("digest.markdown", "Also write each digest as a markdown note", Group::Agents, "Session digests", Kind::Choice(&["on", "off"]), "off").app_only().legacy(super::digest::MARKDOWN_KEY).help("Off by default. On, each digest written to the folder gets a readable note beside it, with links to the people in the scene: point the folder at a notes vault to keep your playthroughs with your worldbuilding."),
    // Advanced and tester
    d("seams.account", "Your Seams account", Group::Account, "Account", Kind::Text, "").app_only().custom("seams").help("Your identity key, minted on this device, and your link to a Seams node. The private key stays in Kyma's data folder and is never sent anywhere."),
    d("seams.node_url", "Seams node address", Group::Account, "Node", Kind::Text, "").app_only().help("A Seams node on this machine, like http://127.0.0.1:8080. Blank: the node-one default. Only loopback addresses are accepted; Kyma does not talk to a public node."),
    d("seams.auto_wrap", "Deposit a session when it is wrapped", Group::Account, "Node", Kind::Choice(&["on", "off"]), "off").app_only().help("When you end a sitting, send the session's digest to your node, signed. Off: nothing is sent unless you ask."),
    d("create.suggest_drafts", "Suggest my drafts on the front page", Group::Advanced, "Create", ON_OFF, "off").client(),
    d("tester.on", "Help me test what's new", Group::Advanced, "Tester tools", ON_OFF, "off").client(),
    d("tester.notes_dir", "Bug notes folder", Group::Advanced, "Tester tools", Kind::Text, "").client(),
    d("speed.reply_reading", "Read replies once they are shown", Group::Advanced, "Speed", Kind::Choice(&["after", "inline"]), "after")
        .help("A reply that came without its claim block is read for claims by a second model call. after: that call runs once the reply is on screen, while you read and type; your next line waits for it only if it is not done. inline: the turn ends after it, as before."),
    d("speed.overlap", "Ask independent reads together", Group::Advanced, "Speed", ON_OFF, "on")
        .help("Reading your line and checking whether a waiting character comes in do not depend on each other; on, they are asked at the same time."),
    d("speed.lean", "Lean prompts", Group::Advanced, "Speed", ON_OFF, "on")
        .help("Standing rules first and changing data last in the readers' prompts, and the world and lore before the engine's state in a reply's prompt. Same words in a steadier order, so a server that caches the front of a prompt keeps more of it."),
    d("speed.lore_chars", "Lore per reply (characters)", Group::Advanced, "Speed", Kind::Int { lo: 500, hi: 40000 }, "").help("Most characters of pulled lore one reply carries. Blank: 4000."),
    d("advanced.max_tokens", "Reply budget (tokens)", Group::Advanced, "Advanced", Kind::Int { lo: 128, hi: 32768 }, "").client().help("Blank uses the lane's .env value."),
];

/// A table rule a mod declares, as a registry entry (scopes: all four).
pub fn from_rule(id: &'static str, label: &'static str, options: &'static [&'static str], default: &'static str) -> SettingDef {
    d(id, label, Group::Play, "Table rules", Kind::Choice(options), default)
}

/// The app's own entries plus the rules the loaded mods declare.
pub fn all_defs(rules: &[super::rules::RuleDef]) -> Vec<SettingDef> {
    let mut v = APP_DEFS.to_vec();
    v.extend(rules.iter().map(|r| from_rule(r.id, r.label, r.options, r.default)));
    v
}

pub fn find<'a>(defs: &'a [SettingDef], id: &str) -> Result<&'a SettingDef, String> {
    defs.iter().find(|d| d.id == id).ok_or_else(|| format!("There's no setting called {id}."))
}

/// Check a value against its kind and return it in stored form. Blank clears
/// an Int or Text; a Bool accepts on/off/true/false.
pub fn normalize(def: &SettingDef, raw: &str) -> Result<String, String> {
    let t = raw.trim();
    match def.kind {
        Kind::Bool => match t {
            "on" | "true" | "1" => Ok("on".into()),
            "off" | "false" | "0" => Ok("off".into()),
            _ => Err(format!("{} is on or off, not {t}.", def.label)),
        },
        Kind::Choice(opts) => {
            if opts.contains(&t) {
                Ok(t.to_string())
            } else {
                Err(format!("{} can be {}, not {t}.", def.label, opts.join(", ")))
            }
        }
        Kind::Int { lo, hi } => {
            if t.is_empty() {
                return Ok(String::new());
            }
            let n: i64 = t.parse().map_err(|_| format!("{} needs a number from {lo} to {hi}.", def.label))?;
            if n < lo || n > hi {
                return Err(format!("{} needs a number from {lo} to {hi}.", def.label));
            }
            Ok(n.to_string())
        }
        Kind::Text => Ok(t.to_string()),
    }
}

/// Which world and bundle a session sits in. A settings page editing a world's
/// or bundle's defaults has no session, only that id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ctx {
    pub session: Option<String>,
    pub world: Option<String>,
    pub bundle: Option<String>,
}

impl Ctx {
    pub fn app() -> Ctx {
        Ctx::default()
    }
    pub fn of_session(conn: &Connection, session_id: &str) -> Ctx {
        // Straight from the binding row: a world whose body won't read still has its settings.
        let world = conn
            .query_row("SELECT world_id FROM world_binding WHERE session_id = ?1", [session_id], |r| r.get::<_, String>(0))
            .ok();
        // The session's own bundle, else the one its world runs (slice 2).
        let bundle = bundle_of(conn, session_id).or_else(|| world.as_deref().and_then(|w| super::bundles::of_world(conn, w)));
        Ctx { session: Some(session_id.to_string()), world, bundle }
    }
}

fn bundle_key(session_id: &str) -> String {
    format!("session.bundle.{session_id}")
}

/// The bundle a session was started from (slice 2 sets it; none until then).
pub fn bundle_of(conn: &Connection, session_id: &str) -> Option<String> {
    settings::get(conn, &bundle_key(session_id)).filter(|b| !b.is_empty())
}

pub fn set_bundle(conn: &Connection, session_id: &str, bundle: Option<&str>) -> Result<(), String> {
    settings::set(conn, &bundle_key(session_id), bundle.unwrap_or(""))
}

fn app_key(def: &SettingDef) -> String {
    def.legacy_key.map(str::to_string).unwrap_or_else(|| format!("set.app.{}", def.id))
}

fn key(def: &SettingDef, scope: Scope, scope_id: &str) -> String {
    match scope {
        Scope::App => app_key(def),
        s => format!("set.{}.{scope_id}.{}", s.name(), def.id),
    }
}

/// The value one scope holds, ignoring the others. Session values come back as
/// `(value, source)`; the rest as `(value, scope name)`.
fn layer(conn: &Connection, def: &SettingDef, scope: Scope, ctx: &Ctx) -> Option<(String, String)> {
    let scope_id = match scope {
        Scope::App => String::new(),
        Scope::Bundle => ctx.bundle.clone()?,
        Scope::World => ctx.world.clone()?,
        Scope::Session => ctx.session.clone()?,
    };
    if !def.scopes.contains(&scope) || def.store == Store::Client {
        return None;
    }
    let raw = settings::get(conn, &key(def, scope, &scope_id))?;
    let (value, source) = match scope {
        Scope::Session => match raw.split_once('\t') {
            Some((v, s)) => (v.to_string(), s.to_string()),
            None => return None,
        },
        Scope::App => (raw, "app".to_string()),
        s => (raw, format!("{}:{scope_id}", s.name())),
    };
    // A blank is "not set" for a choice or bool; for a number or text it is only
    // a value when the scope really holds it, which blank never does.
    if value.is_empty() {
        return None;
    }
    // A stored value the setting no longer accepts reads as unset.
    normalize(def, &value).ok().map(|v| (v, source))
}

/// The value from the scopes beneath the session: bundle, world, then app.
pub fn below_session(conn: &Connection, def: &SettingDef, ctx: &Ctx) -> Option<(String, String)> {
    [Scope::World, Scope::Bundle, Scope::App].into_iter().find_map(|s| layer(conn, def, s, ctx))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayerValue {
    pub scope: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resolved {
    pub id: String,
    pub label: String,
    pub help: String,
    pub group: Group,
    pub section: String,
    /// `bool`, `choice`, `int`, `text`.
    pub kind: &'static str,
    pub options: Vec<String>,
    pub lo: Option<i64>,
    pub hi: Option<i64>,
    pub scopes: Vec<&'static str>,
    pub store: &'static str,
    pub gated: bool,
    /// `generic`, or the name of the screen that draws it.
    pub ui: String,
    pub default: String,
    pub value: String,
    /// `default`, `app`, `bundle:<id>`, `world:<id>`, `preset:<id>` or `session`.
    pub source: String,
    /// The source in words where the id alone doesn't say it ("bundle Grounded duel"); empty otherwise.
    pub source_label: String,
    /// What each scope holds on this path (only those that hold one), most specific first.
    pub layers: Vec<LayerValue>,
}

pub fn resolve(conn: &Connection, def: &SettingDef, ctx: &Ctx) -> Resolved {
    let mut layers = Vec::new();
    for s in [Scope::Session, Scope::World, Scope::Bundle, Scope::App] {
        if let Some((v, _)) = layer(conn, def, s, ctx) {
            layers.push(LayerValue { scope: s.name(), value: v });
        }
    }
    let found = [Scope::Session, Scope::World, Scope::Bundle, Scope::App].into_iter().find_map(|s| layer(conn, def, s, ctx));
    let (mut value, source) = found.unwrap_or_else(|| (def.default.to_string(), "default".to_string()));
    // The adult opt-in keeps its own attested value.
    let mut source = source;
    if def.gated && def.id == "content.adult" {
        value = if settings::adult_on(conn) { "on".into() } else { "off".into() };
        source = if value == "on" { "app".into() } else { "default".into() };
    }
    let (kind, options, lo, hi) = match def.kind {
        Kind::Bool => ("bool", vec!["on".to_string(), "off".to_string()], None, None),
        Kind::Choice(o) => ("choice", o.iter().map(|s| s.to_string()).collect(), None, None),
        Kind::Int { lo, hi } => ("int", Vec::new(), Some(lo), Some(hi)),
        Kind::Text => ("text", Vec::new(), None, None),
    };
    Resolved {
        id: def.id.into(),
        label: def.label.into(),
        help: def.help.into(),
        group: def.group,
        section: def.section.into(),
        kind,
        options,
        lo,
        hi,
        scopes: def.scopes.iter().map(|s| s.name()).collect(),
        store: if def.store == Store::Client { "client" } else { "engine" },
        gated: def.gated,
        ui: match def.ui {
            Ui::Generic => "generic".into(),
            Ui::Custom(n) => n.into(),
        },
        default: def.default.into(),
        value,
        source_label: source.strip_prefix("bundle:").map(|id| super::bundles::source_words(conn, id)).unwrap_or_default(),
        source,
        layers,
    }
}

pub fn resolve_all(conn: &Connection, defs: &[SettingDef], ctx: &Ctx) -> Vec<Resolved> {
    defs.iter().map(|d| resolve(conn, d, ctx)).collect()
}

/// Set (or, with `None`, clear) the value one scope holds. `source` is only
/// used at the session scope (`session`, or `preset:<id>`).
pub fn set(conn: &Connection, def: &SettingDef, scope: Scope, scope_id: &str, value: Option<&str>, source: &str) -> Result<(), String> {
    if def.gated {
        return Err(format!("{} is changed only from its own switch, which asks you to confirm each time.", def.label));
    }
    if def.store == Store::Client {
        return Err(format!("{} is kept by the app window, per viewer.", def.label));
    }
    if !def.scopes.contains(&scope) {
        return Err(format!("{} can't be set at the {} level.", def.label, scope.name()));
    }
    if scope != Scope::App && scope_id.is_empty() {
        return Err(format!("Say which {} this is for.", scope.name()));
    }
    let k = key(def, scope, scope_id);
    match value {
        None => {
            // Clearing the session's own value also clears the pre-registry rule key.
            settings::set(conn, &k, "")?;
            if scope == Scope::Session {
                settings::set(conn, &format!("rule.{scope_id}.{}", def.id), "")?;
            }
            Ok(())
        }
        Some(v) => {
            let v = normalize(def, v)?;
            if v.is_empty() {
                return set(conn, def, scope, scope_id, None, source);
            }
            if scope == Scope::Session {
                settings::set(conn, &k, &format!("{v}\t{source}"))
            } else {
                settings::set(conn, &k, &v)
            }
        }
    }
}

/// A new session (a branch, or the next session of a story) starts with the
/// settings the old one ended with: its own values, and its bundle. Copied by
/// prefix, so a mod's rules come along without the engine knowing them. A row
/// from an earlier build (`rule.<session>.<rule>`) is carried under the new key.
pub fn carry(conn: &Connection, from: &str, to: &str) -> Result<usize, String> {
    let esc = |p: &str| format!("{}%", p.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let new_prefix = format!("set.session.{from}.");
    let mut n = 0;
    // The earlier-build rows first, so a row under the new key replaces one for the same setting.
    for p in [format!("rule.{from}."), new_prefix.clone()] {
        let mut st = conn.prepare("SELECT key, value FROM kyma_setting WHERE key LIKE ?1 ESCAPE '\\' AND value <> ''").map_err(|e| e.to_string())?;
        let rows: Vec<(String, String)> = st.query_map([esc(&p)], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        for (k, v) in rows {
            settings::set(conn, &format!("set.session.{to}.{}", &k[p.len()..]), &v)?;
            n += 1;
        }
    }
    // The bundle comes along as a copy of its own: editing the branch's bundle leaves the first alone.
    if let Some(b) = bundle_of(conn, from) {
        let own = super::bundles::clone_copy(conn, &b).unwrap_or(b);
        set_bundle(conn, to, Some(&own))?;
    }
    Ok(n)
}

/// What the session plays by, as the turn's options: only the settings some level
/// has set (a value still at its default is left out, so the engine's own default
/// applies exactly as before). The app builds the same from `settings_get`.
#[cfg_attr(not(test), allow(dead_code))] // the harness plays by it; the app builds the same from `settings_get`
pub fn turn_options(conn: &Connection, defs: &[SettingDef], session_id: &str) -> serde_json::Value {
    use serde_json::{json, Map, Value};
    let ctx = Ctx::of_session(conn, session_id);
    let got = |id: &str| -> Option<String> {
        let d = defs.iter().find(|d| d.id == id)?;
        let r = resolve(conn, d, &ctx);
        (r.source != "default" && !r.value.is_empty()).then_some(r.value)
    };
    let on = |v: String| v != "off";
    let num = |id: &str| got(id).and_then(|v| v.parse::<u64>().ok());
    let mut o = Map::new();
    if let Some(v) = got("play.who_speaks") {
        o.insert("who".into(), json!(v));
    }
    if let Some(v) = got("play.rolls") {
        o.insert("rolls".into(), json!(on(v)));
    }
    if let Some(v) = got("play.canon") {
        o.insert("canon".into(), json!(v));
    }
    if let Some(v) = got("play.thoughts") {
        o.insert("thoughts".into(), json!(v));
    }
    if let Some(v) = got("play.read_turns") {
        o.insert("read_turns".into(), json!(on(v)));
    }
    let mut sp = Map::new();
    if let Some(v) = got("speed.reply_reading") {
        sp.insert("reply_reading".into(), json!(v));
    }
    if let Some(v) = got("speed.overlap") {
        sp.insert("overlap".into(), json!(on(v)));
    }
    if let Some(v) = got("speed.lean") {
        sp.insert("lean".into(), json!(on(v)));
    }
    if let Some(n) = num("speed.lore_chars") {
        sp.insert("lore_chars".into(), json!(n));
    }
    if !sp.is_empty() {
        o.insert("speed".into(), Value::Object(sp));
    }
    let mut c = Map::new();
    if let Some(n) = num("ctx.lines") {
        c.insert("history_entries".into(), json!(n));
    }
    if let Some(n) = num("ctx.tokens") {
        c.insert("char_budget".into(), json!(n * 4));
    }
    if let Some(v) = got("ctx.compaction") {
        c.insert("compaction".into(), json!(on(v)));
    }
    if let Some(n) = num("ctx.compact_min") {
        c.insert("min_lines".into(), json!(n));
    }
    if let Some(n) = num("ctx.compact_max") {
        c.insert("max_lines".into(), json!(n));
    }
    if let Some(n) = num("ctx.summary_tokens") {
        c.insert("summary_chars".into(), json!(n * 4));
    }
    if !c.is_empty() {
        o.insert("context".into(), Value::Object(c));
    }
    Value::Object(o)
}

/// One line saying what a setting is on this path and where that came from; the
/// words the persona logs and the screen use.
#[cfg_attr(not(test), allow(dead_code))]
pub fn describe(conn: &Connection, defs: &[SettingDef], session_id: &str, id: &str) -> String {
    let Some(d) = defs.iter().find(|d| d.id == id) else { return format!("{id}: not a setting") };
    let ctx = Ctx::of_session(conn, session_id);
    let r = resolve(conn, d, &ctx);
    let name = ctx.world.as_ref().and_then(|w| conn.query_row("SELECT name FROM world WHERE id = ?1", [w], |r| r.get::<_, String>(0)).ok());
    let from = match r.source.as_str() {
        "default" => "default".to_string(),
        "app" => "your default".to_string(),
        "session" => "this session".to_string(),
        s if s.starts_with("world:") => format!("world {}", name.as_deref().unwrap_or(&s[6..])),
        s if s.starts_with("bundle:") => super::bundles::source_words(conn, &s[7..]),
        s => s.to_string(),
    };
    format!("{}: {} (from {from})", r.id, if r.value.is_empty() { "unset".to_string() } else { r.value })
}

// ---------------------------------------------------------------- profiles

/// A settings profile: what a person (or, in slice 2, a bundle) ships so another
/// install starts the same way. Session values and gated settings never travel.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub kyma_settings_profile: u32,
    #[serde(default)]
    pub exported_at: String,
    #[serde(default)]
    pub app: BTreeMap<String, String>,
    #[serde(default)]
    pub bundles: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    pub worlds: BTreeMap<String, BTreeMap<String, String>>,
    /// Per-viewer settings (the app window's own); the app fills and applies these.
    #[serde(default)]
    pub client: BTreeMap<String, String>,
}

fn rows_with_prefix(conn: &Connection, prefix: &str) -> Vec<(String, String)> {
    let mut st = match conn.prepare("SELECT key, value FROM kyma_setting WHERE key LIKE ?1 ESCAPE '\\'") {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let like = format!("{}%", prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    st.query_map([like], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

pub fn export_profile(conn: &Connection, defs: &[SettingDef], with_worlds: bool) -> Profile {
    let mut p = Profile { kyma_settings_profile: 1, exported_at: chrono::Utc::now().to_rfc3339(), ..Profile::default() };
    for def in defs.iter().filter(|d| !d.gated && d.store == Store::Engine && d.ui == Ui::Generic) {
        if let Some((v, _)) = layer(conn, def, Scope::App, &Ctx::app()) {
            p.app.insert(def.id.into(), v);
        }
    }
    let scoped = |scope: Scope, into: &mut BTreeMap<String, BTreeMap<String, String>>| {
        let prefix = format!("set.{}.", scope.name());
        for (k, v) in rows_with_prefix(conn, &prefix) {
            let rest = &k[prefix.len()..];
            // `<scope id>.<setting id>`: a setting id has a dot too, so match known ids by suffix.
            let Some(def) = defs.iter().find(|d| rest.ends_with(&format!(".{}", d.id))) else { continue };
            if def.gated || v.is_empty() || !def.scopes.contains(&scope) {
                continue;
            }
            let sid = &rest[..rest.len() - def.id.len() - 1];
            if sid.is_empty() {
                continue;
            }
            into.entry(sid.to_string()).or_default().insert(def.id.into(), v);
        }
    };
    scoped(Scope::Bundle, &mut p.bundles);
    if with_worlds {
        scoped(Scope::World, &mut p.worlds);
    }
    p
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skipped {
    pub scope: String,
    pub id: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Imported {
    pub applied: usize,
    pub skipped: Vec<Skipped>,
    /// The per-viewer entries that were valid; the app window applies these.
    pub client: BTreeMap<String, String>,
}

/// Validate a profile and (unless `dry_run`) write it. Unknown, gated and
/// out-of-range entries are skipped with a reason, never guessed at.
pub fn import_profile(conn: &Connection, defs: &[SettingDef], profile: &Profile, dry_run: bool) -> Result<Imported, String> {
    if profile.kyma_settings_profile != 1 {
        return Err("That file isn't a Kyma settings profile.".into());
    }
    let mut out = Imported::default();
    let put = |scope: Scope, scope_id: &str, id: &str, raw: &str, out: &mut Imported| {
        let skip = |why: String, out: &mut Imported| out.skipped.push(Skipped { scope: scope.name().into(), id: id.into(), why });
        let Some(def) = defs.iter().find(|d| d.id == id) else { return skip("no loaded mod or app declares it".into(), out) };
        if def.gated {
            return skip("gated settings are never imported; switch it on yourself".into(), out);
        }
        if !def.scopes.contains(&scope) {
            return skip(format!("not available at the {} level", scope.name()), out);
        }
        let v = match normalize(def, raw) {
            Ok(v) => v,
            Err(e) => return skip(e, out),
        };
        if def.store == Store::Client {
            out.client.insert(id.into(), v);
            return;
        }
        if !dry_run && set(conn, def, scope, scope_id, Some(&v), "session").is_err() {
            return skip("could not be saved".into(), out);
        }
        out.applied += 1;
    };
    for (id, v) in &profile.app {
        put(Scope::App, "", id, v, &mut out);
    }
    for (b, m) in &profile.bundles {
        for (id, v) in m {
            put(Scope::Bundle, b, id, v, &mut out);
        }
    }
    for (w, m) in &profile.worlds {
        for (id, v) in m {
            put(Scope::World, w, id, v, &mut out);
        }
    }
    for (id, v) in &profile.client {
        put(Scope::App, "", id, v, &mut out);
    }
    Ok(out)
}

// --------------------------------------------------------------- first run

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub id: &'static str,
    pub label: &'static str,
    pub required: bool,
    pub done: bool,
    /// Where the screen sends the person for this step.
    pub go: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstRun {
    pub steps: Vec<Step>,
    /// A model is connected and there is someone to play with: a world is never required.
    pub ready: bool,
}

/// The first-run path (Erah 11-04): connect a model, import or create a
/// character, start. Picking a world is optional.
pub fn first_run(conn: &Connection, model_connected: bool) -> FirstRun {
    let characters: i64 = conn.query_row("SELECT COUNT(*) FROM character WHERE status = 'active'", [], |r| r.get(0)).unwrap_or(0);
    let worlds: i64 = conn.query_row("SELECT COUNT(*) FROM world", [], |r| r.get(0)).unwrap_or(0);
    let steps = vec![
        Step { id: "model", label: "Connect a model", required: true, done: model_connected, go: "/settings#models" },
        Step { id: "character", label: "Import or create a character", required: true, done: characters > 0, go: "/create" },
        Step { id: "world", label: "Pick a world (optional)", required: false, done: worlds > 0, go: "/worlds" },
    ];
    let ready = steps.iter().filter(|s| s.required).all(|s| s.done);
    FirstRun { steps, ready }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&c).unwrap();
        c
    }

    fn defs() -> Vec<SettingDef> {
        all_defs(&[])
    }

    fn def<'a>(ds: &'a [SettingDef], id: &str) -> &'a SettingDef {
        find(ds, id).unwrap()
    }

    #[test]
    fn a_value_is_the_default_until_a_scope_sets_it() {
        let c = conn();
        let ds = defs();
        let rolls = def(&ds, "play.rolls");
        let r = resolve(&c, rolls, &Ctx::app());
        assert_eq!((r.value.as_str(), r.source.as_str()), ("on", "default"));
        set(&c, rolls, Scope::App, "", Some("off"), "session").unwrap();
        let r = resolve(&c, rolls, &Ctx::app());
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "app"));
    }

    #[test]
    fn world_beats_app_and_session_beats_world_and_clearing_goes_back() {
        let c = conn();
        let ds = defs();
        let canon = def(&ds, "play.canon");
        // A session of world w1; another session in no world.
        c.execute_batch("CREATE TABLE IF NOT EXISTS _x (a)").unwrap();
        let ctx = Ctx { session: Some("s1".into()), world: Some("w1".into()), bundle: None };
        let other = Ctx { session: Some("s2".into()), world: Some("w2".into()), bundle: None };
        set(&c, canon, Scope::App, "", Some("strict"), "session").unwrap();
        set(&c, canon, Scope::World, "w1", Some("off"), "session").unwrap();
        let r = resolve(&c, canon, &ctx);
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "world:w1"), "world beats app");
        assert_eq!(resolve(&c, canon, &other).source, "app", "another world is untouched");
        set(&c, canon, Scope::Session, "s1", Some("hybrid"), "session").unwrap();
        let r = resolve(&c, canon, &ctx);
        assert_eq!((r.value.as_str(), r.source.as_str()), ("hybrid", "session"), "session beats world");
        assert_eq!(r.layers.iter().map(|l| l.scope).collect::<Vec<_>>(), vec!["session", "world", "app"]);
        set(&c, canon, Scope::Session, "s1", None, "session").unwrap();
        let r = resolve(&c, canon, &ctx);
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "world:w1"), "clearing returns to the world's value");
    }

    #[test]
    fn bundle_sits_between_app_and_world() {
        let c = conn();
        let ds = defs();
        let who = def(&ds, "play.who_speaks");
        set(&c, who, Scope::App, "", Some("last"), "session").unwrap();
        set(&c, who, Scope::Bundle, "grounded", Some("room"), "session").unwrap();
        let ctx = Ctx { session: Some("s1".into()), world: Some("w1".into()), bundle: Some("grounded".into()) };
        assert_eq!(resolve(&c, who, &ctx).source, "bundle:grounded");
        set(&c, who, Scope::World, "w1", Some("last"), "session").unwrap();
        assert_eq!(resolve(&c, who, &ctx).source, "world:w1");
    }

    #[test]
    fn values_are_checked_against_the_kind() {
        let c = conn();
        let ds = defs();
        assert!(set(&c, def(&ds, "play.canon"), Scope::App, "", Some("brutal"), "session").is_err());
        assert!(set(&c, def(&ds, "ctx.lines"), Scope::App, "", Some("9999"), "session").is_err());
        assert!(set(&c, def(&ds, "ctx.lines"), Scope::App, "", Some("abc"), "session").is_err());
        set(&c, def(&ds, "ctx.lines"), Scope::App, "", Some("80"), "session").unwrap();
        assert_eq!(resolve(&c, def(&ds, "ctx.lines"), &Ctx::app()).value, "80");
        // A blank number is back to the engine's own default.
        set(&c, def(&ds, "ctx.lines"), Scope::App, "", Some(""), "session").unwrap();
        let r = resolve(&c, def(&ds, "ctx.lines"), &Ctx::app());
        assert_eq!((r.value.as_str(), r.source.as_str()), ("", "default"));
        assert_eq!(normalize(def(&ds, "play.rolls"), "true").unwrap(), "on");
        // A level the setting doesn't offer.
        assert!(set(&c, def(&ds, "agents.carry_default"), Scope::Session, "s1", Some("on"), "session").is_err());
        assert!(set(&c, def(&ds, "play.rolls"), Scope::World, "", Some("on"), "session").is_err(), "needs a world id");
    }

    #[test]
    fn gated_and_client_settings_are_not_set_through_the_registry() {
        let c = conn();
        let ds = defs();
        let adult = def(&ds, "content.adult");
        assert!(set(&c, adult, Scope::App, "", Some("on"), "session").is_err());
        assert!(!settings::adult_on(&c));
        assert_eq!(resolve(&c, adult, &Ctx::app()).value, "off");
        settings::set_adult(&c, true, true).unwrap();
        let r = resolve(&c, adult, &Ctx::app());
        assert_eq!((r.value.as_str(), r.source.as_str()), ("on", "app"), "reads the attested value");
        assert!(set(&c, def(&ds, "reading.skin"), Scope::App, "", Some("dark"), "session").is_err());
    }

    #[test]
    fn an_app_setting_keeps_its_old_key() {
        let c = conn();
        let ds = defs();
        let carry_key = crate::agent::CARRY_DEFAULT_KEY;
        settings::set(&c, carry_key, "on").unwrap();
        let r = resolve(&c, def(&ds, "agents.carry_default"), &Ctx::app());
        assert_eq!(r.value, "on", "the value saved before the registry still reads");
        settings::set(&c, "packs.dir", "/tmp/packs").unwrap();
        assert_eq!(resolve(&c, def(&ds, "content.packs_dir"), &Ctx::app()).value, "/tmp/packs");
    }

    #[test]
    fn continue_carries_a_sessions_settings_forward() {
        let c = conn();
        let ds = defs();
        set(&c, def(&ds, "play.rolls"), Scope::Session, "s1", Some("off"), "session").unwrap();
        set(&c, def(&ds, "play.canon"), Scope::Session, "s1", Some("strict"), "preset:x").unwrap();
        set_bundle(&c, "s1", Some("grounded")).unwrap();
        let n = carry(&c, "s1", "s2").unwrap();
        assert_eq!(n, 2);
        // An earlier-build rule row comes along under the new key.
        settings::set(&c, "rule.s1.combat.wounds", "fantasy\tsession").unwrap();
        carry(&c, "s1", "s3").unwrap();
        assert_eq!(settings::get(&c, "set.session.s3.combat.wounds").as_deref(), Some("fantasy\tsession"));
        let ctx = Ctx { session: Some("s2".into()), world: None, bundle: bundle_of(&c, "s2") };
        assert_eq!(resolve(&c, def(&ds, "play.rolls"), &ctx).value, "off");
        assert_eq!(resolve(&c, def(&ds, "play.canon"), &ctx).source, "preset:x", "the source comes along");
        assert_eq!(ctx.bundle.as_deref(), Some("grounded"));
        // The old session is untouched when the new one changes.
        set(&c, def(&ds, "play.rolls"), Scope::Session, "s2", Some("on"), "session").unwrap();
        assert_eq!(resolve(&c, def(&ds, "play.rolls"), &Ctx { session: Some("s1".into()), ..Ctx::default() }).value, "off");
    }

    #[test]
    fn the_turn_plays_by_what_a_level_set_and_nothing_else() {
        let c = conn();
        let ds = defs();
        assert_eq!(turn_options(&c, &ds, "s1"), serde_json::json!({}), "all defaults: the engine's own apply");
        c.execute("INSERT INTO world (id, name, body_json, created_at, updated_at) VALUES ('w1','Ambrel','{}','n','n')", []).unwrap();
        c.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES ('s1','w1',1,'n')", []).unwrap();
        set(&c, def(&ds, "play.thoughts"), Scope::World, "w1", Some("hidden"), "session").unwrap();
        set(&c, def(&ds, "play.rolls"), Scope::App, "", Some("off"), "session").unwrap();
        set(&c, def(&ds, "ctx.tokens"), Scope::Session, "s1", Some("8000"), "session").unwrap();
        let o = turn_options(&c, &ds, "s1");
        assert_eq!(o["thoughts"], "hidden");
        assert_eq!(o["rolls"], false);
        assert_eq!(o["context"]["char_budget"], 32000, "tokens are four characters each");
        assert!(o.get("canon").is_none());
        let o: crate::play::TurnOptions = serde_json::from_value(o).unwrap();
        assert_eq!(o.rolls, Some(false));
        assert!(matches!(o.thoughts, Some(crate::turn::Thoughts::Hidden)));
        assert_eq!(describe(&c, &ds, "s1", "play.thoughts"), "play.thoughts: hidden (from world Ambrel)");
        assert_eq!(describe(&c, &ds, "s1", "play.rolls"), "play.rolls: off (from your default)");
    }

    #[test]
    fn a_profile_round_trips_and_never_carries_gated_or_session_values() {
        let c = conn();
        let ds = defs();
        set(&c, def(&ds, "play.rolls"), Scope::App, "", Some("off"), "session").unwrap();
        set(&c, def(&ds, "ctx.lines"), Scope::App, "", Some("90"), "session").unwrap();
        set(&c, def(&ds, "play.canon"), Scope::Bundle, "grounded", Some("strict"), "session").unwrap();
        set(&c, def(&ds, "play.canon"), Scope::World, "w1", Some("off"), "session").unwrap();
        set(&c, def(&ds, "play.thoughts"), Scope::Session, "s1", Some("hidden"), "session").unwrap();
        settings::set_adult(&c, true, true).unwrap();
        let p = export_profile(&c, &ds, true);
        let json = serde_json::to_string(&p).unwrap();
        assert!(!json.contains("content.adult") && !json.contains("hidden"), "no gated, no session: {json}");
        assert_eq!(p.app.get("play.rolls").map(String::as_str), Some("off"));
        assert_eq!(p.bundles["grounded"]["play.canon"], "strict");
        assert_eq!(p.worlds["w1"]["play.canon"], "off");
        // Into a fresh install.
        let c2 = conn();
        let back: Profile = serde_json::from_str(&json).unwrap();
        let dry = import_profile(&c2, &ds, &back, true).unwrap();
        assert_eq!(dry.applied, 4);
        assert_eq!(resolve(&c2, def(&ds, "play.rolls"), &Ctx::app()).source, "default", "a dry run writes nothing");
        let done = import_profile(&c2, &ds, &back, false).unwrap();
        assert_eq!((done.applied, done.skipped.len()), (4, 0));
        let ctx = Ctx { session: Some("n".into()), world: Some("w1".into()), bundle: Some("grounded".into()) };
        assert_eq!(resolve(&c2, def(&ds, "play.canon"), &ctx).source, "world:w1");
        assert_eq!(resolve(&c2, def(&ds, "ctx.lines"), &ctx).value, "90");
        assert!(!settings::adult_on(&c2), "the opt-in did not travel");
    }

    #[test]
    fn an_import_skips_what_it_must_and_says_why() {
        let c = conn();
        let ds = defs();
        let mut p = Profile { kyma_settings_profile: 1, ..Profile::default() };
        p.app.insert("content.adult".into(), "on".into());
        p.app.insert("play.canon".into(), "brutal".into());
        p.app.insert("nope.nothing".into(), "x".into());
        p.app.insert("play.rolls".into(), "off".into());
        p.client.insert("reading.skin".into(), "dark".into());
        let r = import_profile(&c, &ds, &p, false).unwrap();
        assert_eq!(r.applied, 1);
        assert_eq!(r.skipped.len(), 3);
        assert!(r.skipped.iter().any(|s| s.id == "content.adult" && s.why.contains("never imported")));
        assert_eq!(r.client.get("reading.skin").map(String::as_str), Some("dark"));
        assert!(!settings::adult_on(&c));
        assert!(import_profile(&c, &ds, &Profile::default(), false).is_err(), "version 0 is not a profile");
    }

    #[test]
    fn first_run_needs_a_model_and_a_character_and_never_a_world() {
        let c = conn();
        let f = first_run(&c, false);
        assert!(!f.ready);
        assert_eq!(f.steps.iter().map(|s| (s.id, s.required)).collect::<Vec<_>>(), vec![("model", true), ("character", true), ("world", false)]);
        assert!(!first_run(&c, true).ready, "a model alone is not enough");
        c.execute(
            "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, status, created_at)
             VALUES ('c1','Mara','','','chara_card_v2','{}','json','mara.json',x'00','00','active','now')",
            [],
        )
        .unwrap();
        let f = first_run(&c, true);
        assert!(f.ready, "model + character is enough, no world");
        assert!(f.steps.iter().find(|s| s.id == "world").is_some_and(|s| !s.done));
    }

    #[test]
    fn every_setting_has_one_id_and_a_default_its_kind_accepts() {
        let ds = defs();
        let mut seen = std::collections::HashSet::new();
        for d in &ds {
            assert!(seen.insert(d.id), "duplicate id {}", d.id);
            if !d.default.is_empty() {
                assert!(normalize(d, d.default).is_ok(), "{}'s default is not valid for it", d.id);
            }
            assert!(!d.scopes.is_empty());
        }
    }
}
