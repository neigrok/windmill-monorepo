use std::time::Duration;

use axum::http::StatusCode;
use serde::Serialize;
use sync_core::id::ReplicaId;
use sync_server::errors::{AdapterReport, SessionReplicaFault};
use sync_server::ports::principal::{SessionId, SessionReplicas};
use url::Url;

use crate::config::{PlatformConfig, Secret};

// The platform's record of the replica each session last pushed roadmap as (roadmap-service.md §8.2).
pub struct PlatformSessionReplicas {
    client: reqwest::Client,
    base: Url,
    secret: Secret,
}

impl PlatformSessionReplicas {
    pub const ADAPTER: &str = "platform";
    pub const DOOR: &str = "PUT /internal/sessions/{sid}/replicas/roadmap";

    pub const DEADLINE: Duration = Duration::from_secs(2);

    pub fn new(config: &PlatformConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder().timeout(Self::DEADLINE).build()?;

        Ok(Self {
            client,
            base: config.url().clone(),
            secret: config.secret().clone(),
        })
    }

    pub fn session_url(&self, session: &SessionId) -> Url {
        let mut url = self.base.clone();
        url.set_path("/");
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.extend([
                "internal",
                "sessions",
                session.as_str(),
                "replicas",
                "roadmap",
            ]);
        }
        url
    }
}

impl SessionReplicas for PlatformSessionReplicas {
    async fn record(
        &self,
        session: &SessionId,
        replica: &ReplicaId,
    ) -> Result<(), SessionReplicaFault> {
        let door = Self::DOOR;
        let report = |detail: String| {
            SessionReplicaFault::Adapter(AdapterReport::new(Self::ADAPTER, &detail))
        };

        let request = ReplicaOut {
            replica: replica.as_str(),
        };
        let response = self
            .client
            .put(self.session_url(session))
            .bearer_auth(self.secret.expose())
            .json(&request)
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) if error.is_timeout() => {
                let deadline = Self::DEADLINE.as_millis();
                return Err(report(format!(
                    "{door} did not answer within {deadline} ms"
                )));
            }
            Err(_) => return Err(report(format!("{door} could not be reached"))),
        };

        let status = response.status();
        if status != StatusCode::NO_CONTENT && status != StatusCode::OK {
            return Err(report(format!("{door} answered {}", status.as_u16())));
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct ReplicaOut<'a> {
    replica: &'a str,
}
