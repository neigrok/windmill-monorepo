use domain::batch::Batch;
use domain::installation::{NetworkAllowance, NetworkCount};
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

pub struct AskingInstallation {
    pub credential: Digest,
    pub allowance: NetworkAllowance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Admitted,
    // An account holds it, and only signed in there may it ask.
    Bound,
    // Its network has had its share.
    Crowded,
    Unknown,
}

// Counts a pass that nobody is signed in for. The installation is saved as it was, so none is given beside its binding.
pub struct AdmitInstallation {
    workbench: Workbench,
}

impl AdmitInstallation {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for AdmitInstallation {
    type Input = AskingInstallation;
    type Outcome = Admission;

    async fn attempt(&self, asking: &AskingInstallation) -> Result<Admission, AttemptError> {
        let database = &self.workbench.database;
        let installation = database.installations().find(&asking.credential).await?;
        let Some(installation) = installation else {
            return Ok(Admission::Unknown);
        };
        if installation.account().is_some() {
            return Ok(Admission::Bound);
        }

        let allowance = &asking.allowance;
        let count = database.network_counts().find(&allowance.network).await?;
        let count = count.unwrap_or(NetworkCount::new(allowance));
        let Some(count) = count.with_one_more(allowance) else {
            return Ok(Admission::Crowded);
        };

        let mut batch = Batch::new();
        batch.save_installation(installation);
        batch.save_network_count(count);
        database.commit(&batch, self.workbench.clock.now()).await?;
        Ok(Admission::Admitted)
    }
}
