use domain::account::AccountId;
use domain::session::Session;

use crate::action::{Action, AttemptError, Workbench};

pub struct ListSessions {
    workbench: Workbench,
}

impl ListSessions {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ListSessions {
    type Input = AccountId;
    type Outcome = Vec<Session>;

    async fn attempt(&self, account: &AccountId) -> Result<Vec<Session>, AttemptError> {
        Ok(self.workbench.database.sessions().find_by_account(*account).await?)
    }
}
