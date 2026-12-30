use domain::account::AccountId;
use domain::ai_answer::{AiAnswers, GivenAnswer};
use domain::batch::Batch;

use crate::action::{Action, AttemptError, Workbench};

pub struct Answering {
    pub account: AccountId,
    pub given: GivenAnswer,
}

// A person's answer about one AI feature. All their answers come back, as they stand after it.
pub struct AnswerAiFeature {
    workbench: Workbench,
}

impl AnswerAiFeature {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for AnswerAiFeature {
    type Input = Answering;
    type Outcome = AiAnswers;

    async fn attempt(&self, answering: &Answering) -> Result<AiAnswers, AttemptError> {
        let database = &self.workbench.database;
        let answers = database.ai_answers().find_by_account(answering.account).await?;

        let now = self.workbench.clock.now();
        let Some(answer) = answers.replacement(answering.given, now) else {
            return Ok(answers);
        };

        let mut batch = Batch::new();
        batch.hold_accounts(vec![answering.account]);
        batch.save_answer(answer.clone());
        database.commit(&batch, now).await?;
        Ok(answers.with(answer))
    }
}
