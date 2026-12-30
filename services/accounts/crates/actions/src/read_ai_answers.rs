use domain::account::AccountId;
use domain::ai_answer::AiAnswers;

use crate::action::{Action, AttemptError, Workbench};

pub struct ReadAiAnswers {
    workbench: Workbench,
}

impl ReadAiAnswers {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for ReadAiAnswers {
    type Input = AccountId;
    type Outcome = AiAnswers;

    async fn attempt(&self, account: &AccountId) -> Result<AiAnswers, AttemptError> {
        Ok(self.workbench.database.ai_answers().find_by_account(*account).await?)
    }
}
