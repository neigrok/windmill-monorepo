use std::sync::Arc;
use std::time::Duration;

use actions::action::{ActionError, Workbench};
use actions::bring_grant::{BringGrant, BroughtGrant};
use domain::clock::EpochMillis;
use domain::period_grant::{GrantAnswer, Held, PeriodGrant};
use vendors::ai_grants::AiGrants;

use crate::sweep::Sweep;

// Brings each paid period's allowance to the AI service, and asks again each day whether it still holds it.
pub struct OwedGrants {
    workbench: Workbench,
    door: Arc<AiGrants>,
}

impl OwedGrants {
    const MOST_AT_ONCE: i64 = 20;

    pub fn new(workbench: Workbench, door: Arc<AiGrants>) -> Self {
        Self { workbench, door }
    }

    // No account and no period is in a line. A refusal that stands is told once.
    fn log(due: &PeriodGrant, brought: &BroughtGrant, now: EpochMillis) {
        let operation = "accounts.owed ai grant";
        let step = brought.step.name();
        let answer = brought.answer.word();
        let attempt = due.debt().map_or(1, |debt| debt.attempts() + 1);
        let is_to_report = due.debt().is_some_and(|debt| debt.is_to_report(now));
        let was_conflict = due.known().is_some_and(|known| known.held == Held::Conflict);

        let Some(grant) = &brought.grant else {
            tracing::info!(operation, outcome = "over", step, answer, attempt);
            return;
        };
        match (grant.known(), grant.debt()) {
            (None, _) if is_to_report => {
                tracing::error!(operation, outcome = "owed", step, answer, attempt);
            }
            (None, _) => tracing::warn!(operation, outcome = "owed", step, answer, attempt),
            (Some(_), Some(_)) => {
                tracing::info!(operation, outcome = "moved", step, answer, attempt);
            }
            (Some(known), None) if known.held == Held::Conflict && !was_conflict => {
                tracing::error!(operation, outcome = "conflict", step, answer, attempt);
            }
            (Some(known), None) => {
                let outcome = known.held.name();
                tracing::info!(operation, outcome, step, answer, attempt);
            }
        }
    }
}

impl Sweep for OwedGrants {
    const PERIOD: Duration = Duration::from_secs(1);
    const WORK: &str = "the grants owed to the AI service";

    async fn pass(&self) -> Result<(), ActionError> {
        let now = self.workbench.clock.now();
        let grants = self.workbench.database.period_grants();
        let owed = grants.find_due(now, Self::MOST_AT_ONCE).await;
        let mut due = owed.map_err(ActionError::Store)?;
        if due.is_empty() {
            let asked_before = now.before(PeriodGrant::ASKED_AGAIN_AFTER);
            let answered = grants.find_answered_by(asked_before, now, Self::MOST_AT_ONCE).await;
            due = answered.map_err(ActionError::Store)?;
        }

        let bringer = BringGrant::new(self.workbench.clone(), Arc::clone(&self.door));
        for grant in due {
            let Some(brought) = bringer.bring(&grant).await? else {
                continue;
            };
            Self::log(&grant, &brought, self.workbench.clock.now());

            // A service that is away for one is away for the next.
            if matches!(brought.answer, GrantAnswer::Unanswered(_)) {
                break;
            }
        }
        Ok(())
    }
}
