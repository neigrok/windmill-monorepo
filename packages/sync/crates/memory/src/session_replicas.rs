use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use sync_core::id::ReplicaId;
use sync_server::errors::SessionReplicaFault;
use sync_server::ports::principal::{SessionId, SessionReplicas};

// The replica each session last pushed as, held in memory.
#[derive(Default)]
pub struct MemorySessionReplicas {
    replicas: Mutex<BTreeMap<SessionId, ReplicaId>>,
}

impl MemorySessionReplicas {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn replica(&self, session: &SessionId) -> Option<ReplicaId> {
        self.replicas.lock().unwrap_or_else(PoisonError::into_inner).get(session).copied()
    }
}

impl SessionReplicas for MemorySessionReplicas {
    async fn record(
        &self,
        session: &SessionId,
        replica: &ReplicaId,
    ) -> Result<(), SessionReplicaFault> {
        let mut replicas = self.replicas.lock().unwrap_or_else(PoisonError::into_inner);
        replicas.insert(session.clone(), *replica);
        Ok(())
    }
}
