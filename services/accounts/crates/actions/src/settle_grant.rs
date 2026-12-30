use domain::batch::Batch;
use domain::period_grant::{GrantAnswer, GrantStep, PeriodGrant};
use uuid::Uuid;

use crate::action::{Action, AttemptError, Workbench};

pub struct AnsweredGrant {
    pub period: Uuid,
    pub step: GrantStep,
    pub answer: GrantAnswer,
}

// Writes what the AI service answered, whatever the grant has come to meanwhile: a refund or an erasure may have moved it.
pub struct SettleGrant {
    workbench: Workbench,
}

impl SettleGrant {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SettleGrant {
    type Input = AnsweredGrant;
    // None once nothing of it is left to keep.
    type Outcome = Option<PeriodGrant>;

    async fn attempt(&self, answered: &AnsweredGrant) -> Result<Option<PeriodGrant>, AttemptError> {
        let database = &self.workbench.database;
        let Some(standing) = database.period_grants().find(answered.period).await? else {
            return Ok(None);
        };

        let now = self.workbench.clock.now();
        let grant = standing.answered(answered.step, &answered.answer, now);
        let mut batch = Batch::new();
        if grant.is_over() {
            batch.remove_grant(grant);
            database.commit(&batch, now).await?;
            return Ok(None);
        }

        batch.save_grant(grant.clone());
        database.commit(&batch, now).await?;
        Ok(Some(grant))
    }
}
