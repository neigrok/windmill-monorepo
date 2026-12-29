use domain::account::{AccountId, Email};
use domain::arrival::{Arrival, Opening};
use domain::batch::Batch;
use domain::session::{SessionId, UserAgent};
use domain::sign_in::CodeTry;

use crate::action::{Action, AttemptError, Workbench};
use crate::verify_link::SignInOutcome;

pub struct TypedCode {
    pub email: Email,
    pub code: String,
    pub user_agent: UserAgent,
}

pub struct VerifyCode {
    workbench: Workbench,
}

impl VerifyCode {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for VerifyCode {
    type Input = TypedCode;
    type Outcome = SignInOutcome;

    async fn attempt(&self, typed: &TypedCode) -> Result<SignInOutcome, AttemptError> {
        let Workbench {
            database,
            clock,
            mint,
        } = &self.workbench;
        let mailbox = database.sign_in_mails().find_mailbox(&typed.email).await?;

        let now = clock.now();
        let spent = match mailbox.try_code(&typed.code, now) {
            CodeTry::Right(spent) => spent,
            CodeTry::Wrong(tried) => {
                let mut batch = Batch::new();
                batch.save_mail(tried);
                database.commit(&batch, now).await?;
                return Ok(SignInOutcome::Refused);
            }
            CodeTry::NoneWaiting => return Ok(SignInOutcome::Refused),
        };

        let found = database.accounts().find_by_email(spent.email()).await?;
        let token = mint.token();
        let arrival = Arrival {
            email: spent.email().clone(),
            fork_source: spent.fork_source().cloned(),
            user_agent: typed.user_agent.clone(),
            new_account: AccountId::new(mint.id()),
            session: SessionId::new(mint.id()),
            token: token.clone(),
        };
        match arrival.open(found, now) {
            Opening::SignedIn { account, mut batch } => {
                batch.save_mail(spent);
                database.commit(&batch, now).await?;
                Ok(SignInOutcome::SignedIn { account, token })
            }
            Opening::Erasing { batch } => {
                database.commit(&batch, now).await?;
                Ok(SignInOutcome::Erasing)
            }
        }
    }
}
