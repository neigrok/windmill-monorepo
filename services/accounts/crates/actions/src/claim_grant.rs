use domain::batch::Batch;
use domain::period_grant::PeriodGrant;

use crate::action::{Action, AttemptError, Workbench};

// Takes a grant to bring it to the AI service. None where it moved since it was read.
pub struct ClaimGrant {
    workbench: Workbench,
}

impl ClaimGrant {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ClaimGrant {
    type Input = PeriodGrant;
    type Outcome = Option<PeriodGrant>;

    async fn attempt(&self, grant: &PeriodGrant) -> Result<Option<PeriodGrant>, AttemptError> {
        let database = &self.workbench.database;
        let standing = database.period_grants().find(grant.period()).await?;
        let Some(standing) = standing.filter(|standing| standing == grant) else {
            return Ok(None);
        };

        let now = self.workbench.clock.now();
        let claimed = standing.claimed(now);
        let mut batch = Batch::new();
        batch.save_grant(claimed.clone());
        database.commit(&batch, now).await?;

        Ok(Some(claimed))
    }
}
