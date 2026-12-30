use domain::batch::Batch;
use domain::owed::ProductService;
use domain::session::{ReplicaId, SessionId};

use crate::action::{Action, AttemptError, Workbench};

pub struct PushedReplica {
    pub session: SessionId,
    pub service: ProductService,
    pub replica: ReplicaId,
}

// Keeps which replica a session last pushed a product for. False where the session has ended.
pub struct RecordReplica {
    workbench: Workbench,
}

impl RecordReplica {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RecordReplica {
    type Input = PushedReplica;
    type Outcome = bool;

    async fn attempt(&self, pushed: &PushedReplica) -> Result<bool, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let session = database.sessions().find(pushed.session).await?;
        let Some(session) = session.filter(|session| session.is_live(now)) else {
            return Ok(false);
        };

        if let Some(session) = session.pushed(pushed.service, &pushed.replica) {
            let mut batch = Batch::new();
            batch.save_session(session);
            database.commit(&batch, now).await?;
        }
        Ok(true)
    }
}
