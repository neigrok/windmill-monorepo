use std::sync::Arc;

use domain::period_grant::{GrantAnswer, GrantStep, GrantsDoor, PeriodGrant};

use crate::action::{Action, ActionError, Workbench};
use crate::claim_grant::ClaimGrant;
use crate::settle_grant::{AnsweredGrant, SettleGrant};

#[derive(Debug)]
pub struct BroughtGrant {
    // The last step taken, and its answer.
    pub step: GrantStep,
    pub answer: GrantAnswer,
    // None once nothing of it is left to keep.
    pub grant: Option<PeriodGrant>,
}

// Claims a grant, brings it to the AI service and settles it by the answer. One whose teller died comes due again.
pub struct BringGrant<D> {
    workbench: Workbench,
    door: Arc<D>,
}

impl<D: GrantsDoor> BringGrant<D> {
    pub fn new(workbench: Workbench, door: Arc<D>) -> Self {
        Self { workbench, door }
    }

    // None where it moved since it was read.
    pub async fn bring(&self, due: &PeriodGrant) -> Result<Option<BroughtGrant>, ActionError> {
        let Some(claimed) = ClaimGrant::new(self.workbench.clone()).run(due).await? else {
            return Ok(None);
        };

        let mut step = claimed.first_step();
        let mut answer = self.door.bring(step, &claimed).await;
        while let Some(next) = PeriodGrant::step_after(step, &answer) {
            step = next;
            answer = self.door.bring(step, &claimed).await;
        }

        let answered = AnsweredGrant {
            period: claimed.period(),
            step,
            answer,
        };
        let grant = SettleGrant::new(self.workbench.clone()).run(&answered).await?;
        Ok(Some(BroughtGrant {
            step,
            answer: answered.answer,
            grant,
        }))
    }
}
