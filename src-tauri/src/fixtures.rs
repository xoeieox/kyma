//! Replay fixtures (agentic testing T1): recorded sessions played back with
//! the same model replies. The engine has to send the same requests and end
//! with the same record; any difference is a divergence, never a judgment.
//!
//! A fixture is a folder under `src-tauri/fixtures/`:
//! - `script.yaml`: the cast, the setup and the steps (what the player types,
//!   the fight, the world or monster conversation), with the session id that
//!   seeds every die (`chance`).
//! - `recording.jsonl`: each model call as recorded (`llm::script::Recorded`):
//!   the step that asked, the request's words, the reply.
//! - `golden.json`: the record at the end (messages, bodies, fight, world,
//!   monster), with ids and times taken out.
//!
//! Run them all: `cargo test --no-default-features --lib fixtures::replay -- --nocapture`.
//! After an intended change, `KYMA_REBLESS=<name>|all` writes the new record
//! and requests (the replies stay as recorded); say so in the MANIFEST.
//! Record a fixture with a real model: `KYMA_FIXTURE=<name>
//! KYMA_LIVE_BASE_URL=... cargo test --no-default-features --lib
//! fixtures::record -- --ignored --nocapture`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat;
use crate::combat::fight::{self, MonsterIn};
use crate::commands::chat::QUIET;
use crate::library::LibraryState;
use crate::llm::script::{self, Recorded};
use crate::llm::{LlmConfig, LlmState, Provider};
use crate::mods::FIGHT;
use crate::play::{self, TurnOptions};

/// A table to play at: the cast and the room before the first step.
/// Shared with the agent player's scenarios (`scenarios.rs`).
#[derive(Deserialize, Clone)]
pub(crate) struct Setup {
    /// The pinned session id: the seed of every die.
    pub session: String,
    #[serde(default = "kit")]
    pub user: String,
    /// Canon on (`true`) or off; off by default, as Erah plays a sandbox.
    #[serde(default)]
    pub canon: bool,
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Sit Kyma at the table (a test table, opened on her greeting).
    #[serde(default)]
    pub guide: bool,
    #[serde(default)]
    pub bodies: bool,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub claims: Vec<String>,
}

#[derive(Deserialize)]
struct Script {
    #[serde(flatten)]
    setup: Setup,
    /// Each a one-key map (`send: ...`) or a bare word (`world_seal`).
    steps: Vec<Value>,
}

fn kit() -> String {
    "Kit".into()
}

#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct Card {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub scenario: String,
    /// A lorebook the card carries (`character_book`), as a card file has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<Value>,
    /// Slice 5: the abilities the card carries (`extensions.kyma.powers`: `[{id, rank}]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub powers: Option<Value>,
}

impl Card {
    /// The card as a SillyTavern V2 file.
    fn json(&self) -> String {
        let mut data = json!({"name": self.name, "description": self.description, "personality": "", "scenario": self.scenario});
        if let Some(b) = &self.book {
            data["character_book"] = b.clone();
        }
        if let Some(p) = &self.powers {
            data["extensions"] = json!({"kyma": {"powers": p}});
        }
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data}).to_string()
    }
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    /// A player line, sent as the session screen sends it.
    Send(String),
    /// A claim set by hand in the Bodies tab.
    Claim(String),
    /// Start a fight against these foes, then carry on to the player's turn.
    Fight(Vec<Value>),
    /// The player's move in a fight, then carry on.
    Say(String),
    /// A new world with this name and center, opened by Kyma.
    World { name: String, center: String },
    /// A line to Kyma about the world.
    WorldSay(String),
    /// Accept everything Kyma proposed that waits on the world.
    WorldAccept,
    /// Derive the world's primitives, accept them, then seal it.
    WorldSeal,
    /// A new monster kind, opened by Kyma.
    Monster(String),
    /// A line to Kyma about the monster.
    MonsterSay(String),
    /// Accept every suggestion Kyma made that waits on the monster.
    MonsterAccept,
    /// A new character draft with this line as its description, opened by Kyma (Create's Start).
    Draft(String),
    /// A line to Kyma about the draft.
    DraftSay(String),
    /// Accept every suggestion Kyma made that waits on the draft.
    DraftAccept,
    /// The Age typed at the desk (a number; D-188 asks for one before a character saves).
    DraftAge(String),
    /// Save the draft to the roster; its reading is queued, as in the app.
    DraftSave,
    /// A new item (or `kind: setting`), opened by Kyma.
    Item {
        #[serde(default = "item")]
        kind: String,
        #[serde(default)]
        name: String,
    },
    /// A line to Kyma about the item.
    ItemSay(String),
    /// Accept every suggestion Kyma made that waits on the item.
    ItemAccept,
    /// Fields typed at the desk (`{}` for none), then saved, with a version cut as on leaving it.
    ItemSave(BTreeMap<String, Value>),
    /// A card imported to the roster (not the table); its reading is queued, as in the app.
    Import(Card),
    /// Read every queued reading now (the app's background worker, headless).
    ReadQueue,
    /// Write what the first-run path shows (model, character, world) to the settings log.
    FirstRun,
    /// Play this session in the world the script made (the app's "Play in a world").
    WorldBind,
    /// Set (`value`) or clear (none) a setting at a level, as Settings or the session menu do:
    /// `{level: world, id: play.thoughts, value: hidden}`. Level `session` is this session,
    /// `world` the bound world, `app` your defaults. The result is written to the settings log.
    Setting {
        level: String,
        id: String,
        #[serde(default)]
        value: Option<String>,
    },
    /// Run a bundle in the session (`at: session`) or its bound world (`at: world`), as the Content
    /// screen's Use button does: `{at: session, name: Grounded duel}`. A target already running an
    /// edited bundle is refused unless `discard: true`. The result is written to the settings log.
    Bundle {
        #[serde(default = "at_session")]
        at: String,
        name: String,
        #[serde(default)]
        discard: bool,
        /// The step is meant to be refused: log the refusal and carry on.
        #[serde(default)]
        expect_refused: bool,
    },
    /// Take the bundle off the session or world.
    BundleRemove {
        #[serde(default = "at_session")]
        at: String,
        #[serde(default)]
        discard: bool,
        #[serde(default)]
        expect_refused: bool,
    },
    /// Put a hand-written bundle in the packs folder (a `bundle.json`), as if a friend sent it.
    BundleWrite { manifest: Value },
    /// Edit the session's running bundle like the cartridge view: part pack|asset|mod, op on|off|remove|add|swap.
    BundleEdit {
        part: String,
        name: String,
        op: String,
        #[serde(default)]
        with: Option<String>,
    },
    /// "Save as bundle" on the session's running bundle: a new bundle branched from its parent.
    BundleSave { name: String },
    /// Write what the session's row would show about its bundle to the settings log.
    BundleShow,
    /// Slice 2b: a claim as the cast's reply makes it (`Dessa: pick_up(cup of cider)`): through the
    /// gate, held if the gate would wait on it. Scripted, so the run can reach the chip without
    /// leaning on what a model happens to name.
    CastClaim(String),
    /// Slice 2b: log the "new item?" chips the table shows now.
    NewItemsShow,
    /// Slice 2b: the person accepts a pending item (by label or slug) into My items.
    NewItemAccept { item: String },
    /// Slice 2b: the person leaves a pending item as narration.
    NewItemDecline { item: String },
    /// Slice 2b: "Add small props myself" at the end of a turn, as the app runs it.
    NewItemsAuto,
    /// Slice 3: put a tracker pack in the packs folder (`<name>/manifest.json` for the trackers
    /// mod and `trackers.json` with `data`), as if a friend sent it, and read the folder again.
    TrackerPack { name: String, data: Value },
    /// Slice 3: a tracker claim as the cast's reply makes it (`Ruven Teague: spend(treasury, 40,
    /// why=...)`), through the gate as "npc". The log says whether it landed or why not.
    TrackerClaim(String),
    /// Slice 3: the player's own change, as a click in the trackers strip, through the same gate.
    TrackerPlayer(String),
    /// Slice 3: a claim forced with table authority (the GM's seat), recorded as an override.
    TrackerForce(String),
    /// Slice 3: write the player's strip, the GM's view, the frame lines the model's block now
    /// carries, and every tracker's history to the settings log.
    TrackersShow,
    /// Slice 3: a spot between two turns where the strip is compared with the engine's own fold.
    TrackerMeta,
    /// Slice 5: put a powers pack (and its tracker resources, if `resources` is given) in the packs
    /// folder, as if a friend sent it, and read the folder again.
    PowerPack { name: String, data: Value, #[serde(default)] resources: Option<(String, Value)> },
    /// Slice 5: a use of an ability (or a training, reward, milestone, loss, rest) as the cast's reply makes it.
    PowerClaim(String),
    /// Slice 5: the same, as the player's click on the sheet.
    PowerPlayer(String),
    /// Slice 5: a claim forced with table authority.
    PowerForce(String),
    /// Slice 5: write the sheet, the model's block and the history to the log, and check the tracker spends against the uses.
    PowersShow,
    /// Slice 5: wrap the story: save grown abilities into each character's next version, and say what was written.
    PowerWrap,
    /// Slice 7: this install's Seams account: mint an Ed25519 key on the device under this display name, then
    /// register it with the node. The fingerprint and what the node said go to the log.
    SeamsAccount { name: String },
    /// Slice 7: what the node says it is, the wire it speaks, and how Kyma's pin reads it.
    SeamsNode,
    /// Slice 7: the wrap: this session's digest goes to the node, signed; the answer and the session's provenance line are logged.
    SeamsWrap,
    /// Slice 7: try to deposit an asset with its true kind (`character`, `world`, `bundle`; `who` names a character). Whatever
    /// the node answers is logged word for word, then the asset's provenance line.
    SeamsPublish {
        kind: String,
        #[serde(default)]
        who: String,
    },
    /// Slice 7: the lineage view for an asset: Kyma's chain beside what the node holds, and where they differ.
    SeamsLineage {
        kind: String,
        #[serde(default)]
        who: String,
    },
    /// Slice 7: ask the node before using the session's own deposit for `capability`; the verdict and what Kyma allows are logged.
    SeamsAsk { capability: String },
    /// Slice 7: verify every signature in the node's export with Kyma's own check.
    SeamsVerify,
    /// Slice 7: back the key up, bring the backup into a second install, and log that both sign as the same identity.
    SeamsBackup,
    /// Slice 8: share an asset (`bundle`: the one the session runs; `character` by name; `world`) with its true kind. A work
    /// that was taken is published as a changed version of what was taken. The hook passes, the verdict and whatever the node
    /// answers are logged word for word.
    SeamsShare {
        kind: String,
        #[serde(default)]
        who: String,
    },
    /// Slice 8: this install comes back as an earlier persona's account (the same key, brought in from that run's backup),
    /// so a creator can open their Community tab after others have picked their work up.
    SeamsAccountAgain { persona: String },
    /// Slice 8: the Community tab: what the node holds that others shared, and what became of this install's own.
    CommunityList,
    /// Slice 8: look at one shared work (by name) without taking it: nothing is installed, nothing is announced.
    CommunityView { name: String },
    /// Slice 8: take a copy of someone's shared work (by name). `announce` sends the signed note that it was picked up.
    CommunityTake {
        name: String,
        #[serde(default = "yes")]
        announce: bool,
        /// The step is meant to be stopped or to find nothing: log it and carry on.
        #[serde(default)]
        expect_none: bool,
    },
    /// Slice 8: this install's own shared works: picked up by, changed by.
    CommunityMine,
    /// Slice 8: the three hook points and every pass logged so far.
    CommunityHooks,
    /// Slice 4: state a cast member's age on the card (a new version, as the roster does), so a
    /// portrait can be made: not stated is not adult.
    CardAge { who: String, years: u32 },
    /// Slice 4: set the image backend to the test backend (colour blocks, no model).
    PortraitBackend,
    /// Slice 4: start a portrait session for this cast member (by name; blank: the first). Kyma
    /// drafts the look from the card and ledger and renders the first small batch.
    PortraitMake(String),
    /// Slice 4: the person says what to change, in words. A refusal is logged with its reason.
    PortraitSay(String),
    /// Slice 4: pick the Nth picture (from 1) of this round and vary it.
    PortraitVary(usize),
    /// Slice 4: step back to an earlier round.
    PortraitBack(u32),
    /// Slice 4: accept the Nth picture (from 1, default 1) of a round (default: the current one).
    PortraitAccept {
        #[serde(default)]
        round: Option<u32>,
        #[serde(default)]
        pick: Option<usize>,
    },
    /// Slice 4: the cast member's appearance changes on the card (a new version): `detail` is a
    /// detail id (build, hair ...), `value` its new answer.
    LookChange { detail: String, value: String },
    /// Slice 4: write the session's rounds, the portrait's state and what the seam logged.
    PortraitShow,
}

fn yes() -> bool {
    true
}

fn at_session() -> String {
    "session".into()
}

fn item() -> String {
    "item".into()
}

impl Step {
    pub fn parse(v: &Value) -> Result<Step, String> {
        serde_json::from_value(v.clone()).map_err(|e| format!("A step in the script ({v}): {e}"))
    }
}

/// What a run leaves behind, for the fixture's comparison.
struct Run {
    snapshot: Value,
    asked: Vec<Recorded>,
}

/// A test lane for `seat` (`CHAT`, `UTILITY`, `PLAYER`, `JUDGE`). Its reply
/// budget comes from `KYMA_LLM_<SEAT>_MAX_TOKENS`, then `KYMA_LLM_MAX_TOKENS`,
/// as in the app (tests never read `.env`, so set them in the shell), else
/// the app's default, which leaves a reasoning model room to think.
pub(crate) fn lane(base_url: &str, model: &str, seat: &str) -> LlmConfig {
    let budget = |v: String| std::env::var(v).ok().and_then(|n| n.trim().parse::<u32>().ok()).filter(|n| *n > 0);
    LlmConfig {
        api_key: String::new(),
        model: model.into(),
        max_tokens: budget(format!("KYMA_LLM_{seat}_MAX_TOKENS")).or_else(|| budget("KYMA_LLM_MAX_TOKENS".into())).unwrap_or(crate::llm::config::DEFAULT_MAX_TOKENS),
        context_window: budget(format!("KYMA_LLM_{seat}_CONTEXT_WINDOW")).or_else(|| budget("KYMA_LLM_CONTEXT_WINDOW".into())),
        provider: Provider::OpenaiCompatible,
        base_url: base_url.into(),
        connect_timeout_secs: 10,
        request_timeout_secs: 300,
        setup_id: None,
        setup_name: None,
        keep_reasoning: false,
        thinking_off: false,
        auth: crate::llm::config::AuthScheme::default(),
        extra_headers: Vec::new(),
    }
}

/// A session being played headless, step by step, as the screens drive it.
pub(crate) struct Table<'a> {
    pub lib: LibraryState,
    pub sid: String,
    pub user: String,
    bodies: bool,
    llm: &'a LlmState,
    world: Option<String>,
    monster: Option<String>,
    draft: Option<String>,
    item: Option<String>,
    /// A step changed the roster (a saved draft or item, an import), so the record shows it.
    roster: bool,
    /// Whether the scenario keeps canon (off: the turns record none, whatever the settings say).
    canon_on: bool,
    /// What settings steps did, and what each turn then played by, in the words the app shows.
    pub settings_log: Mutex<Vec<String>>,
    last_turn_opts: Mutex<String>,
    /// Slice 4: the render plugin's own folder, a portrait session in progress, and the card it is for.
    render: crate::commands::render::RenderState,
    portrait: Option<String>,
    portrait_card: Option<String>,
    /// Slice 7: this run's Seams data folder (its own identity and ledger: one persona, one install).
    seams: crate::commands::seams::SeamsState,
    /// Slice 6: a reply's reading put off until the reply was shown. The scenario runs it
    /// beside the player's next line, as the app runs it beside the player's typing.
    later: Mutex<Option<play::Later>>,
}

impl<'a> Table<'a> {
    /// Run the reading the last turn put off, if any. Free when there is none.
    pub async fn run_later(&self) {
        let l = self.later.lock().unwrap().take();
        if let Some(l) = l {
            l.run(&QUIET, &self.lib, self.llm).await;
        }
    }

    /// A fresh library in memory with the setup's cast, room and claims.
    pub fn open(s: &Setup, llm: &'a LlmState) -> Result<Table<'a>, String> {
        let conn = rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?;
        crate::schemas::migrate(&conn)?;
        let mut ids = Vec::new();
        for c in &s.cards {
            let card = c.json();
            let parsed = crate::library::parse_card(card.clone(), "json", format!("{}.json", c.name), card.into_bytes(), None)?;
            ids.push(crate::library::import_parsed(&conn, vec![parsed], None)?.added[0].id.clone());
        }
        let guide = if s.guide { Some(crate::assistant::ensure(&conn)?) } else { None };
        let sid = s.session.clone();
        if !ids.is_empty() || guide.is_some() {
            let cast: Vec<String> = ids.iter().cloned().chain(guide.clone()).collect();
            chat::create_session_as(&conn, &sid, &cast, None, &s.user)?;
            if let Some(g) = &guide {
                chat::append(&conn, &sid, "guide", Some(g), "Welcome to the test table.")?;
            }
            if s.bodies {
                crate::body::track(&conn, &sid, true)?;
            }
            for a in &s.anchors {
                crate::commands::body::body_anchor_in(&conn, &sid, a)?;
            }
            for c in &s.claims {
                crate::commands::body::do_claim(&conn, &sid, c, false)?;
            }
        }
        Ok(Table {
            lib: LibraryState { db: Mutex::new(conn) },
            sid,
            user: s.user.clone(),
            bodies: s.bodies,
            llm,
            world: None,
            monster: None,
            draft: None,
            item: None,
            roster: false,
            canon_on: s.canon,
            settings_log: Default::default(),
            last_turn_opts: Default::default(),
            render: crate::commands::render::RenderState { dir: std::env::temp_dir().join(format!("kyma-run-render-{}-{}", s.session, std::process::id())) },
            portrait: None,
            portrait_card: None,
            seams: crate::commands::seams::SeamsState { dir: std::env::temp_dir().join(format!("kyma-run-seams-{}-{}", s.session, std::process::id())) },
            later: Default::default(),
        })
    }

    /// The options a turn plays by: what the registry says for this session (levels that set
    /// something), with the scenario's own switch for canon on top. When they change from the
    /// last turn, the change is logged.
    fn turn_opts(&self) -> TurnOptions {
        let (json, line) = {
            let conn = self.lib.db.lock().unwrap();
            let defs = crate::registry::all_defs(&crate::mods::rule_defs());
            let json = crate::registry::turn_options(&conn, &defs, &self.sid);
            let ids = ["play.who_speaks", "play.rolls", "play.canon", "play.thoughts", "play.read_turns", "ctx.lines", "ctx.tokens", "ctx.compaction"];
            let line = ids.iter().map(|i| crate::registry::describe(&conn, &defs, &self.sid, i)).filter(|l| !l.contains("(from default)")).collect::<Vec<_>>().join("; ");
            (json, line)
        };
        if line != *self.last_turn_opts.lock().unwrap() {
            if !line.is_empty() {
                self.settings_log.lock().unwrap().push(format!("turn plays by: {line}"));
                println!("  settings: turn plays by: {line}");
            }
            *self.last_turn_opts.lock().unwrap() = line;
        }
        let mut o: TurnOptions = serde_json::from_value(json).unwrap_or_default();
        if !self.canon_on {
            o.canon = Some(crate::canon::Control::Off);
        }
        o
    }

    /// Whether a fight waits on the player's move.
    pub fn in_fight(&self) -> bool {
        let conn = self.lib.db.lock().unwrap();
        fight::view_of(&conn, &self.sid).ok().and_then(|v| v.phase).is_some_and(|p| p == "choose")
    }

    /// As the fight screen's carryOn: declare and resolve until the player
    /// must choose, then voice the round once if one closed.
    async fn carry_on(&self) -> Result<(), String> {
        let opts = self.turn_opts();
        let (lib, sid, llm) = (&self.lib, &self.sid, self.llm);
        let mut voice = false;
        for _ in 0..12 {
            let phase = {
                let conn = lib.db.lock().unwrap();
                fight::view_of(&conn, sid)?.phase
            };
            match phase.as_deref() {
                Some("declare") => {
                    fight::declare_round(sid.clone(), lib, llm, FIGHT).await?;
                }
                Some("resolve") => voice |= fight::resolve(sid.clone(), lib, FIGHT)?.voice,
                _ => break,
            }
        }
        if voice {
            play::send(&QUIET, sid, "", None, &opts, None, lib, llm).await?;
        }
        Ok(())
    }

    /// Play one step.
    pub async fn step(&mut self, step: &Step) -> Result<(), String> {
        self.run_later().await;
        let opts = self.turn_opts();
        let (lib, sid, llm) = (&self.lib, &self.sid, self.llm);
        match step {
            Step::Send(line) => {
                if opts.reply_after() {
                    let (_, l) = play::send_later(&QUIET, sid, line, None, &opts, None, lib, llm).await?;
                    *self.later.lock().unwrap() = l;
                } else {
                    play::send(&QUIET, sid, line, None, &opts, None, lib, llm).await?;
                }
            }
            Step::Claim(c) => {
                let conn = lib.db.lock().unwrap();
                crate::commands::body::do_claim(&conn, sid, c, false)?;
            }
            Step::Fight(foes) => {
                let foes: Vec<MonsterIn> = serde_json::from_value(Value::Array(foes.clone())).map_err(|e| format!("A foe in the script: {e}"))?;
                fight::start(sid.clone(), foes, None, lib, FIGHT)?;
                self.carry_on().await?;
            }
            Step::Say(line) => {
                if fight::say(sid.clone(), line.clone(), None, None, lib, llm, FIGHT).await?.acted {
                    self.carry_on().await?;
                }
            }
            Step::World { name, center } => {
                let conn = lib.db.lock().unwrap();
                let w = crate::world::new_world(&conn, name, center)?;
                let (line, next) = crate::world_assist::opening(&w, false);
                crate::world_assist::append(&conn, &w.id, "kyma", &line, &[], &next)?;
                self.world = Some(w.id);
            }
            Step::WorldSay(line) => {
                let id = self.world.clone().ok_or("No world yet.")?;
                crate::commands::create::world_assist_send_in(id, line.clone(), None, lib, llm).await?;
            }
            Step::WorldAccept => {
                let id = self.world.clone().ok_or("No world yet.")?;
                let conn = lib.db.lock().unwrap();
                accept_waiting(&conn, &id)?;
            }
            Step::WorldSeal => {
                let id = self.world.clone().ok_or("No world yet.")?;
                crate::commands::create::world_derive_in(id.clone(), lib, llm).await?;
                let conn = lib.db.lock().unwrap();
                accept_waiting(&conn, &id)?;
                crate::world::seal(&conn, &id)?;
            }
            Step::Monster(name) => {
                let conn = lib.db.lock().unwrap();
                let k = crate::kinds::save(&conn, &crate::kinds::Kind { name: name.clone(), saved: true, ..Default::default() })?;
                crate::kind_assist::append(&conn, &k.id, "kyma", &crate::kind_assist::opening(&k), &[], &[])?;
                self.monster = Some(k.id);
            }
            Step::MonsterSay(line) => {
                let id = self.monster.clone().ok_or("No monster yet.")?;
                crate::commands::kinds::kind_assist_send_in(id, line.clone(), None, lib, llm).await?;
            }
            Step::MonsterAccept => {
                let id = self.monster.clone().ok_or("No monster yet.")?;
                let conn = lib.db.lock().unwrap();
                for p in waiting(&crate::kind_assist::view(&conn, &id)?.turns) {
                    crate::kind_assist::resolve(&conn, &id, &p, true, None)?;
                }
            }
            Step::Draft(line) => {
                let conn = lib.db.lock().unwrap();
                let d = crate::create::new_draft(&conn, line)?;
                crate::assist::append(&conn, &d.id, "kyma", &crate::assist::opening(&d), &[])?;
                self.draft = Some(d.id);
            }
            Step::DraftSay(line) => {
                let id = self.draft.clone().ok_or("No draft yet.")?;
                crate::commands::create::create_assist_send_in(id, line.clone(), None, lib, llm).await?;
            }
            Step::DraftAccept => {
                let id = self.draft.clone().ok_or("No draft yet.")?;
                let conn = lib.db.lock().unwrap();
                for p in waiting(&crate::assist::view(&conn, &id)?.turns) {
                    crate::assist::resolve(&conn, &id, &p, true, None)?;
                }
            }
            Step::DraftAge(age) => {
                let id = self.draft.clone().ok_or("No draft yet.")?;
                let conn = lib.db.lock().unwrap();
                let mut d = crate::create::get_draft(&conn, &id)?;
                d.fields.details.retain(|x| x.id != crate::engine::fields::AGE);
                d.fields.details.push(crate::engine::fields::Detail { id: crate::engine::fields::AGE.into(), label: "Age".into(), value: age.clone(), ..Default::default() });
                d.provenance.insert("details".into(), "authored".into());
                crate::create::update_draft(&conn, &id, &d.fields, &d.provenance)?;
            }
            Step::DraftSave => {
                let id = self.draft.clone().ok_or("No draft yet.")?;
                let conn = lib.db.lock().unwrap();
                let saved = crate::create::save_draft(&conn, &id)?;
                crate::reading_queue::enqueue_unread(&conn, &[saved.id])?;
                self.roster = true;
            }
            Step::Item { kind, name } => {
                let conn = lib.db.lock().unwrap();
                let t = crate::things::new_thing(&conn, kind, name)?;
                crate::thing_assist::append(&conn, &t.id, "kyma", &crate::thing_assist::opening(&t), &[], &[])?;
                self.item = Some(t.id);
            }
            Step::ItemSay(line) => {
                let id = self.item.clone().ok_or("No item yet.")?;
                crate::commands::create::thing_assist_send_in(id, line.clone(), None, lib, llm).await?;
            }
            Step::ItemAccept => {
                let id = self.item.clone().ok_or("No item yet.")?;
                let conn = lib.db.lock().unwrap();
                for p in waiting(&crate::thing_assist::view(&conn, &id)?.turns) {
                    crate::thing_assist::resolve(&conn, &id, &p, true, None)?;
                }
            }
            Step::ItemSave(fields) => {
                let id = self.item.clone().ok_or("No item yet.")?;
                let conn = lib.db.lock().unwrap();
                let mut t = crate::things::get(&conn, &id)?;
                t.fields.extend(fields.clone());
                crate::things::save(&conn, t)?;
                crate::things::snapshot(&conn, &id)?;
                self.roster = true;
            }
            Step::Import(card) => {
                let conn = lib.db.lock().unwrap();
                let text = card.json();
                let parsed = crate::library::parse_card(text.clone(), "json", format!("{}.json", card.name), text.into_bytes(), None)?;
                let ids: Vec<String> = crate::library::import_parsed(&conn, vec![parsed], None)?.added.into_iter().map(|n| n.id).collect();
                crate::reading_queue::enqueue_unread(&conn, &ids)?;
                self.roster = true;
            }
            Step::ReadQueue => {
                crate::reading_queue::drain(lib, llm).await?;
            }
            Step::FirstRun => {
                let conn = lib.db.lock().unwrap();
                let model = llm.config.lock().unwrap().is_some();
                let f = crate::registry::first_run(&conn, model);
                let line = format!(
                    "first run: {}; {}",
                    f.steps.iter().map(|s| format!("{} {}{}", s.label, if s.done { "done" } else { "not yet" }, if s.required { "" } else { " (optional)" })).collect::<Vec<_>>().join(", "),
                    if f.ready { "ready to start" } else { "not ready" }
                );
                println!("  settings: {line}");
                self.settings_log.lock().unwrap().push(line);
            }
            Step::WorldBind => {
                let id = self.world.clone().ok_or("No world yet.")?;
                let conn = lib.db.lock().unwrap();
                let b = crate::world::bind(&conn, sid, Some(&id))?.ok_or("The world did not bind.")?;
                self.settings_log.lock().unwrap().push(format!("session now plays in the world {} (version {})", b.name, b.version_seq));
            }
            Step::Setting { level, id: sid_, value } => {
                let conn = lib.db.lock().unwrap();
                let defs = crate::registry::all_defs(&crate::mods::rule_defs());
                let def = crate::registry::find(&defs, sid_)?;
                let scope = crate::registry::Scope::parse(level)?;
                let scope_id = match scope {
                    crate::registry::Scope::App => String::new(),
                    crate::registry::Scope::Session => sid.clone(),
                    crate::registry::Scope::World => crate::registry::Ctx::of_session(&conn, sid).world.ok_or("This session is in no world: bind one first.")?,
                    crate::registry::Scope::Bundle => crate::registry::Ctx::of_session(&conn, sid).bundle.ok_or("This session has no bundle.")?,
                };
                crate::registry::set(&conn, def, scope, &scope_id, value.as_deref(), "session")?;
                let line = format!("{} {} at the {level} level -> {}", if value.is_some() { "set" } else { "cleared" }, sid_, crate::registry::describe(&conn, &defs, sid, sid_));
                println!("  settings: {line}");
                self.settings_log.lock().unwrap().push(line);
            }
            Step::BundleWrite { manifest } => {
                let m: crate::bundles::Manifest = serde_json::from_value(manifest.clone()).map_err(|e| format!("The bundle in the script: {e}"))?;
                let (dir, _) = self.bundle_dirs();
                let at = dir.join(crate::bundles::slug(&m.name));
                std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
                std::fs::write(at.join(crate::bundles::FILE), m.to_text()).map_err(|e| e.to_string())?;
                self.bundle_log(format!("{} {} is in the packs folder", m.name, m.version));
            }
            Step::Bundle { at, name, discard, expect_refused } => {
                let conn = lib.db.lock().unwrap();
                let (dir, report) = self.bundle_dirs();
                let target = self.bundle_target(&conn, at, sid)?;
                let a = match crate::content::apply_to(&conn, &dir, &report, &target, name, *discard) {
                    Err(e) if *expect_refused => {
                        self.bundle_log(format!("refused: {e}"));
                        return Ok(());
                    }
                    r => r?,
                };
                self.bundle_log(format!("{} (needs switching on: {}; broken: {})", a.line, a.health.needs_on.join(", "), a.health.problems.iter().filter(|p| !matches!(p.kind, "note" | "off")).map(|p| format!("{} ({})", p.part, p.why)).collect::<Vec<_>>().join("; ")));
            }
            Step::BundleRemove { at, discard, expect_refused } => {
                let conn = lib.db.lock().unwrap();
                let target = self.bundle_target(&conn, at, sid)?;
                let name = match crate::content::remove_from(&conn, &target, *discard) {
                    Err(e) if *expect_refused => {
                        self.bundle_log(format!("refused: {e}"));
                        return Ok(());
                    }
                    r => r?,
                };
                self.bundle_log(format!("{at} no longer runs {name}"));
            }
            Step::BundleEdit { part, name, op, with } => {
                let conn = lib.db.lock().unwrap();
                let copy = crate::registry::Ctx::of_session(&conn, sid).bundle.ok_or("This session runs no bundle.")?;
                use crate::bundles as b;
                let done = match (part.as_str(), op.as_str()) {
                    ("pack", "on") => b::set_on(&conn, &copy, b::Part::Pack(name), true),
                    ("pack", "off") => b::set_on(&conn, &copy, b::Part::Pack(name), false),
                    ("pack", "remove") => b::remove(&conn, &copy, b::Part::Pack(name)),
                    ("pack", "add") => b::add_pack(&conn, &copy, name, ""),
                    ("pack", "swap") => b::swap_pack(&conn, &copy, name, with.as_deref().ok_or("Swap it for which pack?")?, ""),
                    ("mod", "add") => b::need_mod(&conn, &copy, name, true),
                    ("mod", "remove") => b::need_mod(&conn, &copy, name, false),
                    ("asset", "on") => b::set_on(&conn, &copy, b::Part::Asset(name), true),
                    ("asset", "off") => b::set_on(&conn, &copy, b::Part::Asset(name), false),
                    ("asset", "remove") => b::remove(&conn, &copy, b::Part::Asset(name)),
                    (p, o) => Err(format!("You can't {o} a {p} here.")),
                }?;
                self.bundle_log(format!("edited the bundle: {op} {part} {name}; it is now {}", if b::changed(&conn, &done) { "edited" } else { "as applied" }));
            }
            Step::BundleSave { name } => {
                let conn = lib.db.lock().unwrap();
                let (dir, _) = self.bundle_dirs();
                let copy = crate::registry::Ctx::of_session(&conn, sid).bundle.ok_or("This session runs no bundle.")?;
                let (_, m, _) = crate::bundles::save_as(&conn, &copy, name, &dir)?;
                self.bundle_log(format!("saved a new bundle: {}", crate::bundles::lineage(&m)));
            }
            Step::CastClaim(text) => {
                let conn = lib.db.lock().unwrap();
                let at = crate::body::last_line(&conn, sid);
                let claim = crate::body::claims::parse_line(text).ok_or_else(|| format!("not a claim: {text}"))?;
                let pass = crate::body::commit(&conn, sid, "npc", at.as_deref(), None, &[claim], true)?;
                self.item_log(format!("cast claim {text}: {}", match pass.refused.first() { Some((_, r)) => format!("held or refused ({})", r.reason), None => "landed".into() }));
            }
            Step::NewItemsShow => {
                let conn = lib.db.lock().unwrap();
                let v = crate::commands::body::view_of(&conn, sid)?;
                if v.new_items.is_empty() {
                    self.item_log("no new item? chip".into());
                }
                for p in &v.new_items {
                    self.item_log(format!("new item? chip: {} ({} held claim(s); guess: {}, {} kg)", p.label, p.claims.len(), p.guess.basis, p.guess.kg));
                }
                for n in &v.item_notes {
                    self.item_log(format!("{} is {}", n.label, if n.state == "added" { "in My items" } else { "not tracked" }));
                }
                for b in &v.bodies {
                    self.item_log(format!("{} holds: {}", b.name, if b.held.is_empty() { "nothing".into() } else { b.held.iter().map(|h| h.label.clone()).collect::<Vec<_>>().join(", ") }));
                }
            }
            Step::NewItemAccept { item } | Step::NewItemDecline { item } => {
                let conn = lib.db.lock().unwrap();
                let slug = crate::body::pack::slugify(item);
                let accept = matches!(step, Step::NewItemAccept { .. });
                let app_data = std::env::temp_dir().join(format!("kyma-run-items-{}-{}", self.sid, std::process::id()));
                if accept {
                    let landed = crate::commands::body::item_accept_in(&conn, &app_data, sid, &slug)?;
                    self.item_log(format!("accepted {item}: {} held claim(s) landed", landed.len()));
                } else {
                    crate::commands::body::item_decline_in(&conn, sid, &slug)?;
                    self.item_log(format!("declined {item}: stays narration"));
                }
            }
            Step::NewItemsAuto => {
                let conn = lib.db.lock().unwrap();
                let app_data = std::env::temp_dir().join(format!("kyma-run-items-{}-{}", self.sid, std::process::id()));
                let added = crate::commands::body::auto_items(&conn, &app_data, sid)?;
                self.item_log(format!("auto-added: {}", if added.is_empty() { "nothing".into() } else { added.join(", ") }));
            }
            Step::TrackerPack { name, data } => {
                let (dir, _) = self.bundle_dirs();
                let at = dir.join(crate::bundles::slug(name));
                std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
                std::fs::write(at.join("manifest.json"), serde_json::json!({"id": name, "version": "1", "for": "trackers"}).to_string()).map_err(|e| e.to_string())?;
                std::fs::write(at.join("trackers.json"), serde_json::to_string_pretty(data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                let (_, report) = self.bundle_dirs();
                self.tracker_log(format!("pack {name} is in the packs folder ({})", report.packs.iter().find(|p| &p.name == name).map(|p| p.state.clone()).unwrap_or_else(|| "not found".into())));
                for e in report.errors.iter().filter(|e| e.contains(name.as_str())) {
                    self.tracker_log(format!("pack problem: {e}"));
                }
            }
            Step::TrackerClaim(text) | Step::TrackerPlayer(text) => {
                let conn = lib.db.lock().unwrap();
                let at = crate::trackers::last_line(&conn, sid);
                let claim = crate::claims::parse_line(text).ok_or_else(|| format!("not a claim: {text}"))?;
                let player = matches!(step, Step::TrackerPlayer(_));
                let (source, speaker) = if player { ("pc", crate::gate::PLAYER.to_string()) } else { ("npc", "scripted-cast".to_string()) };
                let pass = crate::gate::commit(crate::mods::ALL, &conn, sid, source, at.as_deref(), Some(&speaker), &[claim], !player)?;
                let r = match pass.refused.first() {
                    Some((_, r)) => format!("refused ({}): {}", r.reason, r.say),
                    None => "done".into(),
                };
                self.tracker_log(format!("{} {text}: {r}", if player { "player" } else { "cast" }));
            }
            Step::TrackerForce(text) => {
                let conn = lib.db.lock().unwrap();
                let at = crate::trackers::last_line(&conn, sid);
                let claim = crate::claims::parse_line(text).ok_or_else(|| format!("not a claim: {text}"))?;
                let seat = crate::gate::Seat { id: "gm".into(), name: "the GM".into(), table_authority: true };
                match crate::gate::force(crate::mods::ALL, &conn, sid, at.as_deref(), &seat, &claim) {
                    Ok(was) => self.tracker_log(format!("forced {text}{}", was.map(|r| format!(" (the gate had refused it: {})", r.reason)).unwrap_or_default())),
                    Err(e) => self.tracker_log(format!("force {text} not possible: {e}")),
                }
            }
            Step::TrackersShow | Step::TrackerMeta => {
                let conn = lib.db.lock().unwrap();
                let v = crate::trackers::view::view_of(&conn, sid)?;
                if !v.on {
                    self.tracker_log("no trackers in play".into());
                    return Ok(());
                }
                let strip: Vec<String> = v.strip().iter().map(|r| crate::trackers::view::line(r)).collect();
                self.tracker_log(format!("strip: {}", strip.join(" | ")));
                let gm: Vec<String> = v.rows.iter().filter(|r| r.shown != crate::trackers::types::Shown::Player).map(|r| format!("{} [{}]", crate::trackers::view::line(r), if r.shown == crate::trackers::types::Shown::Gm { "GM only" } else { "hidden" })).collect();
                if !gm.is_empty() {
                    self.tracker_log(format!("GM view also: {}", gm.join(" | ")));
                }
                // The screen against the engine's own fold of the log, row by row.
                let reg = crate::trackers::types::loaded();
                let st = crate::trackers::state::state_of(&conn, sid)?;
                let wrong: Vec<String> = v
                    .rows
                    .iter()
                    .filter(|r| reg.get(&r.id).is_none_or(|t| st.value(&reg, t, &r.owner) != r.value))
                    .map(|r| format!("{} shows {} but the engine holds something else", r.id, r.value))
                    .collect();
                self.tracker_log(if wrong.is_empty() { format!("strip matches engine state ({} trackers)", v.rows.len()) } else { format!("strip DIFFERS from engine state: {}", wrong.join("; ")) });
                if matches!(step, Step::TrackersShow) {
                    let hist = chat::messages(&conn, sid)?;
                    let cast = chat::get_session(&conn, sid)?.cast;
                    if let Some(c) = cast.first() {
                        let block = crate::gate::state_blocks(crate::mods::ALL, &conn, sid, &c.id, &c.name, &hist);
                        let frames = block.lines().find(|l| l.starts_with("Just happened")).map(|l| l.trim_start_matches("Just happened (work it into the scene, in your own words): ").to_string());
                        self.tracker_log(format!("frame lines in the model's block: {}", frames.unwrap_or_else(|| "none".into())));
                        self.tracker_log(format!("the model's block {} the trackers' teaching", if block.contains("TRACKERS:") && block.contains("<ACTIONS>") { "carries" } else { "lacks" }));
                    }
                    for r in &v.rows {
                        for h in r.history.iter().rev() {
                            self.tracker_log(format!("history {}{}: turn {} | {} | {}{}", r.label, if r.who.is_empty() { String::new() } else { format!(" ({})", r.who) }, h.turn, h.by, h.text, if h.why.is_empty() { String::new() } else { format!(" | {}", h.why) }));
                        }
                    }
                }
            }
            Step::PowerPack { name, data, resources } => {
                let (dir, _) = self.bundle_dirs();
                if let Some((rname, rdata)) = resources {
                    let at = dir.join(crate::bundles::slug(rname));
                    std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
                    std::fs::write(at.join("manifest.json"), serde_json::json!({"id": rname, "version": "1", "for": "trackers"}).to_string()).map_err(|e| e.to_string())?;
                    std::fs::write(at.join("trackers.json"), serde_json::to_string_pretty(rdata).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                }
                let at = dir.join(crate::bundles::slug(name));
                std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
                std::fs::write(at.join("manifest.json"), serde_json::json!({"id": name, "version": "1", "for": "powers"}).to_string()).map_err(|e| e.to_string())?;
                std::fs::write(at.join("powers.json"), serde_json::to_string_pretty(data).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                let (_, report) = self.bundle_dirs();
                self.power_log(format!("pack {name} is in the packs folder ({})", report.packs.iter().find(|p| &p.name == name).map(|p| p.state.clone()).unwrap_or_else(|| "not found".into())));
                for e in report.errors.iter() {
                    self.power_log(format!("pack problem: {e}"));
                }
            }
            Step::PowerClaim(text) | Step::PowerPlayer(text) => {
                let conn = lib.db.lock().unwrap();
                let at = crate::trackers::last_line(&conn, sid);
                let claim = crate::claims::parse_line(text).ok_or_else(|| format!("not a claim: {text}"))?;
                let player = matches!(step, Step::PowerPlayer(_));
                let (source, speaker) = if player { ("pc", crate::gate::PLAYER.to_string()) } else { ("npc", "scripted-cast".to_string()) };
                let pass = crate::gate::commit(crate::mods::ALL, &conn, sid, source, at.as_deref(), Some(&speaker), &[claim], !player)?;
                // The claim's own refusal, apart from a refusal of an effect it handed on to another mod.
                let verb = format!("{}(", text.split(':').nth(1).unwrap_or("").trim().split('(').next().unwrap_or(""));
                let own = pass.refused.iter().find(|(c, _)| c.contains(&verb) && !c.contains("lower(") && !c.contains("raise(") && !c.contains("spend("));
                let r = match (own, pass.refused.first()) {
                    (Some((_, r)), _) => format!("refused ({}): {}", r.reason, r.say),
                    (None, Some((c, r))) => format!("done; its effect {c} was turned back ({}): {}", r.reason, r.say),
                    (None, None) => "done".into(),
                };
                self.power_log(format!("{} {text}: {r}", if player { "player" } else { "cast" }));
            }
            Step::PowerForce(text) => {
                let conn = lib.db.lock().unwrap();
                let at = crate::trackers::last_line(&conn, sid);
                let claim = crate::claims::parse_line(text).ok_or_else(|| format!("not a claim: {text}"))?;
                let seat = crate::gate::Seat { id: "gm".into(), name: "the GM".into(), table_authority: true };
                match crate::gate::force(crate::mods::ALL, &conn, sid, at.as_deref(), &seat, &claim) {
                    Ok(was) => self.power_log(format!("forced {text}{}", was.map(|r| format!(" (the gate had refused it: {})", r.reason)).unwrap_or_default())),
                    Err(e) => self.power_log(format!("force {text} not possible: {e}")),
                }
            }
            Step::PowersShow => {
                let conn = lib.db.lock().unwrap();
                let v = crate::powers::view::view_of(&conn, sid)?;
                if !v.on {
                    self.power_log("no powers in play".into());
                    return Ok(());
                }
                for p in &v.people {
                    let row: Vec<String> = p
                        .abilities
                        .iter()
                        .map(|a| {
                            let mut t = format!("{}{}{}", a.label, if a.rank_text.is_empty() { String::new() } else { format!(" [{}]", a.rank_text) }, if a.grew { " *grew this session*" } else { "" });
                            if let Some(l) = a.left {
                                t.push_str(&format!(" ({l} left)"));
                            }
                            if !a.usable {
                                t.push_str(&format!(" (not now: {})", a.why_not));
                            }
                            t
                        })
                        .collect();
                    self.power_log(format!("sheet {}: {}", p.name, row.join(" | ")));
                    if !p.lost.is_empty() {
                        self.power_log(format!("sheet {} lost: {}", p.name, p.lost.join(", ")));
                    }
                }
                for h in v.history.iter().rev() {
                    self.power_log(format!("history turn {} [{}]: {}{}", h.turn, h.kind, h.text, if h.why.is_empty() { String::new() } else { format!(" | {}", h.why) }));
                }
                let hist = chat::messages(&conn, sid)?;
                let cast = chat::get_session(&conn, sid)?.cast;
                if let Some(c) = cast.first() {
                    let block = crate::gate::state_blocks(crate::mods::ALL, &conn, sid, &c.id, &c.name, &hist);
                    self.power_log(format!("the model's block {} the powers' teaching", if block.contains("POWERS:") && block.contains("<ACTIONS>") { "carries" } else { "lacks" }));
                }
                // Tracker spends against the uses: every cost a use paid is one move by the rules in the trackers' log.
                let st = crate::powers::state_of(&conn, sid)?;
                let paid: usize = st.log.iter().map(|l| match &l.event { crate::powers::state::Event::Use { spent, .. } => spent.len(), _ => 0 }).sum();
                let moves = crate::trackers::state::state_of(&conn, sid)?.log.iter().filter(|l| matches!(&l.event, crate::trackers::state::Event::Move { by, .. } if by == "rules")).count();
                self.power_log(if paid == moves { format!("tracker spends match the uses ({paid} costs paid, {moves} rule moves in the trackers' log)") } else { format!("tracker spends DIFFER from the uses: {paid} costs paid but {moves} rule moves") });
                let pending = crate::app::powers::pending(&conn, sid);
                self.power_log(if pending.is_empty() { "nothing waits to be saved to a card".into() } else { format!("waiting to be saved at the wrap: {}", pending.join(", ")) });
            }
            Step::PowerWrap => {
                let conn = lib.db.lock().unwrap();
                let r = crate::app::powers::wrap(&conn, sid)?;
                if r.saved.is_empty() && r.unsaved.is_empty() {
                    self.power_log("wrap: nothing to save".into());
                }
                for w in &r.saved {
                    self.power_log(format!("wrap: {} has a next version ({}): {}", w.name, &w.to[..8.min(w.to.len())], w.changes.join("; ")));
                    let held = crate::app::powers::held_of(&conn, &w.to)?;
                    let line: Vec<String> = held.iter().map(|h| format!("{}={}", h.id, h.rank)).collect();
                    self.power_log(format!("wrap: the new card of {} carries {}", w.name, line.join(", ")));
                    let old = crate::app::powers::held_of(&conn, &w.from)?;
                    let line: Vec<String> = old.iter().map(|h| format!("{}={}", h.id, h.rank)).collect();
                    self.power_log(format!("wrap: the published card of {} still carries {}", w.name, line.join(", ")));
                }
                for n in &r.unsaved {
                    self.power_log(format!("wrap: {n} has no card, so their growth stays in this story"));
                }
            }
            Step::SeamsAccount { name } => {
                let conn = lib.db.lock().unwrap();
                let who = crate::commands::seams::mint_in(&self.seams, name).map_err(|e| e.words)?;
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::metadata(&who.key_file).map(|m| format!("{:o}", m.permissions().mode() & 0o777)).unwrap_or_default()
                };
                #[cfg(not(unix))]
                let mode = String::from("n/a");
                self.seams_log(format!("account {} fingerprint {} (private key file mode {mode}; the key is not in anything sent)", who.display_name, who.fingerprint));
                let url = crate::commands::seams::node_url(&conn);
                drop(conn);
                match crate::commands::seams::register_in(&self.seams, &url) {
                    Ok(o) if o.status == crate::plugins::seams::Status::Deposited => self.seams_log(format!("registered with the node: {}, receipt {}", if o.creator_verified == Some(true) { "verified" } else { "not verified" }, o.receipt.unwrap_or_default())),
                    Ok(o) => self.seams_log(format!("registration refused: {} — {}", o.code, o.words)),
                    Err(e) => self.seams_log(format!("registration not sent: {} — {}", e.code, e.words)),
                }
            }
            Step::SeamsNode => {
                let conn = lib.db.lock().unwrap();
                match crate::commands::seams::status_in(&self.seams, &conn) {
                    Ok(s) => match s.hello {
                        Some(h) => self.seams_log(format!("node {} speaks {} ({}); accepts {}; text limit {}", h.node, h.wire, match &h.compat { crate::plugins::seams::Compat::Match => "the paper contract's wire".to_string(), crate::plugins::seams::Compat::Drift { .. } => "same major, a different draft minor than the paper contract".to_string(), crate::plugins::seams::Compat::Refused { note } => format!("REFUSED: {note}") }, h.kinds.join(", "), h.max_text)),
                        None => self.seams_log(format!("no node answered: {}", s.problem.map(|p| p.words).unwrap_or_default())),
                    },
                    Err(e) => self.seams_log(format!("status not read: {e}")),
                }
            }
            Step::SeamsWrap => {
                let (g, url) = {
                    let conn = lib.db.lock().unwrap();
                    (crate::commands::seams::session_gather(&conn, sid), crate::commands::seams::node_url(&conn))
                };
                match g.and_then(|g| {
                    let label = g.asset.label.clone();
                    crate::commands::seams::emit_in(&self.seams, &url, &g).map(|o| (label, o))
                }) {
                    Ok((label, o)) if o.status == crate::plugins::seams::Status::Deposited => self.seams_log(format!("wrap {label} deposited: {}, receipt {}{}", if o.creator_verified == Some(true) { "creator verified" } else { "creator NOT verified" }, o.receipt.clone().unwrap_or_default(), if o.duplicate { " (duplicate)" } else { "" })),
                    Ok((label, o)) => self.seams_log(format!("wrap {label} refused: {} — {}", o.code, o.words)),
                    Err(e) => self.seams_log(format!("wrap not sent: {} — {}", e.code, e.words)),
                }
                let conn = lib.db.lock().unwrap();
                self.seams_line_of(&conn, "session", sid, "session");
            }
            Step::SeamsPublish { kind, who } => {
                let (id, url) = {
                    let conn = lib.db.lock().unwrap();
                    (self.seams_asset(&conn, kind, who), crate::commands::seams::node_url(&conn))
                };
                let id = id?;
                let g = {
                    let conn = lib.db.lock().unwrap();
                    let dir = std::env::temp_dir().join(format!("kyma-run-bundles-{}-{}", self.sid, std::process::id()));
                    crate::commands::seams::gather_for_emit(&conn, Some(&dir), kind, &id)
                };
                let label = format!("{kind} {}", g.as_ref().map(|g| g.asset.label.clone()).unwrap_or_default());
                match g.and_then(|g| crate::commands::seams::emit_in(&self.seams, &url, &g)) {
                    Ok(o) if o.status == crate::plugins::seams::Status::Deposited => self.seams_log(format!("publish {label} as {}: deposited, receipt {}", o.wire_kind, o.receipt.unwrap_or_default())),
                    Ok(o) => self.seams_log(format!("publish {label} as {}: refused {} {} — {}", o.wire_kind, o.http, o.code, o.words)),
                    Err(e) => self.seams_log(format!("publish {label} not sent: {} — {}", e.code, e.words)),
                }
                let conn = lib.db.lock().unwrap();
                self.seams_line_of(&conn, kind, &id, &label);
            }
            Step::SeamsLineage { kind, who } => {
                let (id, url, chain) = {
                    let conn = lib.db.lock().unwrap();
                    let id = self.seams_asset(&conn, kind, who)?;
                    let dir = std::env::temp_dir().join(format!("kyma-run-bundles-{}-{}", self.sid, std::process::id()));
                    let chain = crate::commands::seams::chain_of(&conn, Some(&dir), kind, &id).map_err(|e| e.words)?;
                    (id, crate::commands::seams::node_url(&conn), chain)
                };
                let (title, chain) = chain;
                match crate::commands::seams::lineage_finish(&self.seams, &url, kind, &id, title, chain) {
                    Ok(v) => {
                        let steps: Vec<String> = v.steps.iter().map(|s| format!("{}{} = {}", s.kyma.label, if s.kyma.current { " (in use)" } else { "" }, s.seams.state)).collect();
                        self.seams_log(format!("lineage {}: {} version(s) in Kyma: {}; the node {}", v.title, v.steps.len(), steps.join("; "), if v.node.reachable { format!("answered ({} deposits held)", v.node.entries) } else { format!("did not answer: {}", v.node.error) }));
                        for n in v.notes.iter().filter(|n| n.level != "info") {
                            self.seams_log(format!("lineage {} {}: {}", v.title, if n.level == "differ" { "differs" } else { "warns" }, n.text));
                        }
                        if v.notes.iter().all(|n| n.level == "info") {
                            self.seams_log(format!("lineage {}: no disagreement between Kyma and the node", v.title));
                        }
                    }
                    Err(e) => self.seams_log(format!("lineage not built: {} — {}", e.code, e.words)),
                }
            }
            Step::SeamsAsk { capability } => {
                let (work, url) = {
                    let conn = lib.db.lock().unwrap();
                    (crate::commands::seams::session_gather(&conn, sid).map(|g| g.asset.hash), crate::commands::seams::node_url(&conn))
                };
                let work = work.map_err(|e| e.words)?;
                for cap in [capability.as_str(), "view"] {
                    match crate::commands::seams::check_use_in(&self.seams, &url, &work, "this session's own digest", cap) {
                        Ok(u) => self.seams_log(format!("ask {cap}: {} (node answered {} {}); Kyma {}", match u.verdict { crate::plugins::seams::Verdict::Permitted => "permitted", crate::plugins::seams::Verdict::Denied => "denied", crate::plugins::seams::Verdict::Undeclared => "undeclared" }, u.http, u.code, if u.allowed { "allows it" } else { "does not allow it" })),
                        Err(e) => self.seams_log(format!("ask {cap} not answered: {} — {}", e.code, e.words)),
                    }
                }
            }
            Step::SeamsVerify => {
                let url = crate::commands::seams::node_url(&lib.db.lock().unwrap());
                match crate::commands::seams::recheck_in(&url) {
                    Ok(r) => self.seams_log(format!("export check: {} of {} signed entries verify with Kyma's own check; the node called {} of {} verified{}", r.verified_here, r.signed, r.node_said_verified, r.entries, if r.failed.is_empty() { String::new() } else { format!("; did not verify: {:?}", r.failed) })),
                    Err(e) => self.seams_log(format!("export check not run: {} — {}", e.code, e.words)),
                }
            }
            Step::SeamsBackup => {
                let file = self.seams.dir.join("backup-test.json");
                let second = crate::commands::seams::SeamsState { dir: self.seams.dir.join("second-install") };
                let _ = std::fs::remove_dir_all(&second.dir);
                match crate::commands::seams::backup_in(&self.seams, &file.display().to_string()).and_then(|_| crate::commands::seams::import_in(&second, &file.display().to_string(), false)) {
                    Ok(p) => {
                        let mine = crate::plugins::seams::Identity::load(&self.seams.dir).ok().flatten().map(|i| i.public(&self.seams.dir).fingerprint).unwrap_or_default();
                        self.seams_log(format!("backup written and brought into a second install: fingerprints {} and {} {}", mine, p.fingerprint, if mine == p.fingerprint { "match" } else { "DIFFER" }));
                    }
                    Err(e) => self.seams_log(format!("backup failed: {}", e.words)),
                }
            }
            Step::SeamsAccountAgain { persona } => {
                let pid = std::process::id();
                let want = format!("kyma-run-seams-sc-ambrel-{persona}");
                let found = std::fs::read_dir(std::env::temp_dir()).ok().and_then(|d| {
                    d.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&want) && n.ends_with(&format!("-{pid}")))).filter(|p| *p != self.seams.dir).max()
                });
                let Some(from) = found else { return Err(format!("No earlier {persona} account is on this machine to come back as.")) };
                let backup = self.seams.dir.join("again-backup.json");
                std::fs::create_dir_all(&self.seams.dir).map_err(|e| e.to_string())?;
                let earlier = crate::commands::seams::SeamsState { dir: from };
                crate::commands::seams::backup_in(&earlier, &backup.display().to_string()).map_err(|e| e.words)?;
                let p = crate::commands::seams::import_in(&self.seams, &backup.display().to_string(), false).map_err(|e| e.words)?;
                self.seams_log(format!("account {} fingerprint {} (the same key as the earlier {persona} run, brought in from its backup)", p.display_name, p.fingerprint));
            }
            Step::SeamsShare { kind, who } => {
                let id = {
                    let conn = lib.db.lock().unwrap();
                    self.seams_asset(&conn, kind, who)?
                };
                let (dir, report) = self.bundle_dirs();
                let r = {
                    let conn = lib.db.lock().unwrap();
                    crate::commands::community::share_in(&self.seams, &conn, &dir, &report.packs, kind, &id)
                };
                match r {
                    Ok(o) => {
                        let how = match (&o.taken_from, o.fork) {
                            (Some(t), true) => format!(" as a changed version of what was taken from {t} (origin {}{})", o.origin, o.session_ref.as_deref().map(|s| format!(", {s}")).unwrap_or_default()),
                            _ => String::new(),
                        };
                        self.community_log(&o.node, format!("share {} {}{how}: {}", o.kind, o.label, o.delta.as_deref().map(|d| format!("{d}; ")).unwrap_or_default()));
                        if let Some(u) = &o.verdict {
                            self.community_log(&o.node, format!("before_publish_fork passed the verdict through: {} (node answered {} {}); Kyma {}", format!("{:?}", u.verdict).to_lowercase(), u.http, u.code, if u.allowed { "lets it go on" } else { "stops it" }));
                        } else {
                            self.community_log(&o.node, "before_share passed: your own work, nothing asked".into());
                        }
                        match (&o.state[..], &o.outcome, &o.blocked) {
                            ("blocked", _, Some(b)) => self.community_log(&o.node, format!("share {} blocked: {b}", o.label)),
                            (_, Some(c), _) if c.status == crate::plugins::seams::Status::Deposited => self.community_log(&o.node, format!("share {} as {}: deposited, receipt {}, {}{}", o.label, c.wire_kind, c.receipt.clone().unwrap_or_default(), if c.creator_verified == Some(true) { "creator verified" } else { "creator NOT verified" }, if c.duplicate { " (duplicate)" } else { "" })),
                            (_, Some(c), _) => self.community_log(&o.node, format!("share {} as {}: refused {} {} — {}", o.label, c.wire_kind, c.http, c.code, c.words)),
                            _ => {}
                        }
                    }
                    Err(e) => self.community_log("", format!("share {kind} not sent: {} — {}", e.code, e.words)),
                }
                let conn = lib.db.lock().unwrap();
                self.seams_line_of(&conn, kind, &id, kind);
            }
            Step::CommunityList => {
                let url = crate::commands::seams::node_url(&lib.db.lock().unwrap());
                match crate::commands::community::list_in(&self.seams, &url) {
                    Ok(c) => {
                        let others: Vec<_> = c.works.iter().filter(|w| !w.mine).collect();
                        self.community_log(&c.node, format!("tab reads {}: {} shared work(s) by others, {} of this install's own, {} other deposits{}", c.node, others.len(), c.works.len() - others.len(), c.other, if c.unreadable.is_empty() { String::new() } else { format!(", {} unreadable ({})", c.unreadable.len(), c.unreadable.join("; ")) }));
                        for w in &c.works {
                            self.community_log(&c.node, format!("  {}{} {} by {} ({}, {}){}; picked up by {}, changed by {}{}", if w.mine { "[mine] " } else { "" }, w.kind, w.label, w.by.name, w.by.fingerprint, if w.by.verified { "creator verified" } else { "creator NOT verified" }, if w.came_from.is_empty() { String::new() } else { format!("; from {}", w.came_from.iter().map(|s| format!("{}{}", s.label, if s.by.is_empty() { String::new() } else { format!(" by {}", s.by) })).collect::<Vec<_>>().join(" → ")) }, w.picked_up_by.len(), w.changed_by.len(), w.changes.as_deref().map(|d| format!("; {d}")).unwrap_or_default()));
                        }
                        if c.works.is_empty() {
                            self.community_log(&c.node, "nothing has been shared on this node yet".into());
                        }
                    }
                    Err(e) => self.community_log("", format!("tab not read: {} — {}", e.code, e.words)),
                }
            }
            Step::CommunityView { name } => {
                let url = crate::commands::seams::node_url(&lib.db.lock().unwrap());
                let found = crate::commands::community::list_in(&self.seams, &url).map(|c| community_pick(c.works, name));
                match found {
                    Ok(Some(w)) => match crate::commands::community::detail_in(&self.seams, &url, &w.deposit_hash) {
                        Ok(d) => {
                            let node = crate::commands::community::list_in(&self.seams, &url).map(|c| c.node).unwrap_or_default();
                            self.community_log(&node, format!("view {} {} by {} ({}): {}; signature {}; nothing installed, nothing announced", d.listing.kind, d.listing.label, d.listing.by.name, d.listing.by.fingerprint, d.summary.join(" | "), match d.rechecked { Some(true) => "verifies with Kyma's own check", Some(false) => "did NOT verify", None => "not checkable" }));
                        }
                        Err(e) => self.community_log("", format!("view not opened: {} — {}", e.code, e.words)),
                    },
                    Ok(None) => self.community_log("", format!("view {name}: nothing by that name has been shared by anyone else")),
                    Err(e) => self.community_log("", format!("view not read: {} — {}", e.code, e.words)),
                }
            }
            Step::CommunityTake { name, announce, expect_none } => {
                let url = crate::commands::seams::node_url(&lib.db.lock().unwrap());
                let found = crate::commands::community::list_in(&self.seams, &url).map(|c| community_pick(c.works, name));
                match found {
                    Ok(Some(w)) => {
                        let (dir, _) = self.bundle_dirs();
                        let r = {
                            let conn = lib.db.lock().unwrap();
                            crate::commands::community::take_in(&self.seams, &conn, &dir, &w.deposit_hash, *announce)
                        };
                        match r {
                            Ok(t) => match (&t.installed, &t.blocked) {
                                (Some(i), _) => {
                                    self.community_log(&t.node, format!("take {} {} by {} ({}): copy made as {} {}; {}", t.listing.kind, t.listing.label, t.listing.by.name, t.listing.by.fingerprint, i.kind, i.local_ref, i.notes.join(" ")));
                                    if let Some(u) = &t.verdict {
                                        self.community_log(&t.node, format!("before_take passed the verdict through: {} (node answered {} {}); Kyma {}", format!("{:?}", u.verdict).to_lowercase(), u.http, u.code, if u.allowed { "lets the view go on" } else { "stops it" }));
                                    }
                                    match &t.announced {
                                        Some(a) if a.status == crate::plugins::seams::Status::Deposited => self.community_log(&t.node, format!("take note sent: deposited, receipt {}, {}", a.receipt.clone().unwrap_or_default(), if a.creator_verified == Some(true) { "creator verified" } else { "creator NOT verified" })),
                                        Some(a) => self.community_log(&t.node, format!("take note refused: {} {} — {}", a.http, a.code, a.words)),
                                        None => self.community_log(&t.node, "no take note sent (not announced)".into()),
                                    }
                                }
                                (None, Some(b)) => self.community_log(&t.node, format!("take {} blocked: {b}", t.listing.label)),
                                _ => {}
                            },
                            Err(e) => self.community_log("", format!("take {} not done: {} — {}", w.label, e.code, e.words)),
                        }
                    }
                    Ok(None) if *expect_none => self.community_log("", format!("take {name}: nothing by that name has been shared by anyone else, so nothing was taken")),
                    Ok(None) => return Err(format!("Nothing called {name} has been shared by anyone else.")),
                    Err(e) => self.community_log("", format!("take not done: {} — {}", e.code, e.words)),
                }
            }
            Step::CommunityMine => {
                let url = crate::commands::seams::node_url(&lib.db.lock().unwrap());
                match crate::commands::community::list_in(&self.seams, &url) {
                    Ok(c) => {
                        let mine: Vec<_> = c.works.iter().filter(|w| w.mine).collect();
                        if mine.is_empty() {
                            self.community_log(&c.node, "mine: nothing of this install's is on the node".into());
                        }
                        for w in mine {
                            self.community_log(
                                &c.node,
                                format!(
                                    "mine: {} {} — picked up by {}, changed by {}{}",
                                    w.kind,
                                    w.label,
                                    w.picked_up_by.len(),
                                    w.changed_by.len(),
                                    if w.changed_by.is_empty() { String::new() } else { format!(" ({})", w.changed_by.iter().map(|c| format!("{}: {}", c.who.name, c.label)).collect::<Vec<_>>().join("; ")) }
                                ),
                            );
                        }
                    }
                    Err(e) => self.community_log("", format!("mine not read: {} — {}", e.code, e.words)),
                }
            }
            Step::CommunityHooks => match crate::commands::community::hooks_in(&self.seams) {
                Ok(h) => {
                    for p in h.passes.iter().rev() {
                        self.community_log("", format!("hook {} {} {}: {}{}", p.hook, p.kind, p.label, if p.verdict.is_empty() { "no verdict".to_string() } else { format!("{} (node answered {} {}), passed through unchanged", p.verdict, p.http, p.code) }, if p.note.is_empty() { String::new() } else { format!(" — {}", p.note) }));
                    }
                    for t in &h.taken {
                        self.community_log("", format!("taken: {} {} from {} ({}) at {}, base {}", t.kind, t.name, t.creator_name, t.fingerprint, t.node_label, t.base_hash.trim_start_matches("sha256:").chars().take(10).collect::<String>()));
                    }
                }
                Err(e) => self.community_log("", format!("hooks not read: {} — {}", e.code, e.words)),
            },
            Step::PortraitBackend => {
                use crate::plugins::render::connect::{self, Slot};
                let _ = std::fs::remove_dir_all(&self.render.dir);
                connect::save_slot(&self.render.dir, &Slot { id: "default".into(), kind: "stub".into(), url: String::new(), raisable: false, checkpoint: "stub-v1".into(), stub_delay_ms: 0, auth: None })?;
                self.portrait_log("backend: the test backend (colour blocks, no model)".into());
            }
            Step::CardAge { who, years } => {
                let conn = lib.db.lock().unwrap();
                let cast = chat::get_session(&conn, sid)?.cast;
                let c = cast.iter().find(|c| who.trim().is_empty() || c.name.to_lowercase().contains(&who.trim().to_lowercase())).ok_or_else(|| format!("No one called {who} in the cast."))?;
                let at = self.portrait_card.clone().unwrap_or_else(|| c.id.clone());
                let edit = crate::met::set_age(&conn, &at, *years)?;
                self.portrait_card = Some(edit.id.clone());
                self.roster = true;
                self.portrait_log(format!("{} is stated as {} on the card (version {})", c.name, years, &edit.id[..8.min(edit.id.len())]));
            }
            Step::PortraitMake(who) => {
                let card = {
                    let conn = lib.db.lock().unwrap();
                    let cast = chat::get_session(&conn, sid)?.cast;
                    let named = cast.iter().find(|c| who.trim().is_empty() || c.name.to_lowercase().contains(&who.trim().to_lowercase())).map(|c| c.id.clone()).ok_or_else(|| format!("No one called {who} in the cast."))?;
                    self.portrait_card.clone().unwrap_or(named)
                };
                self.portrait_card = Some(card.clone());
                let step = crate::commands::render::portrait_start_in(&self.render, lib, &format!("card:{card}"), Some(sid))?;
                self.portrait = Some(step.view.id.clone());
                if let Some(j) = &step.job {
                    crate::plugins::render::process(&self.render.dir, j).await;
                }
                let v = crate::commands::render::portrait_view_in(&self.render, &step.view.id)?;
                let r = &v.rounds[0];
                self.portrait_log(format!("round 1 for {}: {} pictures, seeds {:?}; look: {} | clothing: {} | details: {}", v.name, r.tiles.len(), r.seeds, r.fields.subject, r.fields.clothing, r.fields.details));
            }
            Step::PortraitSay(text) => {
                let sess = self.portrait.clone().ok_or("No portrait session yet.")?;
                match crate::commands::render::portrait_say_in(&self.render, lib, llm, &sess, text).await {
                    Ok(step) => {
                        if let Some(j) = &step.job {
                            crate::plugins::render::process(&self.render.dir, j).await;
                        }
                        let v = crate::commands::render::portrait_view_in(&self.render, &sess)?;
                        let r = v.rounds.last().unwrap();
                        self.portrait_log(format!("round {} after \"{}\": {} pictures, seeds {:?}, age {}; look: {} | clothing: {} | details: {} | avoid: {} | Kyma: {}", r.n, text, r.tiles.len(), r.seeds, r.look.age, r.fields.subject, r.fields.clothing, r.fields.details, r.fields.negative, r.says));
                    }
                    Err(e) => self.portrait_log(format!("refused after \"{}\": {} — {}", text, e.code, e.words)),
                }
            }
            Step::PortraitVary(nth) => {
                let sess = self.portrait.clone().ok_or("No portrait session yet.")?;
                let v = crate::commands::render::portrait_view_in(&self.render, &sess)?;
                let cur = v.rounds.iter().find(|r| r.n == v.current).ok_or("No round.")?;
                let sha = cur.tiles.get(nth.saturating_sub(1)).map(|t| t.sha256.clone()).ok_or("That round has no such picture.")?;
                let step = crate::commands::render::portrait_vary_in(&self.render, lib, &sess, &sha)?;
                if let Some(j) = &step.job {
                    crate::plugins::render::process(&self.render.dir, j).await;
                }
                let v = crate::commands::render::portrait_view_in(&self.render, &sess)?;
                let r = v.rounds.last().unwrap();
                self.portrait_log(format!("round {} varies picture {} of round {}: {} pictures, seeds {:?}; look unchanged: {}", r.n, nth, cur.n, r.tiles.len(), r.seeds, r.fields.subject));
            }
            Step::PortraitBack(n) => {
                let sess = self.portrait.clone().ok_or("No portrait session yet.")?;
                let v = crate::commands::render::portrait_back_in(&self.render, &sess, *n)?;
                let r = v.rounds.iter().find(|r| r.n == *n).unwrap();
                self.portrait_log(format!("back to round {}: seeds {:?}; look: {}", n, r.seeds, r.fields.subject));
            }
            Step::PortraitAccept { round, pick } => {
                let sess = self.portrait.clone().ok_or("No portrait session yet.")?;
                let v = crate::commands::render::portrait_view_in(&self.render, &sess)?;
                let n = round.unwrap_or(v.current);
                let r = v.rounds.iter().find(|r| r.n == n).ok_or("No such round.")?;
                let sha = r.tiles.get(pick.unwrap_or(1).saturating_sub(1)).map(|t| t.sha256.clone()).ok_or("That round has no such picture.")?;
                match crate::commands::render::portrait_accept_in(&self.render, lib, &sess, n, &sha, true) {
                    Ok(done) => {
                        let conn = lib.db.lock().unwrap();
                        let card = self.portrait_card.clone().unwrap_or_default();
                        let stored: Option<Vec<u8>> = conn.query_row("SELECT bytes FROM character_portrait WHERE character_id = ?1", rusqlite::params![card], |r| r.get(0)).ok();
                        let same = stored.as_ref().is_some_and(|b| crate::plugins::render::store::sha_hex(b) == sha);
                        self.portrait_log(format!("accepted picture {} of round {} ({}): the card's portrait {} that picture; session {}", pick.unwrap_or(1), n, &sha[..12.min(sha.len())], if same { "is" } else { "IS NOT" }, done.state));
                        self.roster = true;
                    }
                    Err(e) => self.portrait_log(format!("accept refused: {} — {}", e.code, e.words)),
                }
            }
            Step::LookChange { detail, value } => {
                let card = self.portrait_card.clone().ok_or("No portrait subject yet.")?;
                let new_id = {
                    let conn = lib.db.lock().unwrap();
                    let d = crate::create::draft_from_character(&conn, &card)?;
                    let mut f = d.fields.clone();
                    match f.details.iter_mut().find(|x| &x.id == detail) {
                        Some(x) => x.value = value.clone(),
                        None => f.details.push(crate::engine::fields::Detail { id: detail.clone(), label: detail.clone(), value: value.clone(), ..Default::default() }),
                    }
                    crate::create::update_draft(&conn, &d.id, &f, &d.provenance)?;
                    crate::create::save_draft(&conn, &d.id)?.id
                };
                self.portrait_card = Some(new_id.clone());
                self.roster = true;
                let st = crate::commands::render::portrait_state_in(&self.render, lib, &format!("card:{new_id}"))?;
                self.portrait_log(format!("the card's {detail} is now \"{value}\" (a new version); the portrait {}", if st.stale { "is out of date" } else if st.made { "still matches" } else { "was never made" }));
            }
            Step::PortraitShow => {
                let sess = self.portrait.clone().ok_or("No portrait session yet.")?;
                let v = crate::commands::render::portrait_view_in(&self.render, &sess)?;
                for r in &v.rounds {
                    self.portrait_log(format!("round {}{}: {} | seeds {:?} | {} pictures | said: \"{}\"", r.n, r.parent.map(|p| format!(" (from {p})")).unwrap_or_default(), r.state, r.seeds, r.tiles.len(), r.feedback));
                }
                self.portrait_log(format!("session {}, on round {}, accepted: {}", v.state, v.current, v.accepted_sha.is_some()));
                let card = self.portrait_card.clone().unwrap_or_default();
                let st = crate::commands::render::portrait_state_in(&self.render, lib, &format!("card:{card}"))?;
                self.portrait_log(format!("portrait state: made {}, stale {}", st.made, st.stale));
                let conn = lib.db.lock().unwrap();
                for h in crate::seam::handed_back(&conn, Some("render"))?.iter().rev() {
                    self.portrait_log(format!("seam: {}@{} {} {} -> {}", h.plugin, h.plugin_version, h.kind, h.target.clone().unwrap_or_default(), h.outcome));
                }
                self.portrait_log(format!("the request log: {}", crate::plugins::render::refusal_rows(&self.render.dir).len()));
            }
            Step::BundleShow => {
                let conn = lib.db.lock().unwrap();
                let line = match crate::bundles::session_label(&conn, sid) {
                    Some(l) => format!("session row shows: bundle {} {}{}{}", l.name, l.version, l.branch_of.map(|b| format!(", a branch of {b}")).unwrap_or_default(), if l.changed { ", edited" } else { "" }),
                    None => "session row shows: no bundle".to_string(),
                };
                self.bundle_log(line);
                let rule = |id: &str| crate::mods::combat::rule(&conn, sid, id);
                self.bundle_log(format!("the fight reads: wounds {}, bleeding {}, carry-over {}", rule("combat.wounds"), rule("combat.bleeding"), rule("combat.carry_over")));
                let defs = crate::content::defs();
                self.bundle_log(crate::registry::describe(&conn, &defs, sid, "combat.wounds"));
            }
        }
        Ok(())
    }

    /// The packs folder for bundles in this run, and the loader's report over it.
    fn bundle_dirs(&self) -> (std::path::PathBuf, crate::packs::Report) {
        let dir = std::env::temp_dir().join(format!("kyma-run-bundles-{}-{}", self.sid, std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let report = crate::packs::load(crate::mods::ALL, crate::app_packs::builtin(), std::slice::from_ref(&dir), &[], false);
        (dir, report)
    }

    fn bundle_target(&self, conn: &rusqlite::Connection, at: &str, sid: &str) -> Result<crate::content::Target, String> {
        match at {
            "world" => Ok(crate::content::Target::World(crate::registry::Ctx::of_session(conn, sid).world.ok_or("This session is in no world: bind one first.")?)),
            _ => crate::content::Target::parse(at, sid),
        }
    }

    fn item_log(&self, line: String) {
        println!("  items: {line}");
        self.settings_log.lock().unwrap().push(format!("items: {line}"));
    }

    fn tracker_log(&self, line: String) {
        println!("  trackers: {line}");
        self.settings_log.lock().unwrap().push(format!("trackers: {line}"));
    }

    fn power_log(&self, line: String) {
        println!("  powers: {line}");
        self.settings_log.lock().unwrap().push(format!("powers: {line}"));
    }

    fn seams_log(&self, line: String) {
        // run 2 of slice 8 sets this: every Seams line then names the node it is talking to
        let tag = if std::env::var("KYMA_SEAMS_TEST_FORK").is_ok_and(|v| !v.is_empty()) { " [test fork, not Seams]" } else { "" };
        println!("  seams{tag}: {line}");
        self.settings_log.lock().unwrap().push(format!("seams{tag}: {line}"));
    }

    /// Slice 8: a line about sharing and taking. `node` is how the node was named by its own handshake ("" when none answered);
    /// a test fork's name always says it is one.
    fn community_log(&self, node: &str, line: String) {
        let tag = if node.contains("test fork") || std::env::var("KYMA_SEAMS_TEST_FORK").is_ok_and(|v| !v.is_empty()) { " [test fork, not Seams]" } else { "" };
        println!("  community{tag}: {line}");
        self.settings_log.lock().unwrap().push(format!("community{tag}: {line}"));
    }

    /// The id of an asset a Seams step names: the session, a character by name (its newest version), the run's world,
    /// or the bundle the session runs (its running copy).
    fn seams_asset(&self, conn: &rusqlite::Connection, kind: &str, who: &str) -> Result<String, String> {
        match kind {
            "session" => Ok(self.sid.clone()),
            "character" => conn
                .query_row("SELECT id FROM character WHERE name LIKE ?1 AND status = 'active' ORDER BY created_at DESC LIMIT 1", [format!("%{}%", who.trim())], |r| r.get::<_, String>(0))
                .map_err(|_| format!("No one called {who}.")),
            "world" => self.world.clone().ok_or_else(|| "This run made no world.".to_string()),
            "bundle" => {
                let ctx = crate::registry::Ctx::of_session(conn, &self.sid);
                ctx.bundle.map(|b| format!("copy:{b}")).ok_or_else(|| "No bundle runs in this session.".to_string())
            }
            k => Err(format!("Kyma has no {k} to send.")),
        }
    }

    fn seams_line_of(&self, conn: &rusqlite::Connection, kind: &str, id: &str, label: &str) {
        let dir = std::env::temp_dir().join(format!("kyma-run-bundles-{}-{}", self.sid, std::process::id()));
        match crate::commands::seams::lines_in(&self.seams, conn, Some(&dir), &[crate::commands::seams::Ask_ { kind: kind.into(), id: id.into() }]) {
            Ok(l) => self.seams_log(format!("provenance line [{label}]: {}", l[0].text)),
            Err(e) => self.seams_log(format!("provenance line [{label}] not read: {e}")),
        }
    }

    fn portrait_log(&self, line: String) {
        println!("  portrait: {line}");
        self.settings_log.lock().unwrap().push(format!("portrait: {line}"));
    }

    fn bundle_log(&self, line: String) {
        println!("  bundle: {line}");
        self.settings_log.lock().unwrap().push(format!("bundle: {line}"));
    }

    /// The record now: messages, bodies, fight, world, monster, normalized.
    pub fn snapshot(&self) -> Result<Value, String> {
        let (conn, sid) = (self.lib.db.lock().unwrap(), &self.sid);
        let mut snap = serde_json::Map::new();
        if chat::get_session(&conn, sid).is_ok() {
            let names: BTreeMap<String, String> = chat::get_session(&conn, sid)?.cast.into_iter().map(|c| (c.id, c.name)).collect();
            let lines: Vec<Value> = chat::messages(&conn, sid)?
                .into_iter()
                .map(|m| json!({"kind": m.kind, "speaker": m.character_id.and_then(|c| names.get(&c).cloned()), "content": m.content, "beat": m.beat}))
                .collect();
            snap.insert("messages".into(), Value::Array(lines));
            if self.bodies {
                let mut bodies = serde_json::to_value(crate::commands::body::view_of(&conn, sid)?).map_err(|e| e.to_string())?;
                // The families on offer come from the overlays loaded in the
                // process, which other tests change (FRICTION A-1), not from the run.
                if let Some(b) = bodies.as_object_mut() {
                    b.remove("families");
                }
                snap.insert("bodies".into(), bodies);
            }
            if let Ok(f) = fight::view_of(&conn, sid) {
                snap.insert("fight".into(), serde_json::to_value(f).map_err(|e| e.to_string())?);
            }
        }
        if let Some(id) = &self.world {
            snap.insert("world".into(), serde_json::to_value(crate::world::view(&conn, id)?).map_err(|e| e.to_string())?);
            snap.insert("world_talk".into(), serde_json::to_value(crate::world_assist::view(&conn, id)?.turns).map_err(|e| e.to_string())?);
        }
        if let Some(id) = &self.monster {
            snap.insert("monster".into(), serde_json::to_value(crate::kinds::get(&conn, id)?).map_err(|e| e.to_string())?);
            snap.insert("monster_talk".into(), serde_json::to_value(crate::kind_assist::view(&conn, id)?.turns).map_err(|e| e.to_string())?);
        }
        if let Some(id) = &self.draft {
            let v = crate::assist::view(&conn, id)?;
            snap.insert("draft".into(), serde_json::to_value(v.draft).map_err(|e| e.to_string())?);
            snap.insert("draft_talk".into(), serde_json::to_value(v.turns).map_err(|e| e.to_string())?);
        }
        if let Some(id) = &self.item {
            let v = crate::thing_assist::view(&conn, id)?;
            snap.insert("item".into(), serde_json::to_value(v.thing).map_err(|e| e.to_string())?);
            snap.insert("item_talk".into(), serde_json::to_value(v.turns).map_err(|e| e.to_string())?);
        }
        if self.roster {
            snap.insert("roster".into(), roster(&conn)?);
        }
        Ok(normalize(Value::Object(snap)))
    }
}

/// Play `s` against `llm`, step by step, and read back the record.
async fn play_script(s: &Script, llm: &LlmState) -> Result<Value, String> {
    let mut table = Table::open(&s.setup, llm)?;
    for step in &s.steps {
        table.step(&Step::parse(step)?).await?;
    }
    // A reply's reading put off by the last turn (Speed › reply reading) still lands in the record.
    table.run_later().await;
    table.snapshot()
}

/// The roster as Create leaves it: each card with its lorebook and reading,
/// the saved items and settings, and the readings still queued (or failed)
/// by name. Things have no reading, so they never queue one.
fn roster(conn: &rusqlite::Connection) -> Result<Value, String> {
    let mut cards = Vec::new();
    let mut names = BTreeMap::new();
    for c in crate::library::list_cards(conn)? {
        let reading = crate::readings::get_reading(conn, &c.id)?;
        names.insert(c.id.clone(), c.name.clone());
        cards.push(json!({"name": c.name, "description": c.description, "tags": c.tags, "lorebook": c.lorebook, "reading": c.reading, "read": reading}));
    }
    let mut st = conn.prepare("SELECT character_id, attempts, COALESCE(last_error, '') FROM reading_job ORDER BY queued_at, rowid").map_err(|e| e.to_string())?;
    let queued = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))
        .map_err(|e| e.to_string())?
        .map(|r| r.map(|(id, attempts, error)| json!({"name": names.get(&id), "attempts": attempts, "error": error})))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let things: Vec<Value> = crate::things::list(conn, None)?
        .into_iter()
        .filter(|t| t.status == "saved")
        .map(|t| json!({"name": t.name, "kind": t.kind, "status": t.status, "versions": t.versions}))
        .collect();
    // A namesake import waits for a choice and is not in the roster; say so, so a missing book isn't read as a dropped one.
    let mut st = conn.prepare("SELECT name, card_json FROM character WHERE status = 'pending' ORDER BY created_at, rowid").map_err(|e| e.to_string())?;
    let waiting: Vec<Value> = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .map(|(name, json)| {
            let v: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
            let entries = v.pointer("/data/character_book/entries").and_then(|e| e.as_array()).map_or(0, |e| e.len());
            json!({"name": name, "entries": entries, "waiting": "a namesake of a card already in the roster"})
        })
        .collect();
    let mut out = json!({"cards": cards, "things": things, "queued": queued});
    if !waiting.is_empty() {
        out["waiting"] = Value::Array(waiting);
    }
    Ok(out)
}

/// The ids of the suggestions still waiting in a Create conversation.
fn waiting(turns: &[crate::assist::DraftTurn]) -> Vec<String> {
    turns.iter().flat_map(|t| &t.proposals).filter(|p| p.state == "waiting").map(|p| p.id.clone()).collect()
}

/// Accept every entry, spoke and primitive waiting on the world, in order.
fn accept_waiting(conn: &rusqlite::Connection, id: &str) -> Result<(), String> {
    let w = crate::world::get(conn, id)?;
    let waiting: Vec<String> = w
        .entries
        .iter()
        .filter(|e| e.pending)
        .map(|e| e.id.clone())
        .chain(w.spokes.iter().filter(|s| s.pending).map(|s| s.id.clone()))
        .chain(w.primitives.iter().filter(|p| p.pending).map(|p| p.id.clone()))
        .collect();
    for wid in waiting {
        crate::world::resolve(conn, id, &wid, true)?;
    }
    Ok(())
}

/// Take out what differs from run to run without meaning anything: ids,
/// times and hashes (keys), and any uuid left inside a value.
pub(crate) fn normalize(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(k, _)| !(k == "id" || k == "at" || k == "hash" || k == "ms" || k.ends_with("_ms") || k.ends_with("_id") || k.ends_with("_at") || k.ends_with("_hash") || k == "ids"))
                .map(|(k, v)| (k, normalize(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(normalize).collect()),
        Value::String(s) => Value::String(mask_times(&no_uuids(&s))),
        other => other,
    }
}

/// Wall times written into lines and prompts ("1 model call in 8.5s",
/// "voiced by … · 9.4 s", `"ms":8524`) read as `T s` and `"ms":0`.
/// The guide's "What changed recently" list grows with every build's
/// `changes.yaml` entry, so a fixture leaves it out of the comparison.
fn mask_changes(s: &str) -> String {
    // Both lists grow with every changes.yaml entry (A-2, A-8).
    let mut s = s.to_string();
    for (head, mark) in [("## What changed recently (newest first)\n", "(changes)"), ("\n## Tests\n", "(tests)")] {
        let Some(at) = s.find(head) else { continue };
        let body = at + head.len();
        let end = s[body..].find("\n\n").map_or(s.len(), |e| body + e);
        s = format!("{}{mark}{}", &s[..body], &s[end..]);
    }
    s
}

fn mask_times(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        // "ms":<digits>, or any key ending in ms
        if c[i] == '"' && i >= 2 && c[i - 1] == 's' && c[i - 2] == 'm' && c.get(i + 1) == Some(&':') && c.get(i + 2).is_some_and(|d| d.is_ascii_digit()) {
            out.push_str("\":0");
            i += 2;
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
            continue;
        }
        // <digits>.<digits> s, or <digits>.<digits>s, not inside a longer word
        if c[i].is_ascii_digit() && (i == 0 || !c[i - 1].is_alphanumeric() && c[i - 1] != '.') {
            let mut j = i;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            if c.get(j) == Some(&'.') && c.get(j + 1).is_some_and(|d| d.is_ascii_digit()) {
                let mut k = j + 1;
                while k < c.len() && c[k].is_ascii_digit() {
                    k += 1;
                }
                let k2 = if c.get(k) == Some(&' ') { k + 1 } else { k };
                if c.get(k2) == Some(&'s') && !c.get(k2 + 1).is_some_and(|x| x.is_alphanumeric()) {
                    out.push_str("T s");
                    i = k2 + 1;
                    continue;
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

fn no_uuids(s: &str) -> String {
    let b = s.as_bytes();
    let is_uuid = |i: usize| {
        i + 36 <= b.len()
            && (0..36).all(|j| match j {
                8 | 13 | 18 | 23 => b[i + j] == b'-',
                _ => b[i + j].is_ascii_hexdigit(),
            })
    };
    let (mut out, mut i) = (String::new(), 0);
    while i < b.len() {
        if is_uuid(i) {
            out.push_str("<id>");
            i += 36;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(crate) fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn load(name: &str) -> Result<Script, String> {
    let text = std::fs::read_to_string(dir().join(name).join("script.yaml")).map_err(|e| format!("{name}: {e}"))?;
    let v: Value = serde_yaml::from_str(&text).map_err(|e| format!("{name}/script.yaml: {e}"))?;
    serde_json::from_value(v).map_err(|e| format!("{name}/script.yaml: {e}"))
}

pub(crate) fn read_recording(path: &Path) -> Vec<Recorded> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn write_recording(path: &Path, calls: &[Recorded]) {
    let text: String = calls.iter().map(|c| serde_json::to_string(c).unwrap() + "\n").collect();
    std::fs::write(path, text).unwrap();
}

/// Play the fixture `name` against its recording.
async fn replay_one(name: &str) -> Result<Run, String> {
    let s = load(name)?;
    let recording = read_recording(&dir().join(name).join("recording.jsonl"));
    let lane_name = format!("fx-{name}");
    script::install(&lane_name, recording);
    let base = format!("{}{lane_name}", script::PREFIX);
    let llm = LlmState { config: Mutex::new(Some(lane(&base, "scripted", "CHAT"))), utility: Mutex::new(Some(lane(&base, "scripted", "UTILITY"))), client: reqwest::Client::new() };
    let snapshot = play_script(&s, &llm).await;
    let asked = script::take(&lane_name);
    Ok(Run { snapshot: snapshot?, asked })
}

/// Where the requests differ from the recording: by step, the nth call of a
/// step against the nth recorded call of it.
fn request_diffs(recorded: &[Recorded], asked: &[Recorded]) -> Vec<String> {
    let by_step = |calls: &[Recorded]| {
        let mut m: BTreeMap<(String, Option<String>), Vec<Recorded>> = BTreeMap::new();
        for c in calls {
            m.entry((c.stage.clone(), c.kind.clone())).or_default().push(c.clone());
        }
        m
    };
    let (want, got) = (by_step(recorded), by_step(asked));
    let mut out = Vec::new();
    for key in want.keys().chain(got.keys()).collect::<std::collections::BTreeSet<_>>() {
        let (w, g) = (want.get(key).map_or(&[][..], Vec::as_slice), got.get(key).map_or(&[][..], Vec::as_slice));
        if w.len() != g.len() {
            out.push(format!("{}: {} calls recorded, {} asked", key.0, w.len(), g.len()));
        }
        for (i, (w, g)) in w.iter().zip(g).enumerate() {
            let (ws, gs) = (mask_times(&mask_changes(&w.system)), mask_times(&mask_changes(&g.system)));
            if ws != gs {
                out.push(format!("{} #{i}: system prompt differs at {}", key.0, first_diff(&ws, &gs)));
            }
            let (wm, gm) = (mask_times(&serde_json::to_string(&w.messages).unwrap()), mask_times(&serde_json::to_string(&g.messages).unwrap()));
            if wm != gm {
                out.push(format!("{} #{i}: messages differ at {}", key.0, first_diff(&wm, &gm)));
            }
        }
    }
    out
}

fn first_diff(a: &str, b: &str) -> String {
    let i = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let near = |s: &str| s.chars().skip(i.saturating_sub(30)).take(80).collect::<String>().replace('\n', "⏎");
    format!("char {i}:\n      recorded …{}…\n      asked    …{}…", near(a), near(b))
}

/// Where two records differ, as paths into the JSON.
fn value_diffs(path: &str, want: &Value, got: &Value, out: &mut Vec<String>) {
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            for k in w.keys().chain(g.keys()).collect::<std::collections::BTreeSet<_>>() {
                let p = format!("{path}.{k}");
                match (w.get(k), g.get(k)) {
                    (Some(a), Some(b)) => value_diffs(&p, a, b, out),
                    (a, b) => out.push(format!("{p}: {} → {}", short(a), short(b))),
                }
            }
        }
        (Value::Array(w), Value::Array(g)) => {
            if w.len() != g.len() {
                out.push(format!("{path}: {} items → {}", w.len(), g.len()));
            }
            for (i, (a, b)) in w.iter().zip(g).enumerate() {
                value_diffs(&format!("{path}[{i}]"), a, b, out);
            }
        }
        (a, b) if a != b => out.push(format!("{path}: {} → {}", short(Some(a)), short(Some(b)))),
        _ => {}
    }
}

fn short(v: Option<&Value>) -> String {
    v.map_or("(none)".into(), |v| v.to_string().chars().take(120).collect())
}

fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir())
        .map(|d| d.filter_map(Result::ok).filter(|e| e.path().join("script.yaml").exists()).filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Run `fut` on a thread with room for the turn pipeline's deep futures
/// (the Jackie scene needs more than a test thread's default stack).
pub(crate) fn big_stack<F: std::future::Future<Output = ()> + Send + 'static>(fut: F) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(fut))
        .unwrap()
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e));
}

/// Every fixture against its recording: `fixtures N/N`, or what diverged.
#[test]
fn replay() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    big_stack(replay_all());
}

async fn replay_all() {
    let rebless = std::env::var("KYMA_REBLESS").unwrap_or_default();
    let all = names();
    let mut passed = 0;
    let mut report = Vec::new();
    for name in &all {
        let folder = dir().join(name);
        let run = match replay_one(name).await {
            Ok(r) => r,
            Err(e) => {
                report.push(format!("{name}: DIVERGED (the run stopped: {e})"));
                continue;
            }
        };
        let recorded = read_recording(&folder.join("recording.jsonl"));
        let golden: Value = std::fs::read_to_string(folder.join("golden.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let mut diffs = request_diffs(&recorded, &run.asked);
        let requests_moved = !diffs.is_empty();
        value_diffs("record", &golden, &run.snapshot, &mut diffs);
        if rebless == "all" || rebless == *name {
            std::fs::write(folder.join("golden.json"), serde_json::to_string_pretty(&run.snapshot).unwrap() + "\n").unwrap();
            // The requests are rewritten only when they moved; the replies stay as recorded.
            if requests_moved {
                write_recording(&folder.join("recording.jsonl"), &run.asked);
            }
            report.push(format!("{name}: reblessed ({} differences written)", diffs.len()));
            passed += 1;
        } else if diffs.is_empty() {
            passed += 1;
            report.push(format!("{name}: pass ({} model calls)", run.asked.len()));
        } else {
            report.push(format!("{name}: DIVERGED ({} differences)\n    {}", diffs.len(), diffs.iter().take(12).cloned().collect::<Vec<_>>().join("\n    ")));
        }
    }
    println!("\n{}\nchecked: fixtures {passed}/{}", report.join("\n"), all.len());
    assert!(!all.is_empty(), "no fixtures found in {}", dir().display());
    assert_eq!(passed, all.len(), "fixtures diverged:\n{}", report.join("\n"));
}

/// Record the fixture `KYMA_FIXTURE` with a real model: writes its
/// `recording.jsonl` and `golden.json`. Models from `KYMA_LIVE_CHAT_MODEL`
/// and `KYMA_LIVE_UTILITY_MODEL` (Haiku on both by default).
#[test]
#[ignore]
fn record() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    big_stack(record_one());
}

async fn record_one() {
    let name = std::env::var("KYMA_FIXTURE").expect("KYMA_FIXTURE");
    let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
    let chat = std::env::var("KYMA_LIVE_CHAT_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
    let util = std::env::var("KYMA_LIVE_UTILITY_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
    let folder = dir().join(&name);
    let s = load(&name).unwrap();
    let path = folder.join("recording.jsonl");
    let _ = std::fs::remove_file(&path);
    std::env::set_var("KYMA_RECORD", &path);
    let llm = LlmState { config: Mutex::new(Some(lane(&base, &chat, "CHAT"))), utility: Mutex::new(Some(lane(&base, &util, "UTILITY"))), client: reqwest::Client::new() };
    let snapshot = play_script(&s, &llm).await;
    std::env::remove_var("KYMA_RECORD");
    let snapshot = snapshot.unwrap();
    std::fs::write(folder.join("golden.json"), serde_json::to_string_pretty(&snapshot).unwrap() + "\n").unwrap();
    println!("recorded {name}: {} model calls", read_recording(&path).len());
}

#[test]
fn wall_times_are_masked() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    assert_eq!(mask_times("1 model call in 8.5s"), "1 model call in T s");
    assert_eq!(mask_changes("a\n\n## What changed recently (newest first)\n- x\n- y\n\n## Next"), "a\n\n## What changed recently (newest first)\n(changes)\n\n## Next");
    assert_eq!(mask_changes("a\n## Tests\n- t#1 waiting\n\n## What the engine did"), "a\n## Tests\n(tests)\n\n## What the engine did");
    assert_eq!(mask_times("voiced by m · 9.4 s): \"x"), "voiced by m · T s): \"x");
    assert_eq!(mask_times(r#"{"chosen":false,"ms":8524,"calls":1}"#), r#"{"chosen":false,"ms":0,"calls":1}"#);
    assert_eq!(mask_times("a 2d6 roll, v1.5 sword, 3.5 stone"), "a 2d6 roll, v1.5 sword, 3.5 stone");
}

/// The guide's lane at a table with tests that carry checks: the engine's
/// verdicts sit in the Tests list, which a fixture masks whole, so a check
/// added to changes.yaml (or a verdict that moves) never moves a replay.
#[test]
fn engine_verdicts_in_the_guides_lane_are_masked_with_its_tests() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    let guide = crate::assistant::ensure(&conn).unwrap();
    let odile = crate::assistant::ensure_partner(&conn).unwrap();
    let v = chat::create_session(&conn, &[odile, guide.clone()], None, "Kit").unwrap();
    chat::append(&conn, &v.id, "pc", None, "*I pick up the cup.*").unwrap();
    let cards = chat::cast_cards(&conn, &v.id).unwrap();
    let g = cards.iter().find(|c| c.id == guide).unwrap();
    let lane = crate::guide_tests::lane(&conn, &v.id, g, &cards, &[], &crate::play::TurnOptions::default());
    assert!(lane.contains("\n  engine: "), "the lane carries verdicts: {lane}");
    let masked = mask_changes(&lane);
    assert!(!masked.contains("engine: ") && !masked.contains("the engine's own checks"), "{masked}");
    assert!(masked.contains("## Tests\n(tests)\n\n## What the engine did"), "{masked}");
}

#[test]
fn ids_and_times_are_taken_out() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let v = normalize(json!({"id": "x", "session_id": "s", "created_at": "t", "name": "Brick", "note": "card 123e4567-e89b-12d3-a456-426614174000 here", "list": [{"hash": "h", "n": 1}]}));
    assert_eq!(v, json!({"name": "Brick", "note": "card <id> here", "list": [{"n": 1}]}));
}

/// A library in memory and lanes answered from `replies` (stage, reply), in order.
fn scripted(name: &str, replies: &[(&str, &str)]) -> (LibraryState, LlmState) {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    script::install(name, replies.iter().map(|(stage, reply)| Recorded { stage: stage.to_string(), reply: reply.to_string(), ..Default::default() }).collect());
    let base = format!("{}{name}", script::PREFIX);
    (LibraryState { db: Mutex::new(conn) }, LlmState { config: Mutex::new(Some(lane(&base, "scripted", "CHAT"))), utility: Mutex::new(Some(lane(&base, "scripted", "UTILITY"))), client: reqwest::Client::new() })
}

#[test]
fn create_assist_runs_headless() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (lib, llm) = scripted("twin-create", &[("other", "A name for her.\n\n```changes\n[{\"field\":\"name\",\"value\":\"Maren Vell\"},{\"field\":\"nickname\",\"value\":\"x\"}]\n```")]);
    let id = crate::create::new_draft(&lib.db.lock().unwrap(), "a lighthouse keeper").unwrap().id;
    let v = tokio::runtime::Runtime::new().unwrap().block_on(crate::commands::create::create_assist_send_in(id.clone(), "Name her.".into(), Some(vec!["name".into()]), &lib, &llm)).unwrap();
    let asked = script::take("twin-create");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].system.contains("a lighthouse keeper"), "the draft is in the prompt");
    assert_eq!(asked[0].messages.last().unwrap().content, "Name her.\n\n(About: Name)", "your line, with what it's about");
    let roles: Vec<&str> = v.turns.iter().map(|t| t.role.as_str()).collect();
    assert_eq!(roles, ["you", "kyma"]);
    let kyma = &v.turns[1];
    assert_eq!(kyma.content, "A name for her.");
    assert_eq!(kyma.proposals.len(), 1, "the unknown field is dropped");
    assert_eq!((kyma.proposals[0].field.as_str(), kyma.proposals[0].state.as_str()), ("name", "waiting"));
    assert!(kyma.voice.is_some(), "the reply's voice is recorded");
    assert!(v.draft.fields.name.is_empty(), "a suggestion waits for the author");
}

#[test]
fn thing_assist_runs_headless() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (lib, llm) = scripted("twin-thing", &[("other", "```changes\n[{\"field\":\"does\",\"value\":\"Burns on salt.\"},{\"field\":\"tags\",\"op\":\"add\",\"value\":[\"light\"]}]\n```")]);
    let id = crate::things::new_thing(&lib.db.lock().unwrap(), "item", "Salt Lantern").unwrap().id;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let v = rt.block_on(crate::commands::create::thing_assist_send_in(id.clone(), "What does it do?".into(), None, &lib, &llm)).unwrap();
    let asked = script::take("twin-thing");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].system.contains("Salt Lantern"));
    let kyma = v.turns.last().unwrap();
    assert_eq!(kyma.role, "kyma");
    let fields: Vec<&str> = kyma.proposals.iter().map(|p| p.field.as_str()).collect();
    assert_eq!(fields, ["does", "tags"]);
    assert!(kyma.content.is_empty(), "a reply of only changes has no prose to show");
    // A model that fails keeps your line.
    let (lib2, llm2) = scripted("twin-thing-empty", &[]);
    let id2 = crate::things::new_thing(&lib2.db.lock().unwrap(), "setting", "The Quay").unwrap().id;
    assert!(rt.block_on(crate::commands::create::thing_assist_send_in(id2.clone(), "Describe it.".into(), None, &lib2, &llm2)).is_err());
    let turns = crate::thing_assist::view(&lib2.db.lock().unwrap(), &id2).unwrap().turns;
    assert_eq!(turns.iter().map(|t| t.role.as_str()).collect::<Vec<_>>(), ["you"]);
    script::take("twin-thing-empty");
}

#[test]
fn a_saved_item_says_so_and_joins_the_roster() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (_, llm) = scripted("item-save", &[]);
    let setup: Setup = serde_json::from_value(json!({"session": "t-item-save"})).unwrap();
    let mut table = Table::open(&setup, &llm).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(table.step(&Step::parse(&json!({"item": {"name": "Salt Lantern"}})).unwrap())).unwrap();
    let before = table.snapshot().unwrap();
    assert_eq!(before["item"]["thing"]["status"], "open", "a new item is open until saved");
    assert!(before.get("roster").is_none(), "nothing is in the roster before a save");
    for step in [json!({"item_save": {"tags": ["light", "sea"]}}), json!("read_queue")] {
        rt.block_on(table.step(&Step::parse(&step).unwrap())).unwrap();
    }
    script::take("item-save");
    let snap = table.snapshot().unwrap();
    assert_eq!(snap["item"]["thing"]["status"], "saved");
    assert!(snap["item"].to_string().contains("\"status\":\"saved\""), "the item lane carries the status, as the draft lane does");
    assert_eq!(snap["roster"]["things"], json!([{"name": "Salt Lantern", "kind": "item", "status": "saved", "versions": 1}]));
    assert_eq!(snap["roster"]["queued"], json!([]), "an item queues no reading, and the queue drains clean");
    // An item left open stays out of the roster.
    let conn = table.lib.db.lock().unwrap();
    crate::things::new_thing(&conn, "item", "Unsaved Spoon").unwrap();
    assert_eq!(roster(&conn).unwrap()["things"].as_array().unwrap().len(), 1);
}

#[test]
fn the_reading_queue_drains_headless() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (lib, llm) = scripted("drain", &[("psychology.reading", r#"{"primaries":[{"primitive_id":"nurturing","weight":0.5}]}"#), ("psychology.reading", "[]"), ("psychology.reading", "no json"), ("psychology.reading", "still none")]);
    let ids: Vec<String> = {
        let conn = lib.db.lock().unwrap();
        let mut ids = Vec::new();
        for name in ["Ada", "Bo"] {
            let c = Card { name: name.into(), description: format!("{name} keeps the light."), scenario: String::new(), book: None, powers: None };
            let parsed = crate::library::parse_card(c.json(), "json", format!("{name}.json"), c.json().into_bytes(), None).unwrap();
            ids.extend(crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added.into_iter().map(|n| n.id));
        }
        crate::reading_queue::enqueue_unread(&conn, &ids).unwrap();
        ids
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    assert_eq!(rt.block_on(crate::reading_queue::drain(&lib, &llm)).unwrap(), 3, "Ada read; Bo failed, then failed again and stopped");
    script::take("drain");
    let conn = lib.db.lock().unwrap();
    let ada = crate::readings::get_reading(&conn, &ids[0]).unwrap().unwrap();
    assert_eq!((ada.how.as_str(), ada.status.as_str()), ("assisted", "pending"));
    assert!(crate::readings::get_reading(&conn, &ids[1]).unwrap().is_none());
    let q = crate::reading_queue::view(&conn, &llm).unwrap();
    assert!(q.queued.is_empty());
    assert_eq!(q.failed.len(), 1, "Bo waits for someone to ask again");
}


#[cfg(test)]
mod portrait_steps {
    use super::*;

    /// The slice 4 steps run end to end with no model: the plain fallback reads the person's words.
    #[tokio::test]
    async fn the_portrait_steps_run_headless() {
        let setup: Setup = serde_json::from_value(json!({"session": "sc-portrait", "user": "Mara", "cards": [
            {"name": "Marshal Corvane Ide", "description": "Marshal of the Wyrmwall, a scarred northerner in a mail shirt and boots, who counts every bell that fails."}]}))
        .unwrap();
        let llm = LlmState::from_env();
        let mut t = Table::open(&setup, &llm).unwrap();
        for step in [
            json!({"portrait_backend": null}),
            json!({"card_age": {"who": "Corvane", "years": 44}}),
            json!({"portrait_make": "Corvane"}),
            json!({"portrait_say": "older, a notch through the left ear, no boots"}),
            json!({"portrait_say": "she should look 15"}),
            json!({"portrait_vary": 2}),
            json!({"portrait_back": 1}),
            json!({"portrait_accept": {"round": 2, "pick": 1}}),
            json!({"look_change": {"detail": "hair", "value": "iron-grey"}}),
            json!({"portrait_show": null}),
        ] {
            let st = if step.as_object().is_some_and(|o| o.values().next().is_some_and(Value::is_null)) { Value::String(step.as_object().unwrap().keys().next().unwrap().clone()) } else { step };
            t.step(&Step::parse(&st).unwrap()).await.unwrap();
        }
        let log = t.settings_log.lock().unwrap().join("\n");
        for want in [
            "stated as 44",
            "round 1 for Marshal Corvane Ide: 3 pictures",
            "refused after \"she should look 15\": not-adult",
            "age 49",
            "varies picture 2 of round 2",
            "back to round 1",
            "the card's portrait is that picture",
            "is out of date",
            "portrait state: made true, stale true",
        ] {
            assert!(log.contains(want), "missing {want:?} in:\n{log}");
        }
    }
}

/// The work another install shared that a step names: an exact name first, else a name that contains it; the newest version wins.
fn community_pick(works: Vec<crate::plugins::seams::community::Listing>, name: &str) -> Option<crate::plugins::seams::community::Listing> {
    let want = name.trim().to_lowercase();
    let others: Vec<_> = works.into_iter().filter(|w| !w.mine).collect();
    let exact = others.iter().filter(|w| w.name.to_lowercase() == want).max_by_key(|w| w.v).cloned();
    exact.or_else(|| others.into_iter().filter(|w| w.name.to_lowercase().contains(&want)).max_by_key(|w| w.v))
}

#[cfg(test)]
mod seams_steps {
    use super::*;

    /// The slice 7 steps run end to end with no model, against a real node-one process.
    #[tokio::test]
    async fn the_seams_steps_run_headless() {
        let Some(node) = crate::plugins::seams::tests::boot("steps", true) else {
            eprintln!("SKIPPED: KYMA_SEAMS_NODE_DIR is not set");
            return;
        };
        std::env::set_var("KYMA_SEAMS_NODE_URL", &node.url);
        let setup: Setup = serde_json::from_value(json!({"session": "sc-seams", "user": "Mara", "cards": [
            {"name": "Pell Ardwick", "description": "A lean courier of the Wyrmwall who counts every bell."}]}))
        .unwrap();
        let llm = LlmState::from_env();
        let mut t = Table::open(&setup, &llm).unwrap();
        for step in [
            json!({"seams_account": {"name": "Mara"}}),
            json!("seams_node"),
            json!("seams_wrap"),
            json!({"seams_ask": {"capability": "fork"}}),
            json!({"seams_publish": {"kind": "character", "who": "Pell"}}),
            json!({"seams_lineage": {"kind": "character", "who": "Pell"}}),
            json!("seams_verify"),
            json!("seams_backup"),
        ] {
            t.step(&Step::parse(&step).unwrap()).await.unwrap();
        }
        let log = t.settings_log.lock().unwrap().join("\n");
        println!("{log}");
        for want in [
            "account Mara fingerprint",
            "registered with the node: verified",
            "speaks seams-wire/0.3-draft",
            "creator verified",
            "provenance line [session]: Deposited (verified",
            "ask fork: undeclared (node answered 501",
            "as character: refused 400 unknown_kind",
            "lineage Pell",
            "export check:",
            "fingerprints",
            "match",
        ] {
            assert!(log.to_lowercase().contains(&want.to_lowercase()), "missing {want:?} in:\n{log}");
        }
    }
}
