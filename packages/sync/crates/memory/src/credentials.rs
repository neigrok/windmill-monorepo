use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::Arc;

use sync_server::errors::CredentialsFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::principal::{Credentials, Session, SessionToken};

// The service's sessions held in memory: a token's session while the clock stands before its expiry.
pub struct MemoryCredentials {
    clock: Arc<dyn Clock>,
    sessions: BTreeMap<Box<str>, Session>,
}

impl MemoryCredentials {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            sessions: BTreeMap::new(),
        }
    }

    pub fn with_session(mut self, token: &str, session: Session) -> Self {
        self.sessions.insert(token.into(), session);
        self
    }
}

impl Credentials for MemoryCredentials {
    fn resolve(
        &self,
        token: &SessionToken,
    ) -> impl Future<Output = Result<Option<Session>, CredentialsFault>> + Send {
        let now = self.clock.now();
        let session = self.sessions.get(token.as_str());
        let live = session.filter(|session| session.expires_at() > now);

        ready(Ok(live.cloned()))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::AccountId;
    use sync_server::ports::principal::SessionId;

    use super::*;
    use crate::clock::MemoryClock;
    use crate::store::finished;

    #[test]
    fn a_token_resolves_to_its_session_until_the_session_expires() {
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_000).unwrap()));
        let john = AccountId::new("John Doe").unwrap();
        let session = Session::new(SessionId::new("s_john"), john, EpochMs::new(2_000).unwrap());
        let credentials =
            MemoryCredentials::new(clock.clone()).with_session("john-phone", session.clone());
        let resolve = |token: &str| {
            let token = SessionToken::new(token);
            finished(credentials.resolve(&token)).unwrap()
        };

        let live = resolve("john-phone");
        let unknown = resolve("jane-phone");
        clock.set(EpochMs::new(2_000).unwrap());
        let expired = resolve("john-phone");

        assert_eq!([live, unknown, expired], [Some(session), None, None]);
    }
}
