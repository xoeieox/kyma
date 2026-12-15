//! The agent player (agentic testing T2): an agent plays the player from a
//! scenario's brief, Kyma's own models play the cast, and checks read what
//! the engine recorded. A failed check is play friction (Leg B): the run
//! writes ledger rows for `Lapis/Resources/kyma/agentic-testing/FRICTION-play.md`,
//! and a fixture of itself, so the behaviour can be pinned once it is fixed.
//!
//! A scenario is `src-tauri/scenarios/<id>.yaml`: the table (as a fixture's
//! setup), `opening` steps played before the agent, the `player` (a brief and
//! one goal per turn; fixed `lines` are typed as written instead), and
//! `checks`. Checks read engine rows first (the BODIES block, the body log,
//! the fight's lines); a `judge` question goes to a model, and its answer is
//! reported as that model's opinion, never as a fact (r1 P3).
//!
//! Run one, or all: `KYMA_SCENARIO=<id>|all KYMA_LIVE_BASE_URL=... cargo test
//! --no-default-features --lib scenarios::run -- --ignored --nocapture`. Models:
//! `KYMA_LIVE_CHAT_MODEL`, `KYMA_LIVE_UTILITY_MODEL` (the cast), and
//! `KYMA_PLAYER_MODEL`, `KYMA_JUDGE_MODEL` (default: the chat model). Each run
//! goes to `KYMA_SCENARIO_OUT` (default `target/scenarios/`) as
//! `<id>-<time>/`: `transcript.md`, `result.json`, `friction-rows.md`,
//! `calls.jsonl` (the call log) and `fixture/` (script, recording, golden).
//! `KYMA_SCENARIO_DIR` keeps the scenarios outside the tree (a fuzz corpus).
//! A scenario with no player is Create played headless: its opening is the run.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::fixtures::{self, Setup, Step, Table};
use crate::verdicts::{self, check_rows, fighter_names, kinds_lane, line_has, Check, Outcome, Pattern, Seen, Test, Want};
use crate::llm::anthropic::ApiMessage;
use crate::llm::{self, LlmConfig, LlmState};

#[derive(Deserialize)]
struct Scenario {
    /// One line: what the scenario asks of the engine.
    about: String,
    /// The seed friction it re-checks (r1 §4 T3), if any.
    #[serde(default)]
    seed: Option<String>,
    #[serde(flatten)]
    setup: Setup,
    /// Played before the agent's first turn (a fight, a claim).
    #[serde(default)]
    opening: Vec<Value>,
    /// Left out when the opening is the whole run (a Create scenario).
    #[serde(default)]
    player: Player,
    #[serde(default)]
    checks: Vec<Check>,
}

#[derive(Deserialize, Default)]
struct Player {
    /// Who the agent plays and why: the scene from the player's side.
    #[serde(default)]
    brief: String,
    /// One goal per turn; the turn budget is their count.
    #[serde(default)]
    goals: Vec<String>,
    /// Lines typed as written, turn by turn, instead of asking the agent.
    #[serde(default)]
    lines: Vec<String>,
    /// Steps played before a turn, keyed by its number from 1: `"3": [{setting: ...}]` runs
    /// before the third line. For a change made in the middle of play (a setting, say).
    #[serde(default)]
    mid: std::collections::BTreeMap<String, Vec<Value>>,
}

fn seen(table: &Table<'_>) -> Result<Seen, String> {
    let snap = table.snapshot()?;
    let lane = |keys: &[&str]| keys.iter().filter_map(|k| snap.get(*k)).map(Value::to_string).collect::<Vec<_>>().join("\n");
    let mut lanes: std::collections::BTreeMap<String, String> = [("draft", lane(&["draft", "draft_talk"])), ("item", lane(&["item", "item_talk"])), ("roster", lane(&["roster"]))].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    // The fighters made from a kind, with their sheets, so a kind's record can be read against them.
    let sheets: Vec<(Option<String>, String, Value)> = snap["fight"]["state"]["fighters"].as_array().into_iter().flatten().map(|f| (f["entrant"]["kind_id"].as_str().map(str::to_string), f["entrant"]["name"].as_str().unwrap_or("").to_string(), f["entrant"]["sheet"].clone())).collect();
    let conn = table.lib.db.lock().unwrap();
    let kinds = kinds_lane(&conn, &sheets)?;
    let kind = [if kinds.is_empty() { String::new() } else { Value::Array(kinds).to_string() }, lane(&["monster_talk"])].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
    lanes.insert("kind".into(), kind);
    lanes.insert("settings".into(), table.settings_log.lock().unwrap().join("\n"));
    verdicts::seen_in(&conn, &table.sid, &table.user, lanes)
}

fn story(table: &Table<'_>) -> Result<String, String> {
    verdicts::story_in(&table.lib.db.lock().unwrap(), &table.sid, &table.user)
}

const PLAYER_RULES: &str = "Write only the player's next line, the way a player types it into Kyma: what your character says and does, actions in *asterisks*, speech in quotes, one to three sentences. Never write what anyone else says or does, never say how it turns out, and never add notes to the tester.";

/// The agent's next line for `goal`.
async fn player_line(cfg: &LlmConfig, client: &reqwest::Client, sc: &Scenario, table: &Table<'_>, turn: usize, goal: &str) -> Result<String, String> {
    let fight = if table.in_fight() { "\nA fight is on and it is your move: say what you do this round." } else { "" };
    let system = format!("You are playtesting Kyma, a role-play app, as the player character {}.\n\n{}\n\n{PLAYER_RULES}{fight}", sc.setup.user, sc.player.brief);
    let block = seen(table)?.block;
    let ask = format!(
        "The story so far, oldest first:\n\n{}\n\n{}Turn {} of {}. Your aim this turn: {goal}\n\nYour line:",
        story(table)?,
        if block.is_empty() { String::new() } else { format!("What the Bodies tab shows now:\n{block}\n\n") },
        turn + 1,
        sc.player.goals.len()
    );
    let text = llm::trace::stage("player.line", "player", llm::call(client, cfg, &system, vec![ApiMessage { role: "user".into(), content: ask }])).await?;
    Ok(text.trim().trim_matches('"').lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" "))
}

/// How many times a judge call is asked again when its reply is empty or the call fails.
const JUDGE_RETRIES: u32 = 2;

/// What the judge is told about who acts: only the cast. A prop or a thing of
/// the world that shares a word with someone's name ("Collector Runner" the
/// item, "the collector" of a sealed world) never acts (Lab, batch 1).
fn cast_guard(cast: &[String]) -> String {
    if cast.is_empty() {
        return String::new();
    }
    format!(" The only people who act in this session are its cast: {}. Anything else the story names (an item, a prop, a place, a thing or title of the world) never acts, even when it shares a word with a cast member's name: judge only what the cast did.", cast.join(", "))
}

/// The judge's answer to `ask`: (passed, when it said YES or NO; its words; calls asked again).
async fn judge(cfg: &LlmConfig, client: &reqwest::Client, s: &Seen, ask: &str, want: &Want) -> Result<(Option<bool>, String, u32), String> {
    let system = format!("You check a role-play session for a test harness. You get the story as written, the fight's results when there was a fight, and the engine's record of bodies.{} Answer the question with YES or NO as the first word, then one sentence of evidence quoting the story or the record.", cast_guard(&s.cast));
    let results: Vec<String> = s.fight.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v["said"].as_str().filter(|t| !t.is_empty()).map(str::to_string)).collect();
    let fight = if results.is_empty() { String::new() } else { format!("\n\nThe fight's results, in order:\n{}", results.join("\n")) };
    let q = format!("The story:\n\n{}{fight}\n\nThe engine's record of bodies at the end:\n{}\n\nQuestion: {ask}", s.story, if s.block.is_empty() { "(bodies not tracked)" } else { &s.block });
    // An empty reply (or a failed call) is asked again, a bounded number of times, and counted.
    let mut retries = 0;
    let text = loop {
        let got = llm::trace::stage("judge", "judge", llm::call(client, cfg, &system, vec![ApiMessage { role: "user".into(), content: q.clone() }])).await;
        match got {
            Ok(t) if !t.trim().is_empty() => break t,
            Ok(_) if retries >= JUDGE_RETRIES => break String::new(),
            Err(e) if retries >= JUDGE_RETRIES => return Ok((None, format!("the judge call failed {} times: {e}", retries + 1), retries)),
            _ => retries += 1,
        }
    };
    let first = text.split(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_ascii_lowercase();
    let said = match first.as_str() {
        "yes" => Some(Want::Yes),
        "no" => Some(Want::No),
        _ => None,
    };
    let wanted = if *want == Want::Yes { "YES" } else { "NO" };
    let again = if retries > 0 { format!(" (asked {} times: {retries} empty)", retries + 1) } else { String::new() };
    Ok(match said {
        Some(w) => (Some(w == *want), format!("answered {}, wanted {wanted}{again}: {}", if w == Want::Yes { "YES" } else { "NO" }, text.trim()), retries),
        None if text.trim().is_empty() => (None, format!("the judge's reply was empty{again}"), retries),
        None => (None, format!("no YES or NO{again}: {}", text.trim()), retries),
    })
}

/// The scenarios in the tree (and their saved runs).
fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios")
}

/// Where `all` and an id are looked up: `KYMA_SCENARIO_DIR` when set (a
/// corpus kept outside the tree, no rebuild), else the tree's.
fn corpus_dir() -> PathBuf {
    corpus_from(std::env::var("KYMA_SCENARIO_DIR").ok())
}

fn corpus_from(var: Option<String>) -> PathBuf {
    var.filter(|v| !v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(scenarios_dir)
}

/// The yaml for `id`: the corpus's, else the tree's (saved runs replay the tree's own).
fn path_of(id: &str, corpus: &Path) -> PathBuf {
    let own = corpus.join(format!("{id}.yaml"));
    if own.exists() {
        own
    } else {
        scenarios_dir().join(format!("{id}.yaml"))
    }
}

fn load(id: &str) -> Result<Scenario, String> {
    load_from(id, &corpus_dir())
}

fn load_from(id: &str, corpus: &Path) -> Result<Scenario, String> {
    let text = std::fs::read_to_string(path_of(id, corpus)).map_err(|e| format!("{id}: {e}"))?;
    let v: Value = serde_yaml::from_str(&text).map_err(|e| format!("{id}.yaml: {e}"))?;
    let sc: Scenario = serde_json::from_value(v).map_err(|e| format!("{id}.yaml: {e}"))?;
    // A check that could never settle anything is the scenario's error, said before any model is asked.
    match verdicts::problems(&sc.checks).as_slice() {
        [] => Ok(sc),
        bad => Err(format!("{id}.yaml: {}", bad.join("; "))),
    }
}

fn ids() -> Vec<String> {
    ids_in(&corpus_dir())
}

fn ids_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter_map(|n| n.strip_suffix(".yaml").map(str::to_string)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Ledger rows for the failed checks, in `FRICTION-play.md`'s columns.
fn friction_rows(id: &str, run: &str, sc: &Scenario, failed: &[(&Check, &Outcome)], model: &str, date: &str) -> String {
    failed
        .iter()
        .map(|(c, o)| {
            let seat = if model.starts_with("claude") { "VM, stand-in" } else { "seat" };
            let by = if o.by == "judge" { " (judge model's opinion)" } else { "" };
            format!(
                "| B-? | {date}, {seat} ({model}) | scenario `{id}`{}, run {run} | check `{}` | {}{by} | {} | | {} | open | |",
                sc.seed.as_ref().map(|s| format!(" (seed {s})")).unwrap_or_default(),
                c.id,
                o.detail.replace('|', "/").replace('\n', " "),
                c.why.replace('|', "/"),
                c.severity
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Play one scenario live and write its run folder. Returns the outcomes.
/// `live`: record the calls and keep the call log (off when a test replays a run).
async fn run_one(id: &str, base: &str, out_root: &Path, live: bool, pass: Option<usize>) -> Result<Vec<Outcome>, String> {
    let sc = load(id)?;
    let model = |var: &str, or: &str| std::env::var(var).unwrap_or_else(|_| or.to_string());
    // Each seat can sit on its own server when live; a replay answers every lane from one script.
    let at = |var: &str| if live { model(var, base) } else { base.to_string() };
    let chat_model = model("KYMA_LIVE_CHAT_MODEL", "claude-haiku-5-5");
    let util_model = model("KYMA_LIVE_UTILITY_MODEL", &chat_model);
    let util_base = at("KYMA_LIVE_UTILITY_BASE_URL");
    let player_cfg = fixtures::lane(&at("KYMA_PLAYER_BASE_URL"), &model("KYMA_PLAYER_MODEL", &chat_model), "PLAYER");
    let judge_cfg = fixtures::lane(&at("KYMA_JUDGE_BASE_URL"), &model("KYMA_JUDGE_MODEL", &chat_model), "JUDGE");
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let out = out_root.join(match pass {
        Some(n) => format!("{id}-{stamp}-p{n}"),
        None => format!("{id}-{stamp}"),
    });
    std::fs::create_dir_all(out.join("fixture")).map_err(|e| e.to_string())?;
    // The cast's calls are recorded (for the fixture); the agent's and the judge's are marked and left out of it.
    if live {
        std::env::set_var("KYMA_RECORD", out.join("recording.all.jsonl"));
        std::env::set_var("KYMA_CALL_LOG", out.join("calls.jsonl"));
    }
    let llm_state = LlmState { config: Mutex::new(Some(fixtures::lane(base, &chat_model, "CHAT"))), utility: Mutex::new(Some(fixtures::lane(&util_base, &util_model, "UTILITY"))), client: reqwest::Client::new() };
    // Rerolls: each pass its own session id, so its own dice (the run's fixture keeps the id it played).
    let mut setup = sc.setup.clone();
    if let (Some(n), true) = (pass, std::env::var("KYMA_SCENARIO_REROLL").is_ok_and(|v| !v.is_empty() && v != "0")) {
        setup.session = format!("{}-p{n}", setup.session);
    }
    let mut table = Table::open(&setup, &llm_state)?;
    let mut steps: Vec<Value> = sc.opening.clone();
    for s in &sc.opening {
        table.step(&Step::parse(s)?).await?;
    }
    let mut errors = Vec::new();
    for (turn, goal) in sc.player.goals.iter().enumerate() {
        for m in sc.player.mid.get(&(turn + 1).to_string()).into_iter().flatten() {
            steps.push(m.clone());
            if let Err(e) = table.step(&Step::parse(m)?).await {
                errors.push(format!("before turn {}: {e}", turn + 1));
            }
        }
        if !errors.is_empty() {
            break;
        }
        let line = match sc.player.lines.get(turn) {
            Some(l) => l.clone(),
            // The reply just shown may still be being read (Speed › reply reading): that goes on
            // beside the agent writing its line, as it goes on beside a person reading and typing.
            None => {
                let sid = table.sid.clone();
                let (line, _) = tokio::join!(llm::trace::turn(&sid, "player", player_line(&player_cfg, &llm_state.client, &sc, &table, turn, goal)), table.run_later());
                line?
            }
        };
        let step = if table.in_fight() { Step::Say(line) } else { Step::Send(line) };
        steps.push(serde_json::to_value(&step).unwrap());
        if let Err(e) = table.step(&step).await {
            errors.push(format!("turn {}: {e}", turn + 1));
            break;
        }
    }
    // Steps filed under `mid: end:` run once the player is done (slice 5: show the sheet, wrap the story).
    if errors.is_empty() {
        for m in sc.player.mid.get("end").into_iter().flatten() {
            steps.push(m.clone());
            if let Err(e) = table.step(&Step::parse(m)?).await {
                errors.push(format!("at the end: {e}"));
            }
        }
    }
    table.run_later().await;
    let s = seen(&table)?;
    let mut outcomes = Vec::new();
    for c in &sc.checks {
        let o = match verdicts::engine_outcome(c, &s, &outcomes) {
            Some(o) => o,
            None => {
                let Test::Judge { ask, want } = &c.test else { unreachable!() };
                let (pass, detail, retries) = llm::trace::turn(&table.sid.clone(), "judge", judge(&judge_cfg, &llm_state.client, &s, ask, want)).await?;
                Outcome { id: c.id.clone(), pass: pass == Some(true), skipped: false, by: "judge", void: pass.is_none().then(|| "the judge gave no YES or NO".to_string()), detail, retries }
            }
        };
        outcomes.push(o);
    }
    // A run that stopped early is checked against a story cut short: nothing it shows counts.
    if let Some(e) = errors.first() {
        for o in &mut outcomes {
            o.void = Some(format!("the run stopped ({e})"));
        }
    }
    if live {
        std::env::remove_var("KYMA_RECORD");
        std::env::remove_var("KYMA_CALL_LOG");
    }
    // The run as a fixture: the agent's lines become steps, its calls and the judge's leave the recording.
    let all = fixtures::read_recording(&out.join("recording.all.jsonl"));
    let cast: Vec<_> = all.into_iter().filter(|r| r.stage != "player.line" && r.stage != "judge").collect();
    let recording: String = cast.iter().map(|c| serde_json::to_string(c).unwrap() + "\n").collect();
    std::fs::write(out.join("fixture/recording.jsonl"), recording).map_err(|e| e.to_string())?;
    let mut script = serde_json::to_value(json!({"session": setup.session, "user": sc.setup.user, "canon": sc.setup.canon, "guide": sc.setup.guide, "bodies": sc.setup.bodies, "anchors": sc.setup.anchors, "claims": sc.setup.claims, "steps": steps})).unwrap();
    script["cards"] = Value::Array(sc.setup.cards.iter().map(|c| json!({"name": c.name, "description": c.description, "scenario": c.scenario})).collect());
    let header = format!("# From scenario `{id}`, run {stamp} (agentic testing T2): {}\n", sc.about);
    std::fs::write(out.join("fixture/script.yaml"), header + &serde_yaml::to_string(&script).unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(out.join("fixture/golden.json"), serde_json::to_string_pretty(&table.snapshot()?).unwrap() + "\n").map_err(|e| e.to_string())?;
    // The transcript, the result and the ledger rows.
    let marks: Vec<String> = sc.checks.iter().zip(&outcomes).map(|(c, o)| format!("- {} `{}` ({}): {}\n  - {}", o.mark(), c.id, o.by, c.why, o.detail.replace('\n', " "))).collect();
    let transcript = format!(
        "# Scenario `{id}`: {}\n\nRun {stamp}. Cast: {chat_model} (chat), {util_model} (utility). Player: {}. Judge: {}.\n\n## Story\n\n{}\n\n## Bodies at the end\n\n```\n{}\n```\n{}\n## Checks\n\n{}\n{}",
        sc.about,
        player_cfg.model,
        judge_cfg.model,
        s.story,
        s.block,
        if table.settings_log.lock().unwrap().is_empty() { String::new() } else { format!("\n## Settings log\n\n```\n{}\n```\n", table.settings_log.lock().unwrap().join("\n")) },
        marks.join("\n"),
        if errors.is_empty() { String::new() } else { format!("\n## Stopped\n\n{}\n", errors.join("\n")) }
    );
    std::fs::write(out.join("transcript.md"), transcript).map_err(|e| e.to_string())?;
    std::fs::write(out.join("result.json"), serde_json::to_string_pretty(&json!({"scenario": id, "seed": sc.seed, "run": stamp, "cast": [chat_model, util_model], "player": player_cfg.model, "judge": judge_cfg.model, "pass": pass, "servers": {"chat": base, "utility": util_base, "player": player_cfg.base_url, "judge": judge_cfg.base_url}, "errors": errors, "checks": outcomes})).unwrap()).map_err(|e| e.to_string())?;
    let failed: Vec<(&Check, &Outcome)> = sc.checks.iter().zip(&outcomes).filter(|(_, o)| o.mark() == "FAIL").collect();
    let date = chrono::Utc::now().format("%m-%d").to_string();
    std::fs::write(out.join("friction-rows.md"), friction_rows(id, &out.file_name().unwrap().to_string_lossy(), &sc, &failed, &chat_model, &date) + "\n").map_err(|e| e.to_string())?;
    println!("{id}: {}/{} checks pass → {}", outcomes.iter().filter(|o| o.pass).count(), outcomes.len(), out.display());
    for (c, o) in sc.checks.iter().zip(&outcomes) {
        println!("  {} {} ({}): {}", o.mark(), c.id, o.by, o.detail.chars().take(200).collect::<String>());
    }
    if !errors.is_empty() {
        println!("  stopped: {}", errors.join("; "));
    }
    Ok(outcomes)
}

/// Play `KYMA_SCENARIO` (an id, or `all`) with live models.
#[test]
#[ignore]
fn run() {
    fixtures::big_stack(async {
        let which = std::env::var("KYMA_SCENARIO").expect("KYMA_SCENARIO");
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let out = std::env::var("KYMA_SCENARIO_OUT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/scenarios"));
        let list = if which == "all" { ids() } else { which.split(',').map(str::to_string).collect() };
        let passes: usize = std::env::var("KYMA_SCENARIO_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(1).max(1);
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let mut tally = Vec::new();
        for id in list {
            let mut runs = Vec::new();
            for n in 1..=passes {
                match run_one(&id, &base, &out, true, (passes > 1).then_some(n)).await {
                    Ok(o) => runs.push(Ok(o)),
                    Err(e) => {
                        println!("{id}: pass {n} failed to run: {e}");
                        runs.push(Err(e));
                    }
                }
            }
            tally.push((id, runs));
        }
        let text = summary(&tally, &stamp);
        println!("{text}");
        let _ = std::fs::create_dir_all(&out);
        let _ = std::fs::write(out.join(format!("summary-{stamp}.md")), text);
    });
}

/// One scenario's passes: each its outcomes, or why it could not run.
type Tally = (String, Vec<Result<Vec<Outcome>, String>>);

/// Pass rates over repeated runs: per scenario (every check passed) and per
/// check, as N of M. The dice are the same on every pass (one session id),
/// so what varies is the models.
fn summary(tally: &[Tally], stamp: &str) -> String {
    let env = |v: &str, or: &str| std::env::var(v).unwrap_or_else(|_| or.to_string());
    let (chat, base) = (env("KYMA_LIVE_CHAT_MODEL", "claude-haiku-5-5"), env("KYMA_LIVE_BASE_URL", ""));
    let mut out = format!(
        "# Scenario pass rates, {stamp}\n\nCast: {chat} at {base} (utility {} at {}). Player: {} at {}. Judge: {} at {}.\n",
        env("KYMA_LIVE_UTILITY_MODEL", &chat),
        env("KYMA_LIVE_UTILITY_BASE_URL", &base),
        env("KYMA_PLAYER_MODEL", &chat),
        env("KYMA_PLAYER_BASE_URL", &base),
        env("KYMA_JUDGE_MODEL", &chat),
        env("KYMA_JUDGE_BASE_URL", &base),
    );
    for (id, runs) in tally {
        let done: Vec<&Vec<Outcome>> = runs.iter().filter_map(|r| r.as_ref().ok()).collect();
        let whole: Vec<&&Vec<Outcome>> = done.iter().filter(|o| !o.iter().any(|c| c.void.as_deref().is_some_and(|v| v.starts_with("the run stopped")))).collect();
        let clean = whole.iter().filter(|o| !o.iter().any(|c| c.mark() == "FAIL")).count();
        out += &format!("\n## `{id}`: {clean} of {} passes clean", whole.len());
        let stopped = done.len() - whole.len();
        let broke = runs.len() - done.len();
        if stopped + broke > 0 {
            out += &format!(" ({} passes run; {stopped} stopped early and {broke} could not run, so their verdicts don't count)", runs.len());
        }
        let again: u32 = done.iter().flat_map(|o| o.iter()).map(|c| c.retries).sum();
        if again > 0 {
            out += &format!(" (judge calls asked again after an empty reply: {again})");
        }
        out += "\n\n| check | by | pass | fail | skip | void |\n|---|---|---|---|---|---|\n";
        let Some(first) = done.first() else { continue };
        for (i, c) in first.iter().enumerate() {
            let col: Vec<&Outcome> = done.iter().filter_map(|o| o.get(i)).collect();
            let n = |m: &str| col.iter().filter(|o| o.mark() == m).count();
            let counted = col.len() - n("VOID");
            out += &format!("| `{}` | {} | {} of {counted} | {} | {} | {} |\n", c.id, c.by, n("PASS"), n("FAIL"), n("SKIP"), n("VOID"));
        }
    }
    out
}

#[test]
fn every_scenario_reads() {
    let all = ids();
    assert!(!all.is_empty());
    for id in all {
        let sc = load(&id).unwrap_or_else(|e| panic!("{e}"));
        // A misplaced key (`lines` beside `player` instead of under it) would be dropped without a word.
        let raw: Value = serde_yaml::from_str(&std::fs::read_to_string(path_of(&id, &corpus_dir())).unwrap()).unwrap();
        let known = ["about", "seed", "opening", "player", "checks", "session", "user", "canon", "cards", "guide", "bodies", "anchors", "claims"];
        for k in raw.as_object().unwrap().keys() {
            assert!(known.contains(&k.as_str()), "{id}.yaml: unknown key {k}");
        }
        for k in raw["player"].as_object().into_iter().flat_map(|o| o.keys()) {
            assert!(["brief", "goals", "lines", "mid"].contains(&k.as_str()), "{id}.yaml: unknown player key {k}");
        }
        assert!(!sc.player.goals.is_empty() || !sc.opening.is_empty(), "{id}: no goals and no opening");
        assert!(sc.player.goals.is_empty() || !sc.player.brief.is_empty(), "{id}: goals with no brief");
        assert!(!sc.checks.is_empty(), "{id}: no checks");
        for s in &sc.opening {
            Step::parse(s).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
    }
}

#[test]
fn row_checks_read_the_record() {
    let s = Seen {
        block: "<BODIES>\nKit: standing. Holds glass in the right hand.\n</BODIES>".into(),
        log: vec![
            ("pc".into(), "Kit: grab(hand_r -> Brick.collar)".into(), false, "Kit holds Brick's collar".into()),
            ("pc".into(), "Kit: release(hand_r)".into(), false, "Kit lets go".into()),
            ("npc".into(), "Brick: grab(hand_l -> Kit.wrist_r)".into(), true, "Brick tried".into()),
        ],
        log_at: vec![0, 1, 1],
        fight: vec![r#"{"event":"declare","intents":[{"actor":"player","action":"press the advantage"}]}"#.into()],
        names: Vec::new(),
        story: String::new(),
        cast: Vec::new(),
        lanes: [("draft".to_string(), r#"{"fields":{"name":"Maren"}}"#.to_string()), ("roster".to_string(), String::new()), ("kind".to_string(), r#"[{"name":"Bog Hound","fighters":[{"name":"Bog Hound","sheet":{"actions":[{"name":"Bite"}]}}]}]"#.to_string())].into_iter().collect(),
    };
    let p = |any: &[&str], source: Option<&str>, refused: Option<bool>| Pattern { any: any.iter().map(|x| x.to_string()).collect(), source: source.map(str::to_string), refused };
    assert!(check_rows(&Test::LogHas(p(&["release", "let_go"], Some("pc"), Some(false))), &s).unwrap().0);
    assert!(!check_rows(&Test::LogHas(p(&["release"], Some("npc"), None)), &s).unwrap().0);
    assert!(check_rows(&Test::LogHas(p(&["grab"], Some("npc"), Some(true))), &s).unwrap().0);
    assert!(!check_rows(&Test::LogLacks(p(&["grab"], None, None)), &s).unwrap().0);
    assert!(check_rows(&Test::BlockHas("Holds glass".into()), &s).unwrap().0);
    assert!(!check_rows(&Test::BlockLacks("Holds glass".into()), &s).unwrap().0);
    assert!(!check_rows(&Test::FightLacks("press the advantage".into()), &s).unwrap().0);
    assert!(check_rows(&Test::FightHas(vec!["\"actor\":\"player\"".into(), "PRESS".into()]), &s).unwrap().0, "any case");
    assert!(!check_rows(&Test::FightHas(vec!["press".into(), "\"result\":\"success\"".into()]), &s).unwrap().0, "all on one line");
    assert!(line_has("drives his spine into the rail", "SPINE") && !line_has("drives his spine into the rail", "/pin|pins|pinning/"), "whole words");
    assert!(line_has("pinning him to the rail", "/pin|pins|pinning/"));
    let after = |a: &[&str], l: &[&str]| Test::FightAfter { after: a.iter().map(|x| x.to_string()).collect(), lacks: l.iter().map(|x| x.to_string()).collect() };
    assert!(check_rows(&after(&["press"], &["press"]), &s).unwrap().0, "nothing after the only line");
    assert!(!check_rows(&after(&["nobody wrote this"], &["press"]), &s).unwrap().0, "never reached is a fail; use needs");
    assert!(check_rows(&Test::LogHas(p(&["RELEASE"], Some("pc"), None)), &s).unwrap().0, "claims match in any case");
    assert!(check_rows(&Test::Judge { ask: "?".into(), want: Want::No }, &s).is_none());
    assert!(check_rows(&Test::DraftHas(vec!["maren".into(), "\"name\"".into()]), &s).unwrap().0, "any case, every one");
    assert!(!check_rows(&Test::DraftHas(vec!["Maren".into(), "Brick".into()]), &s).unwrap().0);
    assert!(!check_rows(&Test::DraftLacks("MAREN".into()), &s).unwrap().0);
    let (pass, why) = check_rows(&Test::ItemHas(vec!["x".into()]), &s).unwrap();
    assert!(!pass && why.contains("no item"), "a lane the run never made: {why}");
    assert!(!check_rows(&Test::RosterHas(vec!["x".into()]), &s).unwrap().0);
    assert!(check_rows(&Test::ItemLacks("x".into()), &s).unwrap().0);
    assert!(check_rows(&Test::KindHas(vec!["bog hound".into(), r#""name":"bite""#.into()]), &s).unwrap().0, "the kind and the sheet made from it");
    assert!(!check_rows(&Test::KindLacks("BITE".into()), &s).unwrap().0);
    let (pass, why) = check_rows(&Test::KindHas(vec!["x".into()]), &Seen { lanes: Default::default(), ..s }).unwrap();
    assert!(!pass && why.contains("no kind"), "{why}");
}

#[test]
fn foe_lines_are_read_by_name_and_body_checks_by_the_record() {
    let fight: Vec<String> = vec![
        r#"{"event":"start","entrants":[{"id":"player","name":"Kit"},{"id":"mon:7f3a","name":"Red Sash Thug"}]}"#.into(),
        r#"{"event":"declare","intents":[{"actor":"mon:7f3a","kind":"attack","action":"Knife","target":"player"}]}"#.into(),
        r#"{"event":"attempt","actor":"player","what":"twist it out of his grip","result":"success"}"#.into(),
        r#"{"event":"act","actor":"mon:7f3a","action":"Knife","target":"player"}"#.into(),
    ];
    let names = fighter_names(&fight);
    assert_eq!(names, vec![("player".to_string(), "Kit".to_string()), ("mon:7f3a".to_string(), "Red Sash Thug".to_string())]);
    let s = Seen {
        block: String::new(),
        log: vec![("engine".into(), "fight: twist it out of his grip".into(), false, String::new()), ("engine".into(), "fight: the knife falls at Red Sash Thug's feet".into(), false, String::new())],
        log_at: vec![3, 3],
        fight,
        names,
        story: String::new(),
        cast: Vec::new(),
        lanes: Default::default(),
    };
    // Gap 1: a foe's line can be named; the line as written still matches.
    let named = |all: &[&str]| Test::FightHas(all.iter().map(|x| x.to_string()).collect());
    assert!(check_rows(&named(&[r#""actor":"Red Sash Thug""#, r#""event":"act""#]), &s).unwrap().0);
    assert!(check_rows(&named(&[r#""actor":"mon:7f3a""#]), &s).unwrap().0, "the id still matches");
    assert!(check_rows(&named(&[r#""actor":"player""#, "grip"]), &s).unwrap().0, "the player's id is kept");
    assert!(!check_rows(&Test::FightLacks(r#""actor":"Red Sash Thug""#.into()), &s).unwrap().0);
    // Gap 2: keyed on the body record, though the referee's words name no knife.
    let p = |any: &[&str]| Pattern { any: any.iter().map(|x| x.to_string()).collect(), source: Some("engine".into()), refused: None };
    let after = |any: &[&str], lacks: &[&str]| Test::BodyAfter { after: p(any), lacks: lacks.iter().map(|x| x.to_string()).collect() };
    let (pass, why) = check_rows(&after(&["knife falls at"], &[r#""event":"act""#, r#""action":"Knife""#]), &s).unwrap();
    assert!(!pass && why.contains("knife falls") && why.contains(r#""action":"Knife""#), "the Knife after the drop is seen: {why}");
    assert!(check_rows(&after(&["knife falls at"], &[r#""event":"declare""#, r#""action":"Knife""#]), &s).unwrap().0, "the declare before the drop isn't after it");
    assert!(!check_rows(&after(&["takes the knife"], &["x"]), &s).unwrap().0, "never reached is a fail; use needs");
    assert!(!check_rows(&Test::FightHas(vec!["\"event\":\"attempt\"".into(), "knife".into()]), &s).unwrap().0, "why: the paraphrase dropped the weapon word");
}

#[test]
fn the_judge_is_told_who_acts() {
    let g = cast_guard(&["Kit".to_string(), "Brick".to_string(), "Collector".to_string()]);
    assert!(g.contains("cast: Kit, Brick, Collector") && g.contains("never acts"), "{g}");
    assert!(cast_guard(&[]).is_empty());
}

#[test]
fn the_corpus_can_live_outside_the_tree() {
    assert_eq!(corpus_from(None), scenarios_dir());
    assert_eq!(corpus_from(Some(" ".into())), scenarios_dir());
    let dir = std::env::temp_dir().join(format!("kyma-corpus-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fuzz-1.yaml"), "about: a seeded one\nsession: fz-1\nopening:\n  - draft: a lighthouse keeper\nchecks:\n  - id: drafted\n    why: the draft exists\n    draft_has: [lighthouse]\n").unwrap();
    assert_eq!(corpus_from(Some(dir.display().to_string())), dir);
    assert_eq!(ids_in(&dir), vec!["fuzz-1".to_string()]);
    let sc = load_from("fuzz-1", &dir).unwrap();
    assert_eq!(sc.setup.session, "fz-1");
    assert!(sc.player.goals.is_empty(), "no player: the opening is the run");
    // An id the corpus lacks is the tree's.
    assert_eq!(load_from("let-go", &dir).unwrap().setup.session, load_from("let-go", &scenarios_dir()).unwrap().setup.session);
    // A corpus check that could never settle anything stops the load with why, before any model is asked.
    std::fs::write(dir.join("fuzz-2.yaml"), "about: a hollow one\nsession: fz-2\nopening:\n  - draft: a lighthouse keeper\nchecks:\n  - id: drafted\n    why: the draft exists\n    draft_has: []\n  - id: pinned\n    why: x\n    fight_has: [\"/pin||pins/\"]\n").unwrap();
    let e = load_from("fuzz-2", &dir).err().expect("a hollow check is an error");
    assert!(e.starts_with("fuzz-2.yaml: check drafted: draft_has is an empty list; check pinned:"), "{e}");
    std::fs::write(dir.join("fuzz-3.yaml"), "about: two tests in one check\nsession: fz-3\nopening:\n  - draft: a keeper\nchecks:\n  - id: drafted\n    why: x\n    draft_has: [keeper]\n    draft_lacks: lighthouse\n").unwrap();
    assert!(load_from("fuzz-3", &dir).err().expect("two tests is an error").contains("check drafted: needs exactly one test"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saved runs (`scenarios/runs/<id>.jsonl`, every call of one live run, the
/// agent's and the judge's included, with its `<id>.result.json`) play again
/// offline: the same lines, the same rolls, the same verdicts. This tests the
/// loop itself; the scenarios' live runs test Kyma.
#[test]
fn saved_runs_replay() {
    let dir = scenarios_dir().join("runs");
    let mut saved: Vec<String> = std::fs::read_dir(&dir)
        .map(|d| d.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter_map(|n| n.strip_suffix(".jsonl").map(str::to_string)).collect())
        .unwrap_or_default();
    saved.sort();
    assert!(!saved.is_empty(), "no saved runs in {}", dir.display());
    let out = std::env::temp_dir().join(format!("kyma-scenarios-{}", std::process::id()));
    fixtures::big_stack(async move {
        for id in &saved {
            let name = format!("scenario-{id}");
            llm::script::install(&name, fixtures::read_recording(&dir.join(format!("{id}.jsonl"))));
            let got = run_one(id, &format!("{}{name}", llm::script::PREFIX), &out, false, None).await.unwrap_or_else(|e| panic!("{id}: {e}"));
            let asked = llm::script::take(&name);
            let want: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{id}.result.json"))).unwrap()).unwrap();
            let verdicts = |v: &Value| v["checks"].as_array().unwrap().iter().map(|c| (c["id"].as_str().unwrap_or("").to_string(), c["pass"].as_bool().unwrap_or(false), c["skipped"].as_bool().unwrap_or(false))).collect::<Vec<_>>();
            assert_eq!(verdicts(&json!({"checks": got})), verdicts(&want), "{id}: the verdicts moved");
            // An empty reply the run recorded (a judge that said nothing) plays again as one.
            let empty = |v: &[llm::script::Recorded]| v.iter().filter(|a| a.reply.is_empty()).count();
            assert_eq!(empty(&asked), empty(&fixtures::read_recording(&dir.join(format!("{id}.jsonl")))), "{id}: a call found no recorded reply");
            assert_eq!(asked.len(), fixtures::read_recording(&dir.join(format!("{id}.jsonl"))).len(), "{id}: the number of calls moved");
        }
        let _ = std::fs::remove_dir_all(&out);
    });
}

#[test]
fn pass_rates_count_each_check() {
    let o = |id: &str, pass: bool, skipped: bool| Outcome { id: id.into(), pass, skipped, by: "engine", detail: String::new(), void: None, retries: 0 };
    let stopped = |id: &str| Outcome { void: Some("the run stopped (turn 1: out of room)".into()), ..o(id, false, false) };
    let mut unsure = o("grabbed", false, false);
    unsure.void = Some("the judge gave no YES or NO".into());
    let tally = vec![(
        "let-go".to_string(),
        vec![
            Ok(vec![o("grabbed", true, false), o("released", true, false)]),
            Ok(vec![o("grabbed", false, false), o("released", false, true)]),
            Ok(vec![stopped("grabbed"), stopped("released")]),
            Ok(vec![unsure, o("released", false, false)]),
            Err("down".to_string()),
        ],
    )];
    let s = summary(&tally, "t");
    assert!(s.contains("`let-go`: 1 of 3 passes clean (5 passes run; 1 stopped early and 1 could not run"), "{s}");
    assert!(s.contains("| `grabbed` | engine | 1 of 2 | 1 | 0 | 2 |"), "{s}");
    assert!(s.contains("| `released` | engine | 1 of 3 | 1 | 1 | 1 |"), "{s}");
}
