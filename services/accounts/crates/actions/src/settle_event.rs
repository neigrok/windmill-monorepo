use domain::batch::Batch;
use domain::telemetry::{Hearing, UntoldEvent};

use crate::action::{Action, AttemptError, Workbench};

pub struct AnsweredEvent {
    pub key: String,
    pub hearing: Hearing,
}

// Writes what analytics answered to one of the service's own events.
pub struct SettleEvent {
    workbench: Workbench,
}

impl SettleEvent {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SettleEvent {
    type Input = AnsweredEvent;
    // None where it went meanwhile, with its account or by its age.
    type Outcome = Option<UntoldEvent>;

    async fn attempt(&self, answered: &AnsweredEvent) -> Result<Option<UntoldEvent>, AttemptError> {
        let database = &self.workbench.database;
        let Some(untold) = database.events().find_untold_by_key(&answered.key).await? else {
            return Ok(None);
        };

        let now = self.workbench.clock.now();
        let settled = untold.answered(answered.hearing, now);
        let mut batch = Batch::new();
        batch.save_told_event(settled.clone());
        database.commit(&batch, now).await?;
        Ok(Some(settled))
    }
}
