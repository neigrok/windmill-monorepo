use domain::account::AccountId;
use domain::door::Door;

use crate::action::{Action, AttemptError, Workbench};

// The doors that open an account beside its mail.
pub struct ReadProfile {
    workbench: Workbench,
}

impl ReadProfile {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ReadProfile {
    type Input = AccountId;
    type Outcome = Vec<Door>;

    async fn attempt(&self, account: &AccountId) -> Result<Vec<Door>, AttemptError> {
        Ok(self.workbench.database.doors().find_by_account(*account).await?)
    }
}
