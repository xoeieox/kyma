use log::{debug, info};
use std::path::{Path, PathBuf};
use tauri::Emitter;

const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin";

/// Resolve the path where the whisper model should live.
pub fn model_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("models").join("ggml-small.bin")
}

/// Check if the model file exists.
pub fn model_exists(path: &Path) -> bool {
    path.exists() && path.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Model file size in bytes (0 if missing).
pub fn model_size(path: &Path) -> u64 {
    path.metadata().map(|m| m.len()).unwrap_or(0)
}

/// Download the whisper small model, emitting progress events.
pub async fn download_model(
    path: &Path,
    app_handle: &tauri::AppHandle,
) -> Result<(), String> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    info!("[audio::model] downloading whisper model to {:?}", path);

    // Ensure parent directory exists (non-blocking)
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Failed to create models directory: {}", e))?;
    }

    let tmp_path = path.with_extension("bin.tmp");

    let response = reqwest::get(MODEL_URL)
        .await
        .map_err(|e| format!("Failed to start model download: {}", e))?;

    let total_size = response.content_length().unwrap_or(0);
    debug!("[audio::model] total size: {} bytes", total_size);

    // Use async file I/O so the executor thread is not blocked during writes
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| format!("Failed to create temp file: {}", e))?;

    let mut downloaded: u64 = 0;
    let mut stream = response.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download error: {}", e))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Write error: {}", e))?;
        downloaded += chunk.len() as u64;

        if total_size > 0 {
            let percent = (downloaded as f64 / total_size as f64 * 100.0) as f32;
            let _ = app_handle.emit("model-download-progress", percent);
        }
    }

    // Flush and close before atomic rename
    file.flush()
        .await
        .map_err(|e| format!("Flush error: {}", e))?;
    drop(file);

    // Atomic rename: tmp → final (non-blocking)
    tokio::fs::rename(&tmp_path, path)
        .await
        .map_err(|e| format!("Failed to finalize model file: {}", e))?;

    info!("[audio::model] download complete ({} bytes)", downloaded);
    Ok(())
}
