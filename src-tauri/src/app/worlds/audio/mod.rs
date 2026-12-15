//! Worlds half, live sessions: microphone capture and local Whisper
//! transcription.

pub mod capture;
pub mod model;
pub mod transcribe;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use whisper_rs::WhisperContext;

/// Sample rate required by Whisper.
pub const SAMPLE_RATE: u32 = 16_000;
/// Seconds of audio per transcription chunk.
pub const CHUNK_DURATION_SECS: f32 = 7.0;
/// Minimum RMS energy to consider a chunk non-silent.
pub const MIN_AUDIO_ENERGY: f32 = 0.01;
/// Overlap between chunks to avoid cutting words at boundaries.
pub const OVERLAP_SECS: f32 = 0.5;

/// Shared ring buffer for audio samples (mono f32 at 16 kHz).
pub type AudioBuffer = Arc<Mutex<VecDeque<f32>>>;

/// Wrapper to make cpal::Stream Send+Sync for Tauri state management.
/// cpal::Stream on macOS/CoreAudio is an AudioUnit handle that is safe to
/// send across threads — the !Send bound is conservative.
#[allow(dead_code)]
pub struct SendStream(pub cpal::Stream);
// SAFETY: cpal::Stream is dropped (stopped) before any cross-thread use.
// We only store it to keep the stream alive; we never call methods on it
// from another thread.
unsafe impl Send for SendStream {}
unsafe impl Sync for SendStream {}

/// Tauri-managed state for audio capture and transcription.
pub struct AudioState {
    /// Signals the capture/transcription pipeline to stop.
    pub stop_signal: Mutex<Option<Arc<AtomicBool>>>,
    /// Handle to the cpal stream (must stay alive while recording).
    pub stream_handle: Mutex<Option<SendStream>>,
    /// Whisper context — loaded lazily, kept alive for reuse.
    pub whisper_ctx: Mutex<Option<Arc<WhisperContext>>>,
    /// Path to the whisper model file.
    pub model_path: PathBuf,
    /// Whether transcription is currently active.
    pub is_recording: Mutex<bool>,
    /// The session being recorded into.
    pub session_id: Mutex<Option<String>>,
    /// Handle to the receiver task (so we can abort on stop).
    pub receiver_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl AudioState {
    pub fn new(model_path: PathBuf) -> Self {
        Self {
            stop_signal: Mutex::new(None),
            stream_handle: Mutex::new(None),
            whisper_ctx: Mutex::new(None),
            model_path,
            is_recording: Mutex::new(false),
            session_id: Mutex::new(None),
            receiver_handle: Mutex::new(None),
        }
    }
}
