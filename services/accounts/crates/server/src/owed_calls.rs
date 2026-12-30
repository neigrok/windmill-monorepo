use std::sync::Arc;
use std::time::Duration;

use actions::action::{Action, ActionError, Workbench};
use actions::complete_erasures::CompleteErasures;
use actions::complete_revocations::CompleteRevocations;
use actions::tell_call::{TellCall, ToldCall};
use domain::account::AccountId;
use domain::owed::ProductService;
use domain::owed_call::{Lane, Verdict};
use domain::sign_in::ForkSource;
use storage::errors::StoreFault;
use tokio::task::JoinSet;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use vendors::product_doors::ProductClient;

// Tells the product services what they are owed: each second whatever is due, and a plant while its sign-in waits.
#[derive(Clone)]
pub struct OwedCalls {
    workbench: Workbench,
    doors: Arc<ProductClient>,
}

impl OwedCalls {
    const PERIOD: Duration = Duration::from_secs(1);
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench, doors: Arc<ProductClient>) -> Self {
        Self { workbench, doors }
    }

    // A call cut off by the stop comes due again once its claim has run out.
    pub async fn sweep(self, stop: CancellationToken) {
        let mut lanes = JoinSet::new();
        for service in ProductService::ALL {
            for lane in Lane::ALL {
                let calls = self.clone();
                lanes.spawn(async move {
                    loop {
                        sleep(Self::PERIOD).await;
                        if let Err(error) = calls.tell_due(service, lane).await {
                            Self::log_fault(&error);
                        }
                    }
                });
            }
        }

        stop.cancelled().await;
        lanes.shutdown().await;
    }

    async fn tell_due(&self, service: ProductService, lane: Lane) -> Result<(), ActionError> {
        let now = self.workbench.clock.now();
        let calls = self.workbench.database.owed_calls();
        let due = calls.find_due(service, lane, now, Self::MOST_AT_ONCE).await;

        let teller = TellCall::new(self.workbench.clone(), Arc::clone(&self.doors));
        for call in due.map_err(ActionError::Store)? {
            if let Some(told) = teller.tell(&call).await? {
                Self::log(&told);
            }
        }

        match lane {
            Lane::Prompt => CompleteRevocations::new(self.workbench.clone()).run(&()).await,
            Lane::Erasures => {
                let erased = CompleteErasures::new(self.workbench.clone()).run(&()).await?;
                if erased > 0 {
                    tracing::info!(
                        erased,
                        "accounts are erased everywhere, and their addresses free"
                    );
                }
                Ok(())
            }
            Lane::Plants => Ok(()),
        }
    }

    // The copy a sign-in brought, where it was made in time. Otherwise the sweep goes on asking for it.
    pub async fn plant(&self, account: AccountId, source: &ForkSource) -> Option<String> {
        let owed = self.workbench.database.owed_calls().find_plant(account, source).await;
        let owed = owed.inspect_err(|fault| Self::log_fault(&ActionError::Store(fault.clone())));
        let owed = owed.ok()?.filter(|plant| plant.is_untouched())?;

        let teller = TellCall::new(self.workbench.clone(), Arc::clone(&self.doors));
        let told = teller.tell(&owed).await.inspect_err(Self::log_fault).ok()??;
        Self::log(&told);
        told.copy()
    }

    // One line for each call told. No id, name or secret is in it.
    fn log(told: &ToldCall) {
        let operation = format!(
            "accounts.owed {} {}",
            told.call.service().name(),
            told.call.kind().name()
        );
        let answer = told.answer.word();
        let code = told.answer.code().unwrap_or_default();
        let attempt = told.call.attempts() + 1;
        let is_settled = told.is_settled;

        match (told.call.verdict(&told.answer), code) {
            // A plant that ends with no copy is a fault of ours, or a copy its person never gets.
            (Verdict::Done, "fork-failed") | (Verdict::Fault, _) => {
                tracing::error!(
                    operation,
                    outcome = "fault",
                    answer,
                    code,
                    attempt,
                    is_settled
                );
            }
            (Verdict::Stopped, _) => {
                tracing::error!(
                    operation,
                    outcome = "stopped",
                    answer,
                    code,
                    attempt,
                    is_settled
                );
            }
            (Verdict::Done, "source-moved" | "copy-gone") => {
                tracing::warn!(
                    operation,
                    outcome = "refused",
                    answer,
                    code,
                    attempt,
                    is_settled
                );
            }
            (Verdict::Transient, _) => {
                tracing::warn!(
                    operation,
                    outcome = "transient",
                    answer,
                    code,
                    attempt,
                    is_settled
                );
            }
            (Verdict::Done, _) => {
                tracing::info!(operation, outcome = "ok", answer, code, attempt, is_settled);
            }
        }
    }

    // A pass that failed begins again in a second, so only what will not pass by itself is a fault.
    fn log_fault(error: &ActionError) {
        match error {
            ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable) => {
                tracing::warn!(%error, "the owed calls wait for the database");
            }
            ActionError::Store(StoreFault::Refused { .. } | StoreFault::Unread { .. }) => {
                tracing::error!(%error, "the owed calls could not be read or kept");
            }
        }
    }
}
