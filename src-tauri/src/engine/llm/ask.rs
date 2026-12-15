//! One model call for Kyma's own work (assistants, readers, the Recorder):
//! the background lane, room for reasoning models, and the thinking-off
//! retry when a reply comes back empty (D-143).

use crate::llm::anthropic::ApiMessage;
use crate::llm::{LlmConfig, LlmState};
use std::sync::Mutex;

/// Background calls get at least this much room.
const BACKGROUND_MIN_TOKENS: u32 = 4096;

/// Utility, else Chat; with a reply budget big enough for the JSON.
pub fn background_lane(llm: &LlmState) -> Option<(LlmConfig, &'static str)> {
    let pick = |slot: &Mutex<Option<LlmConfig>>| slot.lock().ok().and_then(|c| c.clone());
    let (mut cfg, lane) = match pick(&llm.utility) {
        Some(c) => (c, "utility"),
        None => (pick(&llm.config)?, "chat"),
    };
    cfg.max_tokens = cfg.max_tokens.max(BACKGROUND_MIN_TOKENS);
    Some((cfg, lane))
}

/// The assistant never writes much, but reasoning models spend the reply budget
/// thinking first, so give it room (a lane's own larger setting still wins).
pub(crate) const ASSIST_MIN_TOKENS: u32 = 8192;

/// One model call for a Kyma assistant (characters, scenes, items, settings).
/// Returns the text and whether the server cut it off at its length limit.
/// An empty reply is tried once more; if it is still empty the error says
/// what happened, rather than blaming Kyma.
pub(crate) async fn ask_model(
    client: &reqwest::Client,
    cfg: &crate::llm::LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<(String, bool), String> {
    ask_model_full(client, cfg, system, messages).await.map(|c| (c.text, c.truncated))
}

/// As `ask_model`, keeping which model served the reply (D-126).
///
/// A reasoning model can spend the whole budget thinking and send back no
/// answer at all. On an OpenAI-compatible lane Kyma then asks once more with
/// thinking off (`chat_template_kwargs.enable_thinking = false`), since a
/// short answer beats none; a server that refuses the field gets the
/// original message. `KYMA_THINKING_FALLBACK=0` turns the retry off.
pub(crate) async fn ask_model_full(
    client: &reqwest::Client,
    cfg: &crate::llm::LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<crate::llm::Completion, String> {
    let mut cfg = cfg.clone();
    cfg.max_tokens = cfg.max_tokens.max(ASSIST_MIN_TOKENS);
    for attempt in 0..2 {
        let call = crate::llm::call_full(client, &cfg, system, messages.clone());
        let c = if attempt == 0 { call.await } else { crate::llm::trace::retry("empty", call).await };
        let c = c.map_err(|e| crate::llm::lane_error(&cfg, e))?;
        if !c.text.trim().is_empty() {
            return Ok(c);
        }
        if c.truncated {
            let retry = thinking_fallback(&cfg, &|k| std::env::var(k).ok());
            if retry {
                let mut quiet = cfg.clone();
                quiet.thinking_off = true;
                log::info!("[assist] no answer within {} tokens; asking again with thinking off", cfg.max_tokens);
                match crate::llm::trace::retry("thinking_off", crate::llm::call_full(client, &quiet, system, messages.clone())).await {
                    Ok(c) if !c.text.trim().is_empty() => return Ok(c),
                    Ok(_) => {}
                    Err(e) => log::info!("[assist] thinking-off retry refused: {e}"),
                }
            }
            return Err(ran_out(&cfg, retry));
        }
    }
    Err("The model server sent back an empty reply twice. Send again; if it keeps happening, check the model server.".into())
}

/// A decision call's reply budget unless `KYMA_DECISION_MAX_TOKENS` says otherwise.
pub const DECISION_MAX_TOKENS: u32 = 768;

/// Servers that refused `enable_thinking`: their decision calls are sent plain.
static NO_THINKING_FIELD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A lane's config as a decision call sends it (D-181, turn speed r1 §4):
/// thinking off and a small reply budget. `KYMA_DECISION_THINKING=1` keeps
/// thinking on, for comparing in the model-call log.
pub fn decision_cfg(cfg: &LlmConfig, env: &dyn Fn(&str) -> Option<String>) -> LlmConfig {
    let mut c = cfg.clone();
    let thinking = env("KYMA_DECISION_THINKING").is_some_and(|v| v.trim() == "1");
    let refused = NO_THINKING_FIELD.lock().map(|r| r.contains(&c.base_url)).unwrap_or(false);
    c.thinking_off = c.provider == crate::llm::Provider::OpenaiCompatible && !thinking && !refused;
    c.max_tokens = env("KYMA_DECISION_MAX_TOKENS").and_then(|v| v.trim().parse().ok()).filter(|n| *n >= 64).unwrap_or(DECISION_MAX_TOKENS);
    c
}

/// One decision call: a short, structured answer from the model (the
/// tracker's readers, a fight's moves and intents, the cue check), sent with
/// thinking off and a small budget. A server that refuses the thinking field
/// is remembered and asked plainly; an answer that is empty or cut off is
/// asked once more with room to think, as a background call would be.
pub(crate) async fn ask_decision(
    client: &reqwest::Client,
    cfg: &LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<(String, bool), String> {
    let quick = decision_cfg(cfg, &|k| std::env::var(k).ok());
    match crate::llm::call_full(client, &quick, system, messages.clone()).await {
        Ok(c) if !c.text.trim().is_empty() && !c.truncated => return Ok((c.text, false)),
        // Cut off, or empty: a half-written claim list is worse than a slower whole one.
        Ok(c) => log::info!("[decision] no whole answer within {} tokens (cut off: {}); asking with room to think", quick.max_tokens, c.truncated),
        Err(e) if quick.thinking_off && e.contains("(400)") => {
            log::info!("[decision] {} refused enable_thinking; its decision calls go plain from now on: {e}", quick.base_url);
            if let Ok(mut r) = NO_THINKING_FIELD.lock() {
                r.push(quick.base_url.clone());
            }
        }
        Err(e) => return Err(crate::llm::lane_error(&quick, e)),
    }
    crate::llm::trace::retry("decision_fallback", ask_model(client, cfg, system, messages)).await
}

/// Whether an empty, cut-off reply is asked again with thinking off.
pub(crate) fn thinking_fallback(cfg: &crate::llm::LlmConfig, env: &dyn Fn(&str) -> Option<String>) -> bool {
    cfg.provider == crate::llm::Provider::OpenaiCompatible
        && !cfg.thinking_off
        && env("KYMA_THINKING_FALLBACK").map(|v| v.trim() != "0").unwrap_or(true)
}

/// The out-of-room message. Settings › Advanced › Reply budget raises the
/// background calls too (`TurnOptions::background_cfg`).
fn ran_out(cfg: &crate::llm::LlmConfig, retried: bool) -> String {
    let again = if retried { ", even when asked again with thinking off" } else { "" };
    format!(
        "The model used all {} tokens thinking and wrote no answer{again}. Send again, or raise the Reply budget in Settings › Advanced.",
        cfg.max_tokens
    )
}

