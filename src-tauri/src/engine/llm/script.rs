//! Scripted models and recordings, for replay fixtures (agentic testing T1).
//!
//! A lane whose base URL is `script:<name>` never leaves the process: each
//! call is answered from the script installed under that name, and what Kyma
//! sent is kept so the fixture can compare it with what was recorded. A reply
//! is found by the pipeline step that asks for it (the call log's `stage` and
//! `kind`), the nth call of that step taking the nth recorded reply of it, so
//! work that runs side by side can't take another step's answer.
//!
//! `KYMA_RECORD` names a JSONL file: every real call then appends one line
//! with the request's words and the reply's. It is off unless set, apart
//! from the call log (which keeps sizes only), and meant for test sessions:
//! a recording of real play holds that play's words.

use std::collections::HashMap;
use std::io::Write;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::anthropic::ApiMessage;
use super::{trace, Completion, ServedBy};

/// The prefix of a scripted lane's base URL.
pub const PREFIX: &str = "script:";

/// One recorded call: what was asked, at which step, and the answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub stage: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub retry: Option<String>,
    pub system: String,
    pub messages: Vec<Said>,
    pub reply: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub finish: Option<String>,
    /// The model that answered, so a replay names the same one.
    #[serde(default)]
    pub model: Option<String>,
}

/// One message of a request, as it was sent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub role: String,
    pub content: String,
}

#[derive(Default)]
struct Run {
    script: Vec<Recorded>,
    used: Vec<bool>,
    asked: Vec<Recorded>,
}

static RUNS: Mutex<Option<HashMap<String, Run>>> = Mutex::new(None);

/// Install `script` under `name`, dropping any earlier run of that name.
#[cfg(test)]
pub fn install(name: &str, script: Vec<Recorded>) {
    let used = vec![false; script.len()];
    let mut runs = RUNS.lock().unwrap();
    runs.get_or_insert_with(HashMap::new).insert(name.to_string(), Run { script, used, asked: Vec::new() });
}

/// Remove the run under `name` and give back every call it was asked, in
/// order, each with the reply it was given (empty when the script ran out).
#[cfg(test)]
pub fn take(name: &str) -> Vec<Recorded> {
    let mut runs = RUNS.lock().unwrap();
    runs.as_mut().and_then(|r| r.remove(name)).map(|r| r.asked).unwrap_or_default()
}

/// The script name of a lane, when it is scripted.
pub fn name_of(base_url: &str) -> Option<&str> {
    base_url.strip_prefix(PREFIX)
}

fn said(messages: &[ApiMessage]) -> Vec<Said> {
    messages.iter().map(|m| Said { role: m.role.clone(), content: m.content.clone() }).collect()
}

/// Answer one call from the script `name`.
pub fn answer(name: &str, model: &str, system: &str, messages: &[ApiMessage]) -> Result<Completion, String> {
    let m = trace::current();
    let stage = m.stage.unwrap_or("other").to_string();
    let kind = m.kind.map(str::to_string);
    let mut runs = RUNS.lock().unwrap();
    let run = runs.as_mut().and_then(|r| r.get_mut(name)).ok_or_else(|| format!("No script named {name}."))?;
    // The first unused reply recorded for this step; for a step the script
    // never saw, the first unused reply of any step.
    let pick = (0..run.script.len())
        .find(|&i| !run.used[i] && run.script[i].stage == stage && run.script[i].kind == kind)
        .or_else(|| (0..run.script.len()).find(|&i| !run.used[i]));
    let mut asked = Recorded { stage, kind, retry: m.retry.map(str::to_string), system: system.to_string(), messages: said(messages), ..Default::default() };
    let Some(i) = pick else {
        run.asked.push(asked);
        return Err(format!("The script {name} has no reply left."));
    };
    run.used[i] = true;
    let r = &run.script[i];
    asked.reply = r.reply.clone();
    asked.truncated = r.truncated;
    asked.finish = r.finish.clone();
    asked.model = r.model.clone();
    let model = r.model.clone().unwrap_or_else(|| model.to_string());
    run.asked.push(asked);
    Ok(Completion {
        text: r.reply.clone(),
        truncated: r.truncated,
        finish_reason: r.finish.clone(),
        voice: ServedBy { served_model: Some(model.clone()), requested_model: model, ..Default::default() },
        ..Default::default()
    })
}

static SINK: Mutex<()> = Mutex::new(());

/// Append one real call to the `KYMA_RECORD` file, when it is set.
pub fn record(system: &str, messages: &[ApiMessage], done: &Completion) {
    let Ok(path) = std::env::var("KYMA_RECORD") else { return };
    if path.trim().is_empty() {
        return;
    }
    let m = trace::current();
    let line = Recorded {
        stage: m.stage.unwrap_or("other").to_string(),
        kind: m.kind.map(str::to_string),
        retry: m.retry.map(str::to_string),
        system: system.to_string(),
        messages: said(messages),
        reply: done.text.clone(),
        truncated: done.truncated,
        finish: done.finish_reason.clone(),
        model: done.voice.served_model.clone().or_else(|| Some(done.voice.requested_model.clone())),
    };
    let Ok(json) = serde_json::to_string(&line) else { return };
    let _held = SINK.lock();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path.trim()) {
        let _ = writeln!(f, "{json}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(stage: &str, reply: &str) -> Recorded {
        Recorded { stage: stage.into(), kind: Some("chat".into()), reply: reply.into(), ..Default::default() }
    }

    #[tokio::test]
    async fn replies_go_to_the_step_that_asked() {
        install("t-steps", vec![rec("read.joint", "claims"), rec("reply.voice", "words")]);
        let ask = |stage: &'static str| trace::stage(stage, "chat", async move { answer("t-steps", "m", "sys", &[]) });
        assert_eq!(ask("reply.voice").await.unwrap().text, "words");
        assert_eq!(ask("read.joint").await.unwrap().text, "claims");
        assert!(ask("reply.voice").await.is_err(), "the script ran out");
        let asked = take("t-steps");
        assert_eq!(asked.len(), 3);
        assert_eq!(asked[0].stage, "reply.voice");
        assert_eq!(asked[2].reply, "");
    }

    #[test]
    fn a_scripted_lane_is_named_by_its_base_url() {
        assert_eq!(name_of("script:jackie"), Some("jackie"));
        assert_eq!(name_of("http://127.0.0.1:8765/v1"), None);
    }
}
