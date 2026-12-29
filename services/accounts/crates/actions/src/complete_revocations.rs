use domain::batch::Batch;
use domain::owed_call::CallKind;

use crate::action::{Action, AttemptError, Workbench};

// Drops the credentials whose end every product service has heard of, with the calls that told it.
pub struct CompleteRevocations {
    workbench: Workbench,
}

impl CompleteRevocations {
    const MOST_AT_ONCE: i64 = 100;

    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CompleteRevocations {
    type Input = ();
    type Outcome = ();

    async fn attempt(&self, _: &()) -> Result<(), AttemptError> {
        let database = &self.workbench.database;
        let heard = database
            .owed_calls()
            .find_heard(CallKind::RevokeCredential, Self::MOST_AT_ONCE)
            .await?;
        if heard.is_empty() {
            return Ok(());
        }

        let mut batch = Batch::new();
        for call in heard {
            batch.drop_credential(call.target().to_owned());
            batch.remove_call(call);
        }
        database.commit(&batch, self.workbench.clock.now()).await?;
        Ok(())
    }
}
