use domain::account::AccountId;
use domain::batch::Batch;
use domain::session::SessionId;

use crate::action::{Action, AttemptError, Workbench};

pub struct OtherSessions {
    pub account: AccountId,
    pub kept: SessionId,
}

pub struct EndOtherSessions {
    workbench: Workbench,
}

impl EndOtherSessions {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for EndOtherSessions {
    type Input = OtherSessions;
    type Outcome = ();

    async fn attempt(&self, others: &OtherSessions) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let sessions = database.sessions().find_by_account(others.account).await?;

        let mut batch = Batch::new();
        for session in sessions {
            if session.id() != others.kept {
                batch.end_session(session);
            }
        }
        database.commit(&batch, self.workbench.clock.now()).await?;

        Ok(())
    }
}
