use domain::batch::Batch;
use domain::caller::{Caller, Presented, SignedIn};
use domain::clock::EpochMillis;
use domain::secrets::Digest;
use domain::session::UserAgent;

use crate::action::{Action, AttemptError, Workbench};

pub struct CallerRequest {
    pub presented: Presented,
    pub user_agent: UserAgent,
}

// Whom a request is served as, its session rolled forward by the use.
pub struct IdentifyCaller {
    workbench: Workbench,
}

impl IdentifyCaller {
    pub fn new(workbench: Workbench) -> Self {
        Self { workbench }
    }

    async fn find_signed_in(
        &self,
        digest: &Digest,
        now: EpochMillis,
    ) -> Result<Option<SignedIn>, AttemptError> {
        let database = &self.workbench.database;
        let Some(session) = database.sessions().find_by_digest(digest).await? else {
            return Ok(None);
        };
        let Some(account) = database.accounts().find(session.account()).await? else {
            return Ok(None);
        };

        Ok(SignedIn::new(session, account, now))
    }
}

impl Action for IdentifyCaller {
    type Input = CallerRequest;
    type Outcome = Caller;

    async fn attempt(&self, request: &CallerRequest) -> Result<Caller, AttemptError> {
        let now = self.workbench.clock.now();
        let caller = match &request.presented {
            Presented::Nothing => Caller::Anonymous,
            Presented::Malformed => Caller::Refused,
            Presented::One(digest) => Caller::alone(self.find_signed_in(digest, now).await?),
            Presented::Both { cookie, bearer } => {
                let cookie = self.find_signed_in(cookie, now).await?;
                let bearer = self.find_signed_in(bearer, now).await?;
                Caller::beside(cookie, bearer)
            }
        };

        let used = caller
            .signed_in()
            .and_then(|signed_in| signed_in.session().used(&request.user_agent, now));
        if let Some(session) = used {
            let mut batch = Batch::new();
            batch.save_session(session);
            self.workbench.database.commit(&batch, now).await?;
        }
        Ok(caller)
    }
}
