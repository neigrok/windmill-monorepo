use std::sync::Arc;
use std::time::Duration;

use actions::action::{Action, ActionError, Workbench};
use actions::settle_apple_revoke::{AnsweredRevoke, SettleAppleRevoke};
use domain::apple_revoke::{AppleRevoker, RevokeAnswer};
use storage::errors::StoreFault;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use vendors::apple::Apple;

// Asks Apple to forget the tokens of doors that are gone, until it has.
pub struct AppleRevokes {
    workbench: Workbench,
    apple: Arc<Apple>,
}

impl AppleRevokes {
    const PERIOD: Duration = Duration::from_secs(10);
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench, apple: Arc<Apple>) -> Self {
        Self { workbench, apple }
    }

    // One cut off by the stop is asked again, which Apple takes for the same.
    pub async fn sweep(self, stop: CancellationToken) {
        let pace = async {
            loop {
                sleep(Self::PERIOD).await;
                self.tell_due().await;
            }
        };
        tokio::select! {
            () = pace => {}
            () = stop.cancelled() => {}
        }
    }

    async fn tell_due(&self) {
        let now = self.workbench.clock.now();
        let revokes = self.workbench.database.apple_revokes();
        let due = match revokes.find_due(now, Self::MOST_AT_ONCE).await {
            Ok(due) => due,
            Err(fault) => return Self::log_fault(&ActionError::Store(fault)),
        };

        for revoke in due {
            let now = self.workbench.clock.now();
            let answer = self.apple.revoke(revoke.token(), now).await;

            let attempt = revoke.attempts() + 1;
            let is_to_report = revoke.is_to_report(answer, now);
            Self::log(answer, attempt, is_to_report);

            let answered = AnsweredRevoke { revoke, answer };
            let settled = SettleAppleRevoke::new(self.workbench.clone()).run(&answered).await;
            if let Err(error) = settled {
                return Self::log_fault(&error);
            }
        }
    }

    // No account and no token is in a line.
    fn log(answer: RevokeAnswer, attempt: i32, is_to_report: bool) {
        let operation = "accounts.owed apple revoke";
        let word = answer.word();
        match answer {
            RevokeAnswer::Settled => {
                tracing::info!(operation, outcome = "ok", answer = word, attempt);
            }
            RevokeAnswer::Refused(_) | RevokeAnswer::Unsealable if is_to_report => {
                tracing::error!(operation, outcome = "owed", answer = word, attempt);
            }
            RevokeAnswer::Refused(_) | RevokeAnswer::Unsealable => {
                tracing::warn!(operation, outcome = "owed", answer = word, attempt);
            }
        }
    }

    fn log_fault(error: &ActionError) {
        match error {
            ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable) => {
                tracing::warn!(%error, "Apple's revokes wait for the database");
            }
            ActionError::Store(StoreFault::Refused { .. } | StoreFault::Unread { .. }) => {
                tracing::error!(%error, "Apple's revokes could not be read or kept");
            }
        }
    }
}
