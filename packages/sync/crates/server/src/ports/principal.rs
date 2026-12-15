use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};

use crate::errors::{CredentialsFault, SessionReplicaFault};

// Who a request is served as: an account through one live session, or anonymous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Account(Session),
    Anonymous,
}

impl Principal {
    // The account served, none for anonymous.
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Self::Account(session) => Some(session.account()),
            Self::Anonymous => None,
        }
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
