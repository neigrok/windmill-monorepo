use domain::batch::Batch;
use domain::feedback::Feedback;

use crate::action::{Action, AttemptError, Workbench};

pub struct RecordFeedback {
    workbench: Workbench,
}

impl RecordFeedback {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for RecordFeedback {
    type Input = Feedback;
    type Outcome = ();

    async fn attempt(&self, feedback: &Feedback) -> Result<(), AttemptError> {
        let mut batch = Batch::new();
        batch.hold_accounts(feedback.account().into_iter().collect());
        batch.record_feedback(feedback.clone());

        let now = self.workbench.clock.now();
        self.workbench.database.commit(&batch, now).await?;
        Ok(())
    }
}
