use std::future::Future;

use domain::ids::AccountId as DomainAccount;
use domain::plans::planned::{Caller, Grant};
use mcp::sessions::{CredentialKey, Holder};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Session, SessionToken};

// Who asks about a token (roadmap-service.md §8.2): the doors and REST take sessions, MCP its credentials too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Audience {
    App,
    Mcp,
}

impl Audience {
    pub fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Mcp => "mcp",
        }
    }
}

// The platform's id of a credential, one id space across kinds, by which the revoke door names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialId(Box<str>);

impl CredentialId {
    pub fn new(id: &str) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpKind {
    Key,
    OAuthToken,
}

// A personal MCP key or an OAuth token bound to `/roadmap/mcp`: grants of its own, and an expiry only where it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpCredential {
    kind: McpKind,
    id: CredentialId,
    account: AccountId,
    expires_at: Option<EpochMs>,
    grants: Vec<Grant>,
}

impl McpCredential {
    pub fn new(
        kind: McpKind,
        id: CredentialId,
        account: AccountId,
        expires_at: Option<EpochMs>,
        grants: Vec<Grant>,
    ) -> Self {
        Self {
            kind,
            id,
            account,
            expires_at,
            grants,
        }
    }

    pub fn kind(&self) -> McpKind {
        self.kind
    }

    pub fn id(&self) -> &CredentialId {
        &self.id
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn expires_at(&self) -> Option<EpochMs> {
        self.expires_at
    }

    pub fn grants(&self) -> &[Grant] {
        &self.grants
    }

    // Who the credential serves over MCP, with its grants.
    pub fn caller(&self) -> Caller {
        Caller::new(DomainAccount::new(self.account.as_str()), &self.grants)
    }

    // What a session it opens is bound to: its account and itself, so its revocation ends the session.
    pub fn holder(&self) -> Holder {
        Holder::new(
            DomainAccount::new(self.account.as_str()),
            CredentialKey::new(self.id.as_str()),
        )
    }
}

// What a token resolved to; only a session, which always expires, opens the sync doors (engine.md §9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    Session(Session),
    Mcp(McpCredential),
}

impl Credential {
    pub fn has_id(&self, id: &CredentialId) -> bool {
        match self {
            Self::Session(session) => session.id().as_str() == id.as_str(),
            Self::Mcp(credential) => credential.id() == id,
        }
    }

    pub fn expires_at(&self) -> Option<EpochMs> {
        match self {
            Self::Session(session) => Some(session.expires_at()),
            Self::Mcp(credential) => credential.expires_at(),
        }
    }

    pub fn is_live(&self, now: EpochMs) -> bool {
        self.expires_at().is_none_or(|expires_at| expires_at > now)
    }
}

// Where the service's credentials come from: the platform, which owns them, or a fake of it.
pub trait CredentialSource: Send + Sync {
    fn resolve(
        &self,
        token: &SessionToken,
        audience: Audience,
    ) -> impl Future<Output = Result<Option<Credential>, CredentialsFault>> + Send;
}
