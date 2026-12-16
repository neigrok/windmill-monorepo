use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};

use crate::errors::{CredentialsFault, SessionReplicaFault};

// Who a request is served as: an account through every live session it sent, or anonymous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Account(Sessions),
    Anonymous,
}

impl Principal {
    // The account served, none for anonymous.
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Self::Account(sessions) => Some(sessions.account()),
            Self::Anonymous => None,
        }
    }

    pub fn sessions(&self) -> Option<&Sessions> {
        match self {
            Self::Account(sessions) => Some(sessions),
            Self::Anonymous => None,
        }
    }

    // Whether both are one account through the same sessions, or anonymous, whenever each session expires.
    pub fn is_same(&self, other: &Self) -> bool {
        self.account() == other.account()
            && self.sessions().map(Sessions::ids) == other.sessions().map(Sessions::ids)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(Box<str>);

impl SessionId {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A live session and the account it signs in, until it expires or a revocation ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    id: SessionId,
    account: AccountId,
    expires_at: EpochMs,
}

impl Session {
    pub fn new(id: SessionId, account: AccountId, expires_at: EpochMs) -> Self {
        Self {
            id,
            account,
            expires_at,
        }
    }

    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn expires_at(&self) -> EpochMs {
        self.expires_at
    }
}

// The sessions one request sent, all of one account: its only one, or its cookie's and its bearer's. Each
// that ends, ends what they serve together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sessions {
    served: Session,
    beside: Option<Session>,
}

impl Sessions {
    pub fn new(served: Session) -> Self {
        Self {
            served,
            beside: None,
        }
    }

    // None when the other session signs in another account.
    pub fn with_beside(self, beside: Session) -> Option<Self> {
        if beside.account() != self.account() {
            return None;
        }

        Some(Self {
            beside: Some(beside),
            ..self
        })
    }

    pub fn account(&self) -> &AccountId {
        self.served.account()
    }

    // The session a request is counted as: the cookie's, of a cookie's and a bearer's.
    pub fn served(&self) -> &Session {
        &self.served
    }

    pub fn ids(&self) -> Vec<&SessionId> {
        [&self.served].into_iter().chain(&self.beside).map(Session::id).collect()
    }

    // When the first of them expires.
    pub fn expires_at(&self) -> EpochMs {
        let served = self.served.expires_at();
        self.beside.as_ref().map_or(served, |beside| beside.expires_at().min(served))
    }
}

// A bearer or cookie token as a request sent it. It is a secret, so it prints nowhere.
pub struct SessionToken(Box<str>);

impl SessionToken {
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// The service's sessions: a token's live session, none when it is unknown, revoked or expired.
pub trait Credentials: Send + Sync {
    fn resolve(
        &self,
        token: &SessionToken,
    ) -> impl Future<Output = Result<Option<Session>, CredentialsFault>> + Send;
}

// The replica each session last pushed as, kept where the service keeps its sessions. A push waits for
// it before it answers, so an implementation bounds its own time.
pub trait SessionReplicas: Send + Sync {
    fn record(
        &self,
        session: &SessionId,
        replica: &ReplicaId,
    ) -> impl Future<Output = Result<(), SessionReplicaFault>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requests_sessions_are_of_one_account_end_with_the_first_and_stay_the_same_renewed() {
        let session = |id: &str, name: &str, expires_at: u64| {
            let account = AccountId::new(name).unwrap();
            Session::new(
                SessionId::new(id),
                account,
                EpochMs::new(expires_at).unwrap(),
            )
        };
        let cookie = || Sessions::new(session("cookie", "John Doe", 2_000));

        let both = cookie().with_beside(session("bearer", "John Doe", 1_000)).unwrap();
        let renewed = cookie().with_beside(session("bearer", "John Doe", 9_000)).unwrap();
        let janes = cookie().with_beside(session("bearer", "Jane Doe", 1_000));

        let expiries = [&both, &renewed].map(|sessions| sessions.expires_at().get());
        assert_eq!(janes, None);
        assert_eq!(expiries, [1_000, 2_000]);
        assert_eq!(
            both.ids(),
            [&SessionId::new("cookie"), &SessionId::new("bearer")]
        );
        assert_eq!(both.served().id(), &SessionId::new("cookie"));

        let both = Principal::Account(both);
        let same = [
            Principal::Account(renewed),
            Principal::Account(cookie()),
            Principal::Anonymous,
        ]
        .map(|principal| both.is_same(&principal));
        assert_eq!(same, [true, false, false]);
    }
}
