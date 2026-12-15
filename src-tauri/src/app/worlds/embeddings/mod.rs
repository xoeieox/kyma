//! Local text embeddings (fastembed), behind the `embeddings` feature.

use std::sync::Mutex;

#[cfg(feature = "embeddings")]
use fastembed::{EmbeddingModel, InitOptions, TextEmbedding};
#[cfg(not(feature = "embeddings"))]
pub struct TextEmbedding;

#[cfg(not(feature = "embeddings"))]
impl TextEmbedding {
    fn embed(&mut self, _texts: Vec<String>, _batch: Option<usize>) -> Result<Vec<Vec<f32>>, String> {
        unreachable!("ensure_loaded always errors without the embeddings feature")
    }
}
#[cfg(feature = "embeddings")]
use log::{info, warn};

/// Lazy-initialized text embedder. The first call to `embed`/`embed_batch`
/// downloads and loads the model (BAAI/bge-small-en-v1.5, 384-dim, ~33MB).
/// Subsequent calls reuse the in-memory model.
pub struct EmbeddingState {
    model: Mutex<Option<TextEmbedding>>,
}

impl EmbeddingState {
    pub fn new() -> Self {
        Self { model: Mutex::new(None) }
    }

    #[cfg(not(feature = "embeddings"))]
    fn ensure_loaded<'a>(
        &'a self,
        _guard: &'a mut std::sync::MutexGuard<'_, Option<TextEmbedding>>,
    ) -> Result<&'a mut TextEmbedding, String> {
        Err("Local embeddings are not included in this build (built without the `embeddings` feature).".to_string())
    }

    #[cfg(feature = "embeddings")]
    fn ensure_loaded<'a>(
        &'a self,
        guard: &'a mut std::sync::MutexGuard<'_, Option<TextEmbedding>>,
    ) -> Result<&'a mut TextEmbedding, String> {
        if guard.is_none() {
            info!("[embeddings] loading bge-small-en-v1.5 (first use)");
            let model = TextEmbedding::try_new(
                InitOptions::new(EmbeddingModel::BGESmallENV15)
                    .with_show_download_progress(false),
            ).map_err(|e| {
                warn!("[embeddings] init failed: {}", e);
                format!(
                    "Failed to load local embedding model (BAAI/bge-small-en-v1.5, ~33MB). \
                     First use downloads from HuggingFace and requires network access. \
                     Underlying error: {}",
                    e
                )
            })?;
            **guard = Some(model);
        }
        Ok(guard.as_mut().unwrap())
    }

    pub fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        let mut guard = self.model.lock().map_err(|e| e.to_string())?;
        let model = self.ensure_loaded(&mut guard)?;
        let mut out = model.embed(vec![text.to_string()], None)
            .map_err(|e| format!("embed failed: {}", e))?;
        out.pop().ok_or_else(|| "embed returned no rows".to_string())
    }

    #[allow(dead_code)]
    pub fn embed_batch(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut guard = self.model.lock().map_err(|e| e.to_string())?;
        let model = self.ensure_loaded(&mut guard)?;
        model.embed(texts.to_vec(), None)
            .map_err(|e| format!("embed_batch failed: {}", e))
    }
}

impl Default for EmbeddingState {
    fn default() -> Self { Self::new() }
}
