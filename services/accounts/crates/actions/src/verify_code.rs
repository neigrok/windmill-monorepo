use domain::account::Email;
use domain::arrival::Opening;
use domain::batch::Batch;
use domain::session::UserAgent;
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
        let database = &self.workbench.database;
        let mailbox = database.sign_in_mails().find_mailbox(&typed.email).await?;

        let now = self.workbench.clock.now();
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
        let fork_source = spent.fork_source().cloned();
        let arrival = self.workbench.arrival(&typed.user_agent, spent.fork_source());
        let token = arrival.token.clone();
        match arrival.open(spent.email().clone(), found, now) {
            Opening::SignedIn { account, mut batch } => {
                batch.save_mail(spent);
                database.commit(&batch, now).await?;
                Ok(SignInOutcome::SignedIn {
                    account,
                    token,
                    fork_source,
                })
            }
            Opening::Erasing { batch } => {
                database.commit(&batch, now).await?;
                Ok(SignInOutcome::Erasing)
            }
        }
    }
}
