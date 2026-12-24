use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use axum::http::StatusCode;
use reqwest::Method;
use serde::Serialize;
use sync_core::id::ReplicaId;
use sync_server::errors::{AdapterReport, SessionReplicaFault};
use sync_server::ports::principal::{SessionId, SessionReplicas};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::task::JoinHandle;

use crate::credentials::platform_client::PlatformClient;
use crate::product::Product;

// What the platform's door answered a replica it was told: recorded, or the session is gone and holds none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Kept,
    SessionGone,
}

// The platform's record of the replica each session last pushed the product as.
pub struct PlatformSessionReplicas {
    product: Product,
    platform: Arc<PlatformClient>,
}

impl PlatformSessionReplicas {
    pub fn new(product: Product, platform: Arc<PlatformClient>) -> Self {
        Self { product, platform }
    }

    pub async fn record(
        &self,
        session: &SessionId,
        replica: &ReplicaId,
    ) -> Result<Recorded, SessionReplicaFault> {
        let door = format!(
            "PUT /internal/sessions/{{sid}}/replicas/{}",
            self.product.name()
        );
        let report = |detail: String| {
            SessionReplicaFault::Adapter(AdapterReport::new(PlatformClient::ADAPTER, &detail))
        };

        let request = ReplicaOut {
            replica: replica.as_str(),
        };
        let path = [
            "internal",
            "sessions",
            session.as_str(),
            "replicas",
            self.product.name(),
        ];
        let response = self.platform.request(Method::PUT, &path).json(&request).send().await;
        let response = match response {
            Ok(response) => response,
            Err(error) if error.is_timeout() => {
                let deadline = PlatformClient::DEADLINE.as_millis();
                return Err(report(format!(
                    "{door} did not answer within {deadline} ms"
                )));
            }
            Err(_) => return Err(report(format!("{door} could not be reached"))),
        };

        match response.status() {
            StatusCode::NO_CONTENT => Ok(Recorded::Kept),
            StatusCode::NOT_FOUND => Ok(Recorded::SessionGone),
            status => Err(report(format!("{door} answered {}", status.as_u16()))),
        }
    }
}

#[derive(Serialize)]
struct ReplicaOut<'a> {
    replica: &'a str,
}

// The replica each session was last recorded with, the oldest forgotten first past a bound.
#[derive(Default)]
pub struct RecordedReplicas {
    replicas: HashMap<SessionId, ReplicaId>,
    order: VecDeque<SessionId>,
}

impl RecordedReplicas {
    pub const MAX_SESSIONS: usize = 10_000;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn holds(&self, session: &SessionId, replica: &ReplicaId) -> bool {
        self.replicas.get(session) == Some(replica)
    }

    pub fn keep(&mut self, session: SessionId, replica: ReplicaId) {
        if self.replicas.insert(session.clone(), replica).is_none() {
            self.order.push_back(session);
        }
        while self.order.len() > Self::MAX_SESSIONS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.replicas.remove(&oldest);
        }
    }
}

// The engine's port: an answered push queues its session's replica and goes on; a full queue drops it with a warning.
pub struct ReplicaReports {
    sender: Sender<(SessionId, ReplicaId)>,
}

impl SessionReplicas for ReplicaReports {
    async fn record(
        &self,
        session: &SessionId,
        replica: &ReplicaId,
    ) -> Result<(), SessionReplicaFault> {
        match self.sender.try_send((session.clone(), *replica)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => tracing::warn!(
                session = session.as_str(),
                replica = replica.as_str(),
                "the session's replica was not reported: the reporter's queue is full"
            ),
            Err(TrySendError::Closed(_)) => tracing::warn!(
                session = session.as_str(),
                replica = replica.as_str(),
                "the session's replica was not reported: the reporter has stopped"
            ),
        }
        Ok(())
    }
}

// One task that tells the platform each session's replica, skipping one it last recorded.
pub struct ReplicaReporter {
    platform: PlatformSessionReplicas,
    recorded: RecordedReplicas,
}

impl ReplicaReporter {
    pub const QUEUE: usize = 1_024;

    pub fn new(platform: PlatformSessionReplicas) -> Self {
        Self {
            platform,
            recorded: RecordedReplicas::new(),
        }
    }

    // The engine's port and the task behind it, which ends once every port is dropped.
    pub fn start(self) -> (ReplicaReports, JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel(Self::QUEUE);
        let reporting = tokio::spawn(self.report(receiver));
        (ReplicaReports { sender }, reporting)
    }

    pub async fn report(mut self, mut receiver: Receiver<(SessionId, ReplicaId)>) {
        while let Some((session, replica)) = receiver.recv().await {
            if self.recorded.holds(&session, &replica) {
                continue;
            }

            match self.platform.record(&session, &replica).await {
                Ok(Recorded::Kept) => self.recorded.keep(session, replica),
                Ok(Recorded::SessionGone) => {}
                Err(fault) => {
                    tracing::warn!(session = session.as_str(), %fault, "a session's replica was not recorded")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_replicas_forget_the_oldest_session_past_the_bound() {
        let session = |n: usize| SessionId::new(&format!("s-{n}"));
        let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let other = ReplicaId::new("rp_00000000000000000000000000000002").unwrap();
        let mut recorded = RecordedReplicas::new();

        for n in 0..=RecordedReplicas::MAX_SESSIONS {
            recorded.keep(session(n), replica);
        }
        recorded.keep(session(1), other);

        let held = [
            recorded.holds(&session(0), &replica),
            recorded.holds(&session(1), &replica),
            recorded.holds(&session(1), &other),
            recorded.holds(&session(RecordedReplicas::MAX_SESSIONS), &replica),
        ];
        assert_eq!(held, [false, false, true, true]);
    }
}
