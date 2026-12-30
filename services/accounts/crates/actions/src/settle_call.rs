use domain::batch::Batch;
use domain::owed_call::{DoorAnswer, OwedCall, Settlement};

use crate::action::{Action, AttemptError, Workbench};

pub struct AnsweredCall {
    pub call: OwedCall,
    pub answer: DoorAnswer,
}

// Writes what an answer makes of a claimed call. False where the call moved meanwhile, and what replaced it is told anew.
pub struct SettleCall {
    workbench: Workbench,
}

impl SettleCall {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for SettleCall {
    type Input = AnsweredCall;
    type Outcome = bool;

    async fn attempt(&self, answered: &AnsweredCall) -> Result<bool, AttemptError> {
        let database = &self.workbench.database;
        let standing = database.owed_calls().find(answered.call.id()).await?;
        let Some(standing) = standing.filter(|standing| *standing == answered.call) else {
            return Ok(false);
        };

        let now = self.workbench.clock.now();
        let mut batch = Batch::new();
        match standing.clone().settle(&answered.answer, now) {
            Settlement::Forgotten => batch.remove_call(standing),
            Settlement::Kept(call) => batch.save_call(call),
        }
        database.commit(&batch, now).await?;

        Ok(true)
    }
}
