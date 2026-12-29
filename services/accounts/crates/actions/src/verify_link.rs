use domain::account::{Account, AccountId};
use domain::arrival::{Arrival, Opening};
use domain::secrets::{Digest, Token};
use domain::session::{SessionId, UserAgent};

use crate::action::{Action, AttemptError, Workbench};

pub struct TypedLink {
    pub link: Digest,
    pub user_agent: UserAgent,
}

// How a mailed link or code ends, whichever was used.
#[derive(Debug)]
pub enum SignInOutcome {
    SignedIn { account: Account, token: Token },
    Refused,
    // The account at the address is still being erased everywhere. The mail is not spent, so it signs in once that is done.
    Erasing,
}

pub struct VerifyLink {
    workbench: Workbench,
}

impl VerifyLink {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }
}

impl Action for VerifyLink {
    type Input = TypedLink;
    type Outcome = SignInOutcome;

    async fn attempt(&self, typed: &TypedLink) -> Result<SignInOutcome, AttemptError> {
        let Workbench {
            database,
            clock,
            mint,
        } = &self.workbench;
        let Some(mail) = database.sign_in_mails().find_by_link(&typed.link).await? else {
            return Ok(SignInOutcome::Refused);
        };

        let now = clock.now();
        let Ok(spent) = mail.spend_link(now) else {
            return Ok(SignInOutcome::Refused);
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
