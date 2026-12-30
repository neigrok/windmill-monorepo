use std::sync::Arc;
use std::time::Duration;

use actions::action::{Action, ActionError, Workbench};
use actions::settle_apple_revoke::{AnsweredRevoke, SettleAppleRevoke};
use domain::apple_revoke::{AppleRevoker, RevokeAnswer};
use vendors::apple::Apple;

use crate::sweep::Sweep;

// Asks Apple to forget the tokens of doors that are gone, until it has.
pub struct AppleRevokes {
    workbench: Workbench,
    apple: Arc<Apple>,
}

impl AppleRevokes {
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench, apple: Arc<Apple>) -> Self {
        Self { workbench, apple }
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
}

impl Sweep for AppleRevokes {
    const PERIOD: Duration = Duration::from_secs(10);
    const WORK: &str = "Apple's revokes";

    async fn pass(&self) -> Result<(), ActionError> {
        let now = self.workbench.clock.now();
        let revokes = self.workbench.database.apple_revokes();
        let due = revokes.find_due(now, Self::MOST_AT_ONCE).await;

        for revoke in due.map_err(ActionError::Store)? {
            let now = self.workbench.clock.now();
            let answer = self.apple.revoke(revoke.token(), now).await;

            let attempt = revoke.debt().attempts() + 1;
            let is_to_report = revoke.is_to_report(answer, now);
            Self::log(answer, attempt, is_to_report);

            let answered = AnsweredRevoke { revoke, answer };
            SettleAppleRevoke::new(self.workbench.clone()).run(&answered).await?;
        }
        Ok(())
    }
}
