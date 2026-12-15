//! The model-call log: one line per call to a model, saying what asked for
//! it (the turn and the stage of the pipeline), which kind of model it was
//! meant for, which model answered, how many tokens went each way, how long
//! it took, and whether it was a retry. A turn writes one more line when it
//! ends, so the time outside model calls shows too.
//!
//! Callers mark what they are doing with `turn` (a whole turn: send, retry,
//! continue, a fight round) and `stage` (one step inside it); `call_full`
//! reads the marks and writes the line. Nothing about the prompt's words is
//! kept, only sizes.
//!
//! Where the lines go: `KYMA_CALL_LOG` names a JSONL file; `0` turns the log
//! off. The app sets it to `logs/model-calls.jsonl` in its data folder when
//! unset. `tools/model-calls-report.py` turns the file into per-turn and
//! per-stage tables.

use std::future::Future;
use std::io::Write;
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;

/// What the caller says it is doing. Nested marks keep the outer turn.
#[derive(Clone, Debug, Default)]
pub struct Mark {
    pub session: Option<String>,
    pub turn: Option<String>,
    /// send | retry | continue | fight.say | fight.declare | after_turn | ...
    pub turn_kind: Option<&'static str>,
    /// The pipeline step, e.g. `read.joint`, `reply.voice`, `gate.repair`.
    pub stage: Option<&'static str>,
    /// The model kind the step is meant for (D-181): chat | utility | decision | image.
    pub kind: Option<&'static str>,
    /// Why this call is a second try: repair | empty | thinking_off | side_missing.
    pub retry: Option<&'static str>,
    /// Runs after the turn, not in the player's wait (canon, summaries).
    pub background: bool,
}

tokio::task_local! {
    static MARK: Mark;
}

/// The marks in force for the running task (empty outside any).
pub fn current() -> Mark {
    MARK.try_with(|m| m.clone()).unwrap_or_default()
}

/// Run `fut` as one turn of `session`: every call inside is tagged with a
/// fresh turn id, and a `turn` line with its total time is written at the end.
pub async fn turn<F: Future>(session: &str, kind: &'static str, fut: F) -> F::Output {
    let id = uuid::Uuid::new_v4().to_string()[..8].to_string();
    let mark = Mark { session: Some(session.to_string()), turn: Some(id.clone()), turn_kind: Some(kind), ..Default::default() };
    let t0 = Instant::now();
    let started = stamp();
    let out = MARK.scope(mark, fut).await;
    write(&Line::Turn {
        at: started,
        session: session.to_string(),
        turn: id,
        turn_kind: kind,
        wall_ms: t0.elapsed().as_millis() as u64,
    });
    out
}

/// Run `fut` as one step of the current turn, meant for a model of `kind`.
pub async fn stage<F: Future>(stage: &'static str, kind: &'static str, fut: F) -> F::Output {
    let mut mark = current();
    // A retry marked around a step (one more call for what the first missed) stays on it.
    if mark.stage.is_some_and(|s| s != stage) {
        mark.retry = None;
    }
    mark.stage = Some(stage);
    mark.kind = Some(kind);
    MARK.scope(mark, fut).await
}

/// Run `fut` as a second try of the current step, for `why`.
pub async fn retry<F: Future>(why: &'static str, fut: F) -> F::Output {
    let mut mark = current();
    mark.retry = Some(why);
    MARK.scope(mark, fut).await
}

/// Carry the current marks into a task spawned to run after the turn.
pub fn background<F: Future>(fut: F) -> impl Future<Output = F::Output> {
    let mut mark = current();
    mark.background = true;
    MARK.scope(mark, fut)
}

/// Run `fut` under a mark taken earlier, as work after the turn: a reading
/// that was put off until the reply was on screen is still tagged with its
/// turn and stage, and counted as background.
pub fn resume<F: Future>(mark: Mark, fut: F) -> impl Future<Output = F::Output> {
    let mut mark = mark;
    mark.background = true;
    MARK.scope(mark, fut)
}

/// Token counts as the server reported them (`usage`). Missing when the
/// server sends none.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Usage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    /// Of the completion, how many went to reasoning (when the server says).
    pub reasoning_tokens: Option<u64>,
    /// Of the prompt, how many came from the server's prefix cache.
    pub cached_tokens: Option<u64>,
}

/// One call, as `call_full` saw it.
pub struct Call<'a> {
    pub wire: &'static str,
    pub model: &'a str,
    pub served: Option<&'a str>,
    pub base_url: &'a str,
    pub max_tokens: u32,
    pub thinking_off: bool,
    pub system_chars: usize,
    pub prompt_chars: usize,
    pub messages: usize,
    pub started: String,
    pub wall_ms: u64,
    pub reply_chars: usize,
    pub reasoning_chars: usize,
    pub finish: Option<&'a str>,
    pub usage: Option<&'a Usage>,
    pub error: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(tag = "line", rename_all = "snake_case")]
enum Line<'a> {
    Call {
        at: String,
        session: Option<String>,
        turn: Option<String>,
        turn_kind: Option<&'static str>,
        stage: &'static str,
        kind: Option<&'static str>,
        retry: Option<&'static str>,
        background: bool,
        wire: &'static str,
        model: &'a str,
        served: Option<&'a str>,
        server: String,
        max_tokens: u32,
        thinking_off: bool,
        system_chars: usize,
        prompt_chars: usize,
        messages: usize,
        wall_ms: u64,
        reply_chars: usize,
        reasoning_chars: usize,
        finish: Option<&'a str>,
        #[serde(flatten)]
        usage: Usage,
        error: Option<&'a str>,
    },
    Turn {
        at: String,
        session: String,
        turn: String,
        turn_kind: &'static str,
        wall_ms: u64,
    },
}

/// Write one call's line, tagged with the current marks.
pub fn record(c: Call<'_>) {
    let m = current();
    write(&Line::Call {
        at: c.started,
        session: m.session,
        turn: m.turn,
        turn_kind: m.turn_kind,
        stage: m.stage.unwrap_or("other"),
        kind: m.kind,
        retry: m.retry,
        background: m.background,
        wire: c.wire,
        model: c.model,
        served: c.served,
        server: server_of(c.base_url),
        max_tokens: c.max_tokens,
        thinking_off: c.thinking_off,
        system_chars: c.system_chars,
        prompt_chars: c.prompt_chars,
        messages: c.messages,
        wall_ms: c.wall_ms,
        reply_chars: c.reply_chars,
        reasoning_chars: c.reasoning_chars,
        finish: c.finish,
        usage: c.usage.cloned().unwrap_or_default(),
        error: c.error,
    });
}

/// Host and port only: never a path or a key.
fn server_of(base_url: &str) -> String {
    let rest = base_url.split("://").nth(1).unwrap_or(base_url);
    rest.split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}

pub(crate) fn stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

static SINK: Mutex<()> = Mutex::new(());

fn path() -> Option<String> {
    let p = std::env::var("KYMA_CALL_LOG").ok()?;
    let p = p.trim();
    (!p.is_empty() && p != "0").then(|| p.to_string())
}

fn write(line: &Line<'_>) {
    let Some(path) = path() else { return };
    let Ok(json) = serde_json::to_string(line) else { return };
    let _held = SINK.lock();
    if let Some(dir) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        Ok(mut f) => {
            let _ = writeln!(f, "{json}");
        }
        Err(e) => log::warn!("[trace] can't write the model-call log {path}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_host_and_port_only() {
        assert_eq!(server_of("http://127.0.0.1:8000/v1"), "127.0.0.1:8000");
        assert_eq!(server_of("https://user:secret@api.example.com/v1"), "api.example.com");
        assert_eq!(server_of("weird"), "weird");
    }

    #[tokio::test]
    async fn marks_nest_and_a_stage_keeps_its_turn() {
        assert!(current().turn.is_none());
        let seen = turn("s1", "send", async {
            let outer = current();
            let (inner, again) = stage("read.joint", "utility", async { (current(), retry("empty", async { current() }).await) }).await;
            (outer, inner, again)
        })
        .await;
        let (outer, inner, again) = seen;
        assert_eq!(outer.session.as_deref(), Some("s1"));
        assert!(outer.stage.is_none());
        assert_eq!(inner.turn, outer.turn);
        assert_eq!(inner.stage, Some("read.joint"));
        assert_eq!(inner.kind, Some("utility"));
        assert_eq!(inner.retry, None);
        assert_eq!(again.retry, Some("empty"));
        assert_eq!(again.stage, Some("read.joint"));
    }
}
