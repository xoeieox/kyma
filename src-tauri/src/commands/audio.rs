use crate::audio::{self, AudioBuffer, SendStream, CHUNK_DURATION_SECS, OVERLAP_SECS, SAMPLE_RATE};
use crate::commands::search::search_world_inner;
use crate::db::{self, DbState};
use crate::models::SessionEntry;
use crate::surfacing::SurfacingState;
use log::{debug, error, info, warn};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

#[derive(Serialize, Clone)]
pub struct ModelStatus {
    pub downloaded: bool,
    pub size_bytes: u64,
    pub path: String,
}

#[tauri::command]
pub fn get_model_status(
    audio_state: tauri::State<'_, audio::AudioState>,
) -> Result<ModelStatus, String> {
    let path = &audio_state.model_path;
    Ok(ModelStatus {
        downloaded: audio::model::model_exists(path),
        size_bytes: audio::model::model_size(path),
        path: path.to_string_lossy().to_string(),
    })
}

#[tauri::command]
pub async fn download_model(
    audio_state: tauri::State<'_, audio::AudioState>,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    let path = audio_state.model_path.clone();
    if audio::model::model_exists(&path) {
        return Ok(());
    }
    audio::model::download_model(&path, &app_handle).await
}

#[tauri::command]
pub fn is_recording(
    audio_state: tauri::State<'_, audio::AudioState>,
) -> Result<bool, String> {
    let recording = audio_state
        .is_recording
        .lock()
        .map_err(|e| e.to_string())?;
    Ok(*recording)
}

#[tauri::command]
pub async fn start_recording(
    session_id: String,
    db_state: tauri::State<'_, DbState>,
    audio_state: tauri::State<'_, audio::AudioState>,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    // Check not already recording.
    // Note: there is a TOCTOU window between this check and the `is_recording`
    // write at the end of this function. This is acceptable because the single
    // Record button in the UI is disabled while a recording is in progress,
    // making a true concurrent double-call impossible in practice.
    {
        let recording = audio_state.is_recording.lock().map_err(|e| e.to_string())?;
        if *recording {
            return Err("Already recording".into());
        }
    }

    // Verify session exists and is active
    {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let session = db::get_session(conn, &session_id)?
            .ok_or("Session not found")?;
        if session.status != "active" {
            return Err("Session is not active".into());
        }
    }

    // Check model exists
    if !audio::model::model_exists(&audio_state.model_path) {
        return Err("Whisper model not downloaded. Please download it first.".into());
    }

    // Lazy-load whisper context off the async executor (load_context blocks ~2-3s).
    {
        let needs_load = audio_state
            .whisper_ctx
            .lock()
            .map_err(|e| e.to_string())?
            .is_none();

        if needs_load {
            info!("[audio] loading whisper context (spawn_blocking)...");
            let model_path = audio_state.model_path.clone();
            let ctx = tokio::task::spawn_blocking(move || {
                audio::transcribe::load_context(&model_path)
            })
            .await
            .map_err(|e| format!("Whisper load task panicked: {}", e))??;

            let mut ctx_lock = audio_state.whisper_ctx.lock().map_err(|e| e.to_string())?;
            // A concurrent call could have beaten us here; only store if still empty.
            if ctx_lock.is_none() {
                *ctx_lock = Some(Arc::new(ctx));
            }
            info!("[audio] whisper context loaded");
        }
    }

    let whisper_ctx = audio_state
        .whisper_ctx
        .lock()
        .map_err(|e| e.to_string())?
        .as_ref()
        .ok_or("Whisper context not loaded")?
        .clone();

    // Create shared resources
    let buffer: AudioBuffer = Arc::new(Mutex::new(VecDeque::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    // Start audio capture
    let stream = audio::capture::start_capture(buffer.clone())?;

    // Spawn whisper inference thread
    let whisper_buffer = buffer.clone();
    let whisper_stop = stop.clone();
    let whisper_ctx_clone = whisper_ctx.clone();
    let overlap_samples = (OVERLAP_SECS * SAMPLE_RATE as f32) as usize;

    std::thread::Builder::new()
        .name("whisper-inference".into())
        .spawn(move || {
            info!("[audio::whisper] inference thread started");
            let mut overlap: Vec<f32> = Vec::new();

            while !whisper_stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs_f32(CHUNK_DURATION_SECS));

                if whisper_stop.load(Ordering::Relaxed) {
                    break;
                }

                // Drain buffer
                let samples: Vec<f32> = {
                    let mut buf = match whisper_buffer.lock() {
                        Ok(b) => b,
                        Err(_) => continue,
                    };
                    buf.drain(..).collect()
                };

                if samples.is_empty() {
                    continue;
                }

                // Prepend overlap from previous chunk
                let mut audio_chunk = Vec::with_capacity(overlap.len() + samples.len());
                audio_chunk.extend_from_slice(&overlap);
                audio_chunk.extend_from_slice(&samples);

                // Save overlap for next chunk
                let overlap_start = if audio_chunk.len() > overlap_samples {
                    audio_chunk.len() - overlap_samples
                } else {
                    0
                };
                overlap = audio_chunk[overlap_start..].to_vec();

                // Transcribe
                match audio::transcribe::transcribe(&whisper_ctx_clone, &audio_chunk) {
                    Ok(Some(text)) => {
                        if tx.send(text).is_err() {
                            debug!("[audio::whisper] receiver dropped, stopping");
                            break;
                        }
                    }
                    Ok(None) => {} // silence or empty
                    Err(e) => {
                        warn!("[audio::whisper] transcription error: {}", e);
                    }
                }
            }

            // Final drain
            let remaining: Vec<f32> = {
                let mut buf = match whisper_buffer.lock() {
                    Ok(b) => b,
                    Err(_) => return,
                };
                buf.drain(..).collect()
            };
            if !remaining.is_empty() {
                let mut final_chunk = overlap;
                final_chunk.extend_from_slice(&remaining);
                if let Ok(Some(text)) = audio::transcribe::transcribe(&whisper_ctx_clone, &final_chunk) {
                    let _ = tx.send(text);
                }
            }

            info!("[audio::whisper] inference thread exiting");
        })
        .map_err(|e| format!("Failed to spawn whisper thread: {}", e))?;

    // Spawn tokio receiver task for DB insertion + event emission
    let recv_session_id = session_id.clone();
    let recv_app = app_handle.clone();

    let receiver_handle = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            debug!("[audio::receiver] got transcription: {:?}", text);

            let db_state = recv_app.state::<DbState>();

            // Clone text before it's moved into the session entry
            let search_text = text.clone();

            // Insert as session entry
            let entry_id = uuid::Uuid::new_v4().to_string();
            let now = chrono::Utc::now().to_rfc3339();

            let sort_order = {
                let world_db = match db_state.world_db.lock() {
                    Ok(db) => db,
                    Err(e) => {
                        error!("[audio::receiver] db lock error: {}", e);
                        continue;
                    }
                };
                let conn = match world_db.as_ref() {
                    Some(c) => c,
                    None => continue,
                };
                match db::get_max_sort_order(conn, &recv_session_id) {
                    Ok(max) => max + 1,
                    Err(_) => 0,
                }
            };

            let entry = SessionEntry {
                id: entry_id,
                session_id: recv_session_id.clone(),
                content: text,
                tag: "transcription".into(),
                custom_tag: None,
                sort_order,
                created_at: now,
            };

            {
                let world_db = match db_state.world_db.lock() {
                    Ok(db) => db,
                    Err(e) => {
                        error!("[audio::receiver] db lock error: {}", e);
                        continue;
                    }
                };
                let conn = match world_db.as_ref() {
                    Some(c) => c,
                    None => continue,
                };
                if let Err(e) = db::insert_session_entry(conn, &entry) {
                    error!("[audio::receiver] insert error: {}", e);
                    continue;
                }
            }

            let _ = recv_app.emit("transcription-entry", &entry);

            // Surfacing: search world cards with transcript text and update pool
            let surfacing_state = recv_app.state::<SurfacingState>();
            let (cards, edges) = {
                let world_db = match db_state.world_db.lock() {
                    Ok(db) => db,
                    Err(e) => {
                        error!("[audio::surfacing] db lock error: {}", e);
                        continue;
                    }
                };
                let conn = match world_db.as_ref() {
                    Some(c) => c,
                    None => continue,
                };
                match (db::list_world_cards(conn), db::list_world_edges(conn)) {
                    (Ok(c), Ok(e)) => (c, e),
                    _ => continue,
                }
            };

            let search_results = search_world_inner(&search_text, &cards, &edges);
            if !search_results.is_empty() || {
                let pool = surfacing_state.pool.lock().unwrap();
                !pool.is_empty()
            } {
                let snapshot = {
                    let mut pool = surfacing_state.pool.lock().unwrap();
                    pool.update(&search_results)
                };
                let _ = recv_app.emit("surfaced-cards", &snapshot);
            }
        }
        debug!("[audio::receiver] channel closed, exiting");
    });

    // Store handles in AudioState
    {
        let mut rec = audio_state.is_recording.lock().map_err(|e| e.to_string())?;
        *rec = true;
    }
    {
        let mut sig = audio_state.stop_signal.lock().map_err(|e| e.to_string())?;
        *sig = Some(stop);
    }
    {
        let mut sh = audio_state.stream_handle.lock().map_err(|e| e.to_string())?;
        *sh = Some(SendStream(stream));
    }
    {
        let mut sid = audio_state.session_id.lock().map_err(|e| e.to_string())?;
        *sid = Some(session_id);
    }
    {
        let mut rh = audio_state.receiver_handle.lock().map_err(|e| e.to_string())?;
        *rh = Some(receiver_handle);
    }

    info!("[audio] recording started");
    Ok(())
}

#[tauri::command]
pub fn stop_recording(
    audio_state: tauri::State<'_, audio::AudioState>,
) -> Result<(), String> {
    do_stop_recording(&audio_state)
}

/// Internal stop function, also callable from end_session.
pub fn do_stop_recording(
    audio_state: &audio::AudioState,
) -> Result<(), String> {
    let was_recording = {
        let recording = audio_state.is_recording.lock().map_err(|e| e.to_string())?;
        *recording
    };

    if !was_recording {
        return Ok(());
    }

    info!("[audio] stopping recording...");

    // Signal stop
    if let Ok(mut sig) = audio_state.stop_signal.lock() {
        if let Some(stop) = sig.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    // Drop the cpal stream (stops audio capture)
    if let Ok(mut sh) = audio_state.stream_handle.lock() {
        *sh = None;
    }

    // Detach the receiver task without aborting it. The inference thread performs
    // a final drain after seeing the stop signal, then drops `tx`. Once `tx` is
    // dropped the channel closes, `rx.recv()` returns None, and the receiver task
    // exits on its own — ensuring the last transcription chunk reaches the DB.
    if let Ok(mut rh) = audio_state.receiver_handle.lock() {
        rh.take(); // drops JoinHandle, detaches task (does not cancel it)
    }

    // Clear state
    if let Ok(mut rec) = audio_state.is_recording.lock() {
        *rec = false;
    }
    if let Ok(mut sid) = audio_state.session_id.lock() {
        *sid = None;
    }

    info!("[audio] recording stopped");
    Ok(())
}

#[tauri::command]
pub fn reset_surfacing(
    surfacing_state: tauri::State<'_, SurfacingState>,
) -> Result<(), String> {
    let mut pool = surfacing_state.pool.lock().map_err(|e| e.to_string())?;
    pool.clear();
    info!("[audio] surfacing pool reset");
    Ok(())
}
