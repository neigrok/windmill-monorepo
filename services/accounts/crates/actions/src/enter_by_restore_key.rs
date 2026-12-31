use std::fmt;
use std::sync::Arc;

use domain::account::Account;
use domain::caller::SignedIn;
use domain::challenge::Signer;
use domain::restore_key::{SignatureJudge, SignedChallenge};
use domain::secrets::Token;
use domain::session::UserAgent;

use crate::action::{Action, AttemptError, Workbench};

pub struct KeyVisit {
    pub answer: SignedChallenge,
    pub user_agent: UserAgent,
}

#[derive(Debug)]
pub enum KeyOutcome {
    SignedIn { account: Account, token: Token },
    ChallengeOver,
    Refused(KeyRefusal),
}

// Why a key opens nothing. Its sender is told none of it, and the request's line says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRefusal {
    Unknown,
    Unsigned,
    SessionOver,
}

impl fmt::Display for KeyRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unknown => "no session keeps a key of that name",
            Self::Unsigned => "the key did not sign this answer",
            Self::SessionOver => "the session that kept the key is over",
        })
    }
}

// Lets a person in on the phone their key came along to, in a session of its own. A refused answer takes no challenge.
pub struct EnterByRestoreKey {
    workbench: Workbench,
    judge: Arc<dyn SignatureJudge>,
}

impl EnterByRestoreKey {
    pub fn new(workbench: Workbench, judge: Arc<dyn SignatureJudge>) -> Self {
        Self { workbench, judge }
    }
}

impl Action for EnterByRestoreKey {
    type Input = KeyVisit;
    type Outcome = KeyOutcome;

    async fn attempt(&self, visit: &KeyVisit) -> Result<KeyOutcome, AttemptError> {
        let database = &self.workbench.database;
        let now = self.workbench.clock.now();
        let answer = &visit.answer;

        let challenge = database.challenges().find(&answer.challenge, Signer::RestoreKey).await?;
        let Some(challenge) = challenge.filter(|challenge| challenge.is_live(now)) else {
            return Ok(KeyOutcome::ChallengeOver);
        };

        let Some(key) = database.restore_keys().find(&answer.key).await? else {
            return Ok(KeyOutcome::Refused(KeyRefusal::Unknown));
        };
        if !self.judge.is_signed_by(key.public_half(), answer) {
            return Ok(KeyOutcome::Refused(KeyRefusal::Unsigned));
        }

        let Some(session) = database.sessions().find(key.session()).await? else {
            return Ok(KeyOutcome::Refused(KeyRefusal::SessionOver));
        };
        let Some(account) = database.accounts().find(session.account()).await? else {
            return Ok(KeyOutcome::Refused(KeyRefusal::SessionOver));
        };
        let Some(standing) = SignedIn::new(session, account, now) else {
            return Ok(KeyOutcome::Refused(KeyRefusal::SessionOver));
        };

        let arrival = self.workbench.arrival(&visit.user_agent, None);
        let token = arrival.token.clone();
        let mut batch = arrival.enter_beside(&standing, now);
        batch.spend_challenge(challenge);
        database.commit(&batch, now).await?;

        Ok(KeyOutcome::SignedIn {
            account: standing.account().clone(),
            token,
        })
    }
}
