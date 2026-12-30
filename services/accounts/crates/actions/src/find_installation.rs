use domain::installation::Installation;
use domain::secrets::Digest;

use crate::action::{Action, AttemptError, Workbench};

pub struct FindInstallation {
    workbench: Workbench,
}

impl FindInstallation {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for FindInstallation {
    type Input = Digest;
    type Outcome = Option<Installation>;

    async fn attempt(&self, credential: &Digest) -> Result<Option<Installation>, AttemptError> {
        Ok(self.workbench.database.installations().find(credential).await?)
    }
}
