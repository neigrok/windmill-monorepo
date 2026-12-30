use domain::account::AccountId;
use domain::ai_answer::{AiAnswer, AiFeature};

use crate::action::{Action, AttemptError, Workbench};

pub struct BackgroundUse {
    pub account: AccountId,
    pub feature: AiFeature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Given,
    Unasked,
    Off,
    // No account stands by that id. One that closes is among them.
    NoAccount,
}

// Whether a service may ask an AI service for an account while the person is away: by their answer as it stands now.
pub struct CheckBackgroundUse {
    workbench: Workbench,
}

impl CheckBackgroundUse {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for CheckBackgroundUse {
    type Input = BackgroundUse;
    type Outcome = Permission;

    async fn attempt(&self, asked: &BackgroundUse) -> Result<Permission, AttemptError> {
        let database = &self.workbench.database;
        let account = database.accounts().find(asked.account).await?;
        if account.is_none_or(|account| account.close().is_some()) {
            return Ok(Permission::NoAccount);
        }

        let answers = database.ai_answers().find_by_account(asked.account).await?;
        Ok(
            match answers.find(asked.feature).map(|standing| standing.answer()) {
                None => Permission::Unasked,
                Some(AiAnswer::Off) => Permission::Off,
                Some(AiAnswer::On) => Permission::Given,
            },
        )
    }
}
