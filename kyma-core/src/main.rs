//! kyma-core: the scripted headless driver (kyma-core-headless-v0, 2026-11-30).
//!
//! Runs a simulation session through the engine's turn pipeline (`play::send`)
//! with no Tauri app and no TTY: a scenario file gives the cast, the opening
//! and the ordered player lines; the bin drives them and writes a
//! machine-readable run log (`run.jsonl`) and a `run-manifest.json` into the
//! session dir. The LLM lane comes only from the `KYMA_LLM_*` env matrix
//! (`engine/llm/config.rs`); nothing about an endpoint is hardcoded here.
//!
//! Usage:
//!   kyma-core --session-dir DIR --scenario FILE [--turns N] [--seed SEED]
//!             [--cards-dir DIR] [--engine-sha SHA]
//!
//! Exit codes: 0 completed; 1 a turn failed (model/engine error, clean
//! stderr, no panic); 2 configuration error (bad args, bad scenario, no lane).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use kyma_lib::headless::{canon, chat, gate, library, llm, play, registry, ALL, rule_defs};

const BIN_NAME: &str = "kyma-core";
const SPEC: &str = "kyma-core-headless-v0";
/// The env vars that carry credentials: named in the manifest so a reader
/// knows they were deliberately never read into any artifact.
const REDACTED_ENV: [&str; 4] = ["KYMA_LLM_CHAT_API_KEY", "KYMA_LLM_API_KEY", "KYMA_LLM_UTILITY_API_KEY", "KYMA_LLM_HEADERS"];

// ───────────────────────── scenario file ─────────────────────────

/// A scripted session: the cast, the room before the first step, and the
/// ordered player lines. Cast cards may be written inline (`cards`) or read
/// from a library directory (`cards_dir` / `--cards-dir`), whose `*.json`
/// files are imported as SillyTavern card files.
#[derive(Deserialize, Default)]
struct Scenario {
    /// The player's name at the table.
    #[serde(default)]
    user: Option<String>,
    /// The seed of every die: it is the session id, which `chance` keys on.
    #[serde(default)]
    seed: Option<String>,
    /// Canon on; off by default, as the test tables play a sandbox.
    #[serde(default)]
    canon: bool,
    #[serde(default)]
    cards: Vec<CardDef>,
    /// A folder of card files (`.json`), like the app's library import.
    #[serde(default)]
    cards_dir: Option<String>,
    /// Lines before the player speaks: narration or an opening cast line.
    #[serde(default)]
    opening: Vec<Opening>,
    /// The ordered player lines the bin drives, in order.
    #[serde(default)]
    lines: Vec<String>,
    /// Turns to drive; default: one per line. Extra turns keep the scene
    /// going on the last given lines' tail (an empty line continues it).
    #[serde(default)]
    turns: Option<usize>,
}

#[derive(Deserialize)]
struct CardDef {
    name: String,
    description: String,
    #[serde(default)]
    scenario: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Opening {
    Text(String),
    Line {
        /// The speaker: a cast card's name, or `user` for a player line.
        /// Default: the first cast member.
        #[serde(default)]
        speaker: Option<String>,
        text: String,
    },
}

// ───────────────────────── CLI ─────────────────────────

#[derive(Clone)]
struct Cli {
    session_dir: PathBuf,
    scenario: PathBuf,
    turns: Option<usize>,
    seed: Option<String>,
    cards_dir: Option<PathBuf>,
    engine_sha: Option<String>,
}

const USAGE: &str = "usage: kyma-core --session-dir DIR --scenario FILE [--turns N] [--seed SEED] [--cards-dir DIR] [--engine-sha SHA]";

fn value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i).cloned().ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))
}

fn parse_args() -> Result<Cli, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut session_dir: Option<String> = None;
    let mut scenario: Option<String> = None;
    let mut turns: Option<usize> = None;
    let mut seed: Option<String> = None;
    let mut cards_dir: Option<String> = None;
    let mut engine_sha: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--session-dir" => session_dir = Some(value(&args, &mut i, "--session-dir")?),
            "--scenario" => scenario = Some(value(&args, &mut i, "--scenario")?),
            "--turns" => turns = Some(value(&args, &mut i, "--turns")?.parse::<usize>().map_err(|e| format!("--turns: {e}"))?),
            "--seed" => seed = Some(value(&args, &mut i, "--seed")?),
            "--cards-dir" => cards_dir = Some(value(&args, &mut i, "--cards-dir")?),
            "--engine-sha" => engine_sha = Some(value(&args, &mut i, "--engine-sha")?),
            "--help" | "-h" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
        i += 1;
    }
    let session_dir = session_dir.ok_or_else(|| format!("--session-dir DIR is required\n{USAGE}"))?;
    let scenario = scenario.ok_or_else(|| format!("--scenario FILE is required\n{USAGE}"))?;
    Ok(Cli { session_dir: PathBuf::from(session_dir), scenario: PathBuf::from(scenario), turns, seed, cards_dir: cards_dir.map(PathBuf::from), engine_sha })
}

// ───────────────────────── the run ─────────────────────────

/// The bin's `play::Host`: the mods' table, and a screen that records.
/// Every line the engine stores during a turn arrives at `tell`, so the
/// run log sees prompts, replies, rolls and world lines as they happen.
struct Recorder {
    turn: AtomicUsize,
    buf: Mutex<Vec<Value>>,
}

impl Recorder {
    fn new() -> Self {
        Recorder { turn: AtomicUsize::new(0), buf: Mutex::new(Vec::new()) }
    }
    fn drain(&self) -> Vec<Value> {
        std::mem::take(&mut *self.buf.lock().unwrap())
    }
}

impl play::Host for Recorder {
    fn mods(&self) -> &[&dyn gate::Mod] {
        ALL
    }
    fn tell(&self, session_id: &str, m: &chat::ChatMessage) {
        let type_ = match m.kind.as_str() {
            "pc" => "prompt_sent",
            "npc" | "kyma" | "guide" => "reply_received",
            "roll" | "story" | "event" | "beat" | "note" => "world_event",
            _ => "message",
        };
        self.buf.lock().unwrap().push(json!({
            "type": type_,
            "turn": self.turn.load(Ordering::Relaxed),
            "at": Utc::now().to_rfc3339(),
            "session": session_id,
            "seq": m.seq,
            "kind": m.kind,
            "speaker": m.character_id,
            "text": m.content,
        }));
    }
}

/// One JSON object per line, flushed as it happens: a crashed run still has
/// everything it saw up to the crash.
struct RunLog {
    file: std::fs::File,
}

impl RunLog {
    fn open(dir: &Path) -> Result<Self, String> {
        let file = std::fs::File::create(dir.join("run.jsonl")).map_err(|e| format!("cannot write run.jsonl: {e}"))?;
        Ok(RunLog { file })
    }
    fn line(&mut self, v: &Value) {
        if let Ok(s) = serde_json::to_string(v) {
            let _ = writeln!(self.file, "{s}");
            let _ = self.file.flush();
        }
    }
}

enum AppError {
    /// Bad arguments, scenario or lane: exit 2.
    Config(String),
    /// A turn failed on the way: exit 1, everything else still delivered.
    Model(String),
}

#[allow(dead_code)]
struct Summary {
    started_at: String,
    finished_at: String,
    planned: usize,
    completed: usize,
    exit_status: &'static str,
    error: Option<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn lane_meta(cfg: &llm::LlmConfig) -> Value {
    json!({
        "provider": match cfg.provider {
            llm::Provider::OpenaiCompatible => "openai-compatible",
            llm::Provider::Anthropic => "anthropic",
        },
        "base_url": cfg.base_url,
        "model": cfg.model,
        "max_tokens": cfg.max_tokens,
        "auth": match cfg.auth {
            llm::config::AuthScheme::Bearer => "bearer",
            llm::config::AuthScheme::Raw => "raw",
        },
        // The key is never read into an artifact (lab rule: env binds only).
        "api_key": "<never-recorded>",
    })
}

/// The engine's own call log (`KYMA_CALL_LOG`), read for token usage:
/// one line per model call, with the server's `usage` numbers.
fn call_log_lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Sum the engine's own call-log lines for one turn: the server-reported
/// token counts sit at the top of a `"line":"call"` row (`prompt_tokens`,
/// `completion_tokens`); background readings are not the turn's own spend.
fn sum_usage(calls: &[Value]) -> Value {
    let mut prompt = 0u64;
    let mut completion = 0u64;
    let mut models: Vec<String> = Vec::new();
    for c in calls {
        if c.get("line").and_then(Value::as_str) != Some("call") {
            continue;
        }
        if c.get("background").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let num = |k: &str| {
            c.get(k)
                .and_then(Value::as_u64)
                .or_else(|| c.get("usage").and_then(|u| u.get(k)).and_then(Value::as_u64))
                .unwrap_or(0)
        };
        prompt += num("prompt_tokens");
        completion += num("completion_tokens");
        if let Some(m) = c.get("served").or_else(|| c.get("model")).and_then(Value::as_str) {
            if !models.iter().any(|x| x == m) {
                models.push(m.to_string());
            }
        }
    }
    json!({ "prompt_tokens": prompt, "completion_tokens": completion, "models_seen": models })
}

fn main() -> ExitCode {
    let cli = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{BIN_NAME}: {e}");
            return ExitCode::from(2);
        }
    };
    let raw = match std::fs::read(&cli.scenario) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{BIN_NAME}: cannot read the scenario {}: {e}", cli.scenario.display());
            return ExitCode::from(2);
        }
    };
    let scenario_sha = sha256_hex(&raw);
    let scenario: Scenario = match cli.scenario.extension().and_then(|e| e.to_str()).unwrap_or("json") {
        "yaml" | "yml" => serde_yaml::from_slice(&raw).map_err(|e| e.to_string()),
        _ => serde_json::from_slice(&raw).map_err(|e| e.to_string()),
    }
    .map_err(|e| format!("the scenario {} is not readable: {e}", cli.scenario.display()))
    .unwrap_or_else(|e: String| {
        eprintln!("{BIN_NAME}: {e}");
        std::process::exit(2);
    });

    // .env first (the app's dev convention), then the log, then the call log
    // for the engine's own model-call trace, into the session dir.
    let _ = dotenvy::dotenv();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("kyma=info,kyma_lib=info,kyma_core=info")).format_timestamp_millis().init();
    std::env::set_var("KYMA_CALL_LOG", cli.session_dir.join("model-calls.jsonl"));

    // The worker threads get the 32 MB stack (lib.rs run()): the replies'
    // async chains are deep and overflow the 2 MB default. Load-bearing.
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().thread_stack_size(32 * 1024 * 1024).build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("{BIN_NAME}: could not build the runtime: {e}");
            return ExitCode::from(2);
        }
    };

    let outcome = rt.block_on(run(cli, &scenario, &scenario_sha));
    match outcome {
        Ok(summary) => {
            if summary.exit_status != "completed" {
                eprintln!("{BIN_NAME}: {}", summary.error.unwrap_or_else(|| "the run did not complete".into()));
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        Err(AppError::Config(m)) => {
            eprintln!("{BIN_NAME}: {m}");
            ExitCode::from(2)
        }
        Err(AppError::Model(m)) => {
            eprintln!("{BIN_NAME}: {m}");
            ExitCode::from(1)
        }
    }
}

fn engine_sha(cli: &Cli) -> String {
    if let Some(s) = &cli.engine_sha {
        return s.clone();
    }
    if let Ok(v) = std::env::var("KYMA_ENGINE_SHA") {
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or_else(|| "unknown".into())
}

async fn run(cli: Cli, scenario: &Scenario, scenario_sha: &str) -> Result<Summary, AppError> {
    std::fs::create_dir_all(&cli.session_dir).map_err(|e| AppError::Config(format!("cannot create the session dir {}: {e}", cli.session_dir.display())))?;
    let mut run_log = RunLog::open(&cli.session_dir).map_err(AppError::Config)?;
    let started_at = Utc::now().to_rfc3339();
    let calls_path = cli.session_dir.join("model-calls.jsonl");
    let _ = std::fs::remove_file(&calls_path);

    let seed = cli.seed.clone().or_else(|| scenario.seed.clone()).unwrap_or_else(|| format!("hc-{}", uuid::Uuid::new_v4()));
    if seed.trim().is_empty() || !seed.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) || seed.len() > 64 {
        return Err(AppError::Config(format!("the seed {seed:?} must be 1-64 chars of letters, digits, '.', '_' or '-'")));
    }
    let engine = engine_sha(&cli);

    run_log.line(&json!({"type": "run_start", "bin": BIN_NAME, "spec": SPEC, "engine_git_sha": engine, "seed": seed, "scenario": {"path": cli.scenario.display().to_string(), "sha256": scenario_sha}, "at": started_at}));

    // --- the library: one sqlite file in the session dir, migrated, cast in ---
    let db_path = cli.session_dir.join("session.db");
    let conn = rusqlite::Connection::open(&db_path).map_err(|e| AppError::Config(format!("cannot open {}: {e}", db_path.display())))?;
    kyma_lib::headless::migrate(&conn).map_err(AppError::Config)?;
    if chat::get_session(&conn, &seed).is_ok() {
        return Err(AppError::Config(format!("session {seed} already exists in {}: use a fresh --session-dir or another --seed", db_path.display())));
    }

    let mut ids: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for c in &scenario.cards {
        let card = json!({"spec": "chara_card_v2", "spec_version": "2.0",
            "data": {"name": c.name, "description": c.description, "personality": "", "scenario": c.scenario}})
            .to_string();
        let bytes = card.clone().into_bytes();
        let parsed = library::parse_card(card, "json", format!("{}.json", c.name), bytes, None).map_err(AppError::Config)?;
        let added = library::import_parsed(&conn, vec![parsed], None).map_err(AppError::Config)?;
        let n = added.added.into_iter().next().ok_or_else(|| AppError::Config(format!("card {} was not imported", c.name)))?;
        ids.push(n.id);
        names.push(c.name.clone());
    }
    let cards_dirs: Vec<Option<PathBuf>> = vec![scenario.cards_dir.as_ref().map(PathBuf::from), cli.cards_dir.clone()];
    for dir in cards_dirs.into_iter().flatten() {
        let entries = std::fs::read_dir(&dir).map_err(|e| AppError::Config(format!("cannot read the cards dir {}: {e}", dir.display())))?;
        let mut files: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        for p in files {
            let text = std::fs::read_to_string(&p).map_err(|e| AppError::Config(format!("cannot read card {}: {e}", p.display())))?;
            let parsed = library::parse_card(text, "json", p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), Vec::new(), None).map_err(AppError::Config)?;
            let added = library::import_parsed(&conn, vec![parsed], None).map_err(AppError::Config)?;
            for n in added.added {
                ids.push(n.id.clone());
                names.push(n.name);
            }
        }
    }
    if ids.is_empty() {
        return Err(AppError::Config("the scenario has no cast: give it cards or a cards-dir".into()));
    }

    let user = scenario.user.clone().unwrap_or_else(|| "Kit".into());
    let view = chat::create_session_as(&conn, &seed, &ids, None::<&chat::Opener>, &user).map_err(AppError::Config)?;
    let lib = library::LibraryState { db: Mutex::new(conn) };
    let sid = view.id.clone();

    // --- the lane: only ever the KYMA_LLM_* env matrix (engine/llm/config.rs) ---
    let state = llm::LlmState::from_env();
    let lane = {
        let held = state.config.lock().map_err(|e| AppError::Config(e.to_string()))?;
        held.as_ref().ok_or_else(|| AppError::Config(llm::NOT_CONFIGURED.to_string()))?.clone()
    };
    let lane = lane_meta(&lane);
    run_log.line(&json!({"type": "lane", "at": Utc::now().to_rfc3339(), "lane": lane}));

    // --- the opening: the room before the first step ---
    for o in &scenario.opening {
        let (speaker, text) = match o {
            Opening::Text(t) => (None, t.clone()),
            Opening::Line { speaker, text } => (speaker.clone(), text.clone()),
        };
        let (kind, char_id) = match speaker.as_deref() {
            Some(s) if s.eq_ignore_ascii_case("user") || s.eq_ignore_ascii_case(&user) => ("pc", None),
            Some(s) => match names.iter().position(|n| n == s) {
                Some(i) => ("npc", Some(ids[i].as_str())),
                None => return Err(AppError::Config(format!("the opening names {}, who is not in the cast", s))),
            },
            None => ("npc", Some(ids[0].as_str())),
        };
        let m = {
            let conn = lib.db.lock().map_err(|e| AppError::Model(e.to_string()))?;
            chat::append(&conn, &sid, kind, char_id, &text).map_err(AppError::Model)?
        };
        run_log.line(&json!({"type": "opening", "at": Utc::now().to_rfc3339(), "seq": m.seq, "kind": m.kind, "speaker": m.character_id, "text": m.content}));
    }

    // --- the turns the session plays by (the registry, canon as scripted) ---
    let opts = {
        let conn = lib.db.lock().map_err(|e| AppError::Model(e.to_string()))?;
        let defs = registry::all_defs(&rule_defs());
        let json = registry::turn_options(&conn, &defs, &sid);
        let mut o: play::TurnOptions = serde_json::from_value(json).unwrap_or_default();
        if !scenario.canon {
            o.canon = Some(canon::Control::Off);
        }
        o
    };

    let rec = Recorder::new();
    let planned = cli.turns.or(scenario.turns).unwrap_or(scenario.lines.len());
    if planned == 0 {
        return Err(AppError::Config("nothing to drive: the scenario has no lines and --turns is 0".into()));
    }

    let mut completed = 0usize;
    let mut exit_status = "completed";
    let mut error = None;

    for n in 1..=planned {
        let line = scenario.lines.get(n - 1).cloned().unwrap_or_default();
        rec.turn.store(n, Ordering::Relaxed);
        run_log.line(&json!({"type": "turn_start", "turn": n, "at": Utc::now().to_rfc3339(), "text": line}));
        let before = call_log_lines(&calls_path).len();
        let t0 = Instant::now();
        let outcome = { play::send(&rec, &sid, &line, None, &opts, None, &lib, &state).await };
        let ms = t0.elapsed().as_millis();
        for ev in rec.drain() {
            run_log.line(&ev);
        }
        let all = call_log_lines(&calls_path);
        let fresh: Vec<Value> = all.into_iter().skip(before).collect();
        for c in &fresh {
            run_log.line(&json!({"type": "model_call", "turn": n, "call": c}));
        }
        match outcome {
            Ok(turn) => {
                completed += 1;
                run_log.line(&json!({
                    "type": "turn_end", "turn": n, "at": Utc::now().to_rfc3339(),
                    "ok": true, "cut_off": turn.cut_off, "ms": ms,
                    "usage": sum_usage(&fresh), "lane": lane
                }));
                println!("{BIN_NAME}: turn {n}/{planned} ok ({} ms, {:?})", ms, sum_usage(&fresh));
            }
            Err(e) => {
                exit_status = "error";
                error = Some(format!("turn {n}: {e}"));
                run_log.line(&json!({"type": "turn_error", "turn": n, "at": Utc::now().to_rfc3339(), "error": e, "ms": ms, "lane": lane}));
                break;
            }
        }
    }

    // A put-off reading (Speed › reply reading) never runs headless on its
    // own: give the last one its turn before the run closes.
    play::settle(&sid).await;

    let finished_at = Utc::now().to_rfc3339();
    let manifest = json!({
        "bin": BIN_NAME,
        "spec": SPEC,
        "engine_git_sha": engine,
        "lane": lane,
        "scenario": {"path": cli.scenario.display().to_string(), "sha256": scenario_sha},
        "seed": seed,
        "session_id": sid,
        "started_at": started_at,
        "finished_at": finished_at,
        "turns": {"planned": planned, "completed": completed},
        "exit_status": exit_status,
        "error": error,
        "artifacts": {
            "run_jsonl": "run.jsonl",
            "model_calls_jsonl": "model-calls.jsonl",
            "db": "session.db",
            "manifest": "run-manifest.json"
        },
        "never_recorded": REDACTED_ENV,
    });
    std::fs::write(cli.session_dir.join("run-manifest.json"), serde_json::to_string_pretty(&manifest).map_err(|e| AppError::Model(e.to_string()))?)
        .map_err(|e| AppError::Model(format!("cannot write the manifest: {e}")))?;
    run_log.line(&json!({"type": "run_end", "at": finished_at, "exit_status": exit_status, "turns_completed": completed}));

    Ok(Summary { started_at, finished_at, planned, completed, exit_status, error })
}
