use std::sync::Arc;
use std::time::Duration;

use actions::action::{Action, ActionError, Workbench};
use actions::settle_unbind::{AnsweredUnbind, SettleUnbind};
use domain::ledger::SubscriptionLedger;
use vendors::subscriptions::Subscriptions;

use crate::sweep::Sweep;

// Unbinds the subscriptions of accounts that were erased, until the ledger has.
pub struct OwedUnbinds {
    workbench: Workbench,
    ledger: Arc<Subscriptions>,
}

impl OwedUnbinds {
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench, ledger: Arc<Subscriptions>) -> Self {
        Self { workbench, ledger }
    }
}

impl Sweep for OwedUnbinds {
    const PERIOD: Duration = Duration::from_secs(10);
    const WORK: &str = "the unbinds owed to the subscriptions' ledger";

    // No account is in a line.
    async fn pass(&self) -> Result<(), ActionError> {
        let operation = "accounts.owed subscriptions unbind";
        let now = self.workbench.clock.now();
        let unbinds = self.workbench.database.owed_unbinds();
        let due = unbinds.find_due(now, Self::MOST_AT_ONCE).await;

        for unbind in due.map_err(ActionError::Store)? {
            let answer = self.ledger.unbind(unbind.account()).await;

            let attempt = unbind.debt().attempts() + 1;
            let is_to_report = unbind.debt().is_to_report(self.workbench.clock.now());
            match &answer {
                Ok(()) => tracing::info!(operation, outcome = "ok", attempt),
                Err(fault) if is_to_report => {
                    tracing::error!(operation, outcome = "owed", answer = fault.0, attempt);
                }
                Err(fault) => {
                    tracing::warn!(operation, outcome = "owed", answer = fault.0, attempt);
                }
            }

            let is_done = answer.is_ok();
            let answered = AnsweredUnbind { unbind, is_done };
            SettleUnbind::new(self.workbench.clone()).run(&answered).await?;
        }
        Ok(())
    }
}
