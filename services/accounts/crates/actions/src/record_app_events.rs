use std::time::Duration;

use domain::batch::Batch;
use domain::telemetry::EventBatch;

use crate::action::{Action, AttemptError, Workbench};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    Recorded,
    // The sitting has told enough for a day.
    TooMany,
}

// Keeps what a person did in an app, under the account that was signed in.
pub struct RecordAppEvents {
    workbench: Workbench,
}

impl RecordAppEvents {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RecordAppEvents {
    type Input = EventBatch;
    type Outcome = RecordOutcome;

    async fn attempt(&self, events: &EventBatch) -> Result<RecordOutcome, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let told = database.events().count_after(events.session(), now.before(Self::DAY)).await?;
        if told >= EventBatch::MOST_A_DAY {
            return Ok(RecordOutcome::TooMany);
        }

        let mut batch = Batch::new();
        batch.hold_accounts(events.account().into_iter().collect());
        batch.record_app_events(events.clone());
        database.commit(&batch, now).await?;
        Ok(RecordOutcome::Recorded)
    }
}
