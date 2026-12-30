use domain::batch::Batch;
use domain::installation::{Installation, NetworkAllowance, NetworkCount};
use domain::secrets::Token;

use crate::action::{Action, AttemptError, Workbench};

// Gives an app a credential of its own, counted against the network it asks from.
pub struct IssueInstallation {
    workbench: Workbench,
}

impl IssueInstallation {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for IssueInstallation {
    type Input = NetworkAllowance;
    // None where the network has had its share.
    type Outcome = Option<Token>;

    async fn attempt(&self, allowance: &NetworkAllowance) -> Result<Option<Token>, AttemptError> {
        let database = &self.workbench.database;
        let count = database.network_counts().find(&allowance.network).await?;
        let count = count.unwrap_or(NetworkCount::new(allowance));
        let Some(count) = count.with_one_more(allowance) else {
            return Ok(None);
        };

        let now = self.workbench.clock.now();
        let credential = self.workbench.mint.token();
        let mut batch = Batch::new();
        batch.save_network_count(count);
        batch.save_installation(Installation::new(credential.digest(), now));
        database.commit(&batch, now).await?;
        Ok(Some(credential))
    }
}
