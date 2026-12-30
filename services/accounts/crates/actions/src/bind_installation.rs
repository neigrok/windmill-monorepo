use domain::account::AccountId;
use domain::batch::Batch;
use domain::installation::Binding;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

pub struct SignedInInstallation {
    pub credential: Digest,
    pub account: AccountId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindOutcome {
    Bound,
    Anothers,
    Unknown,
}

// Gives an installation to the account that signed in on it.
pub struct BindInstallation {
    workbench: Workbench,
}

impl BindInstallation {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for BindInstallation {
    type Input = SignedInInstallation;
    type Outcome = BindOutcome;

    async fn attempt(&self, signed_in: &SignedInInstallation) -> Result<BindOutcome, AttemptError> {
        let database = &self.workbench.database;
        let installation = database.installations().find(&signed_in.credential).await?;
        let Some(installation) = installation else {
            return Ok(BindOutcome::Unknown);
        };
        let bound = match installation.bound(signed_in.account) {
            Binding::Bound(bound) => bound,
            Binding::Known => return Ok(BindOutcome::Bound),
            Binding::Anothers => return Ok(BindOutcome::Anothers),
        };

        let mut batch = Batch::new();
        batch.hold_accounts(vec![signed_in.account]);
        batch.save_installation(bound);
        database.commit(&batch, self.workbench.clock.now()).await?;
        Ok(BindOutcome::Bound)
    }
}
