use std::time::Duration;

use echoes::answers::Refusal;
use echoes::ports::Embedder;
use echoes::retrieval::Embedding;
use echoes::versions::EmbedVersion;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::echo_models::EchoModels;

// Windmill's own embedder, which is asked without a pass and costs nothing.

impl EchoModels {
    pub const HEALTH_DEADLINE: Duration = Duration::from_secs(30);
    // A cold one loads its weights before it answers.
    pub const EMBED_DEADLINE: Duration = Duration::from_secs(120);
    // As many texts as it takes at once.
    pub const MOST_TEXTS: usize = 512;
}

#[derive(Deserialize)]
struct HealthIn {
    status: String,
    version: String,
}

#[derive(Serialize)]
struct EmbedOut<'a> {
    passages: &'a [&'a str],
}

#[derive(Deserialize)]
struct EmbedIn {
    version: String,
    vectors: Vec<Vec<f32>>,
}

impl Embedder for EchoModels {
    // One that still loads its weights answers `503` and names its version already.
    async fn version(&self) -> Result<EmbedVersion, Refusal> {
        let asked = self
            .client
            .get(EchoModels::url(&self.embedder, "/health"))
            .timeout(EchoModels::HEALTH_DEADLINE);

        let answer = asked.send().await.map_err(|_| Refusal::EmbedderFailed)?;
        let health: HealthIn = answer.json().await.map_err(|_| Refusal::EmbedderFailed)?;

        match health.status.as_str() {
            "ready" | "loading" => Ok(EmbedVersion::new(&health.version)),
            _ => Err(Refusal::EmbedderFailed),
        }
    }

    async fn embed(
        &self,
        version: &EmbedVersion,
        texts: &[&str],
    ) -> Result<Vec<Embedding>, Refusal> {
        let mut embeddings: Vec<Embedding> = Vec::with_capacity(texts.len());

        for passages in texts.chunks(EchoModels::MOST_TEXTS) {
            let asked = self
                .client
                .post(EchoModels::url(&self.embedder, "/embed"))
                .timeout(EchoModels::EMBED_DEADLINE)
                .json(&EmbedOut { passages });
            let answer = asked.send().await.map_err(|_| Refusal::EmbedderFailed)?;

            let status = answer.status();
            if status != StatusCode::OK {
                tracing::warn!(status = status.as_u16(), "the embedder placed no passage");
            }
            match status {
                StatusCode::OK => {}
                // A passage too long for it is the page's own fault.
                StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE => {
                    return Err(Refusal::Unusable);
                }
                _ => return Err(Refusal::EmbedderFailed),
            }

            let placed: EmbedIn = answer.json().await.map_err(|_| Refusal::EmbedderFailed)?;
            if placed.version != version.as_str() || placed.vectors.len() != passages.len() {
                return Err(Refusal::EmbedderFailed);
            }
            for vector in placed.vectors {
                embeddings.push(Embedding::new(vector).map_err(|_| Refusal::EmbedderFailed)?);
            }
        }

        // Vectors of two widths are of two models, and an empty one is near nothing.
        let width = embeddings.first().map_or(0, |embedding| embedding.components().len());
        let is_even = embeddings.iter().all(|embedding| embedding.components().len() == width);
        if !is_even || (width == 0 && !texts.is_empty()) {
            return Err(Refusal::EmbedderFailed);
        }
        Ok(embeddings)
    }
}
