use std::sync::Arc;

use domain::owed_call::{DoorAnswer, OwedCall, ProductDoors};

use crate::action::{Action, ActionError, Workbench};
use crate::claim_call::ClaimCall;
use crate::settle_call::{AnsweredCall, SettleCall};

// A call that was told, as it stood then, and whether its answer still found it so.
#[derive(Debug)]
pub struct ToldCall {
    pub call: OwedCall,
    pub answer: DoorAnswer,
    pub is_settled: bool,
}

impl ToldCall {
    // The copy a plant made, which only its service's yes names.
    pub fn copy(self) -> Option<String> {
        match self.answer {
            DoorAnswer::Answered {
                status: 200, tree, ..
            } => tree,
            DoorAnswer::Answered { .. } | DoorAnswer::Unanswered(_) => None,
        }
    }
}

// Claims a call, tells its service and settles it by the answer. A teller that dies between leaves it to come due again.
pub struct TellCall<D> {
    workbench: Workbench,
    doors: Arc<D>,
}

impl<D: ProductDoors> TellCall<D> {
    pub fn new(workbench: Workbench, doors: Arc<D>) -> Self {
        Self { workbench, doors }
    }

    // None where another teller has it.
    pub async fn tell(&self, due: &OwedCall) -> Result<Option<ToldCall>, ActionError> {
        let Some(call) = ClaimCall::new(self.workbench.clone()).run(due).await? else {
            return Ok(None);
        };

        let answer = self.doors.call(&call).await;

        let answered = AnsweredCall { call, answer };
        let is_settled = SettleCall::new(self.workbench.clone()).run(&answered).await?;
        Ok(Some(ToldCall {
            call: answered.call,
            answer: answered.answer,
            is_settled,
        }))
    }
}
