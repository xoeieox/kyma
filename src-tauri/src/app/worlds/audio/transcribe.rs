use log::{debug, warn};
use std::sync::Arc;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use super::MIN_AUDIO_ENERGY;

/// Load a WhisperContext from a model file. Expensive (~2-3s for small model).
pub fn load_context(model_path: &std::path::Path) -> Result<WhisperContext, String> {
    debug!("[audio::transcribe] loading model from {:?}", model_path);
    WhisperContext::new_with_params(
        model_path
            .to_str()
            .ok_or("Invalid model path encoding")?,
        WhisperContextParameters::default(),
    )
    .map_err(|e| format!("Failed to load whisper model: {}", e))
}

/// Run whisper inference on a buffer of mono f32 PCM at 16 kHz.
/// Returns the transcribed text, or None if the audio is silent / empty.
pub fn transcribe(ctx: &Arc<WhisperContext>, audio: &[f32]) -> Result<Option<String>, String> {
    if audio.is_empty() {
        return Ok(None);
    }

    // Voice activity detection: check RMS energy
    let rms = (audio.iter().map(|s| s * s).sum::<f32>() / audio.len() as f32).sqrt();
    if rms < MIN_AUDIO_ENERGY {
        debug!("[audio::transcribe] skipping silent chunk (rms={:.4})", rms);
        return Ok(None);
    }

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(4);
    params.set_language(Some("en"));
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    // Suppress non-speech tokens
    params.set_suppress_blank(true);
    params.set_no_timestamps(true);

    let mut state = ctx
        .create_state()
        .map_err(|e| format!("Failed to create whisper state: {}", e))?;

    state
        .full(params, audio)
        .map_err(|e| format!("Whisper inference failed: {}", e))?;

    let num_segments = state.full_n_segments()
        .map_err(|e| format!("Failed to get segments: {}", e))?;

    let mut text = String::new();
    for i in 0..num_segments {
        if let Ok(segment) = state.full_get_segment_text(i) {
            text.push_str(&segment);
        }
    }

    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }

    // Filter out common whisper hallucinations on near-silence
    let lower = trimmed.to_lowercase();
    if lower == "you"
        || lower == "thank you."
        || lower == "thanks for watching!"
        || lower.starts_with("[")
    {
        warn!(
            "[audio::transcribe] filtered likely hallucination: {:?}",
            trimmed
        );
        return Ok(None);
    }

    debug!("[audio::transcribe] result: {:?}", trimmed);
    Ok(Some(trimmed))
}
