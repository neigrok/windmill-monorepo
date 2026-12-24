use std::future::Future;

use service_mcp::sessions::{CredentialKey, Holder};
use service_mcp::tools::{AgentName, Caller};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Session, SessionToken};

// Who asks about a token: the doors and REST take sessions, MCP its credentials too.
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

// A personal MCP key or an OAuth token bound to one product's MCP endpoint: its agent's name, its grants by theirs, and an expiry only where it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpCredential {
    kind: McpKind,
    id: CredentialId,
    account: AccountId,
    agent: AgentName,
    expires_at: Option<EpochMs>,
    grants: Vec<String>,
}

impl McpCredential {
    pub fn new(
        kind: McpKind,
        id: CredentialId,
        account: AccountId,
        agent: AgentName,
        expires_at: Option<EpochMs>,
        grants: Vec<String>,
    ) -> Self {
        Self {
            kind,
            id,
            account,
            agent,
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

    pub fn agent(&self) -> &AgentName {
        &self.agent
    }

    pub fn expires_at(&self) -> Option<EpochMs> {
        self.expires_at
    }

    pub fn grants(&self) -> &[String] {
        &self.grants
    }

    // Who the credential serves over MCP, with its agent's name and its grants.
    pub fn caller(&self) -> Caller {
        Caller::new(self.holder(), self.agent.clone(), self.grants.clone())
    }

    // What a session it opens is bound to: its account and itself, so its revocation ends the session.
    pub fn holder(&self) -> Holder {
        Holder::new(self.account.clone(), CredentialKey::new(self.id.as_str()))
    }
}

// A person's session in an app, and whether the person is the owner of Windmill, which the library's session does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSession {
    session: Session,
    is_owner: bool,
}

impl AppSession {
    pub fn new(session: Session, is_owner: bool) -> Self {
        Self { session, is_owner }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn is_owner(&self) -> bool {
        self.is_owner
    }
}

// What a token resolved to; only a session, which always expires, opens the sync doors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    Session(AppSession),
    Mcp(McpCredential),
}

impl Credential {
    pub fn has_id(&self, id: &CredentialId) -> bool {
        match self {
            Self::Session(app) => app.session().id().as_str() == id.as_str(),
            Self::Mcp(credential) => credential.id() == id,
        }
    }

    pub fn expires_at(&self) -> Option<EpochMs> {
        match self {
            Self::Session(app) => Some(app.session().expires_at()),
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

#[cfg(test)]
mod tests {
    use service_process::telemetry::{CapturedLines, Telemetry};
    use tracing::subscriber;

    use super::*;

    #[test]
    fn an_agents_name_reaches_the_caller_and_no_line_span_or_report_that_prints_who_calls() {
        let credential = McpCredential::new(
            McpKind::Key,
            CredentialId::new("k-john"),
            AccountId::new("john-doe").unwrap(),
            AgentName::new("Big laptop"),
            None,
            vec!["garden:read".to_owned()],
        );
        let caller = credential.caller();

        let captured = CapturedLines::new();
        let reports = sentry::test::with_captured_events(|| {
            let _installed = subscriber::set_default(Telemetry::subscriber(captured.clone()));
            let _calling = tracing::info_span!("calling", ?credential, ?caller).entered();
            tracing::error!(?credential, ?caller, "the beds were not listed");
        });

        assert_eq!(caller.agent().as_str(), "Big laptop");

        let printed = [
            format!("{credential:?}"),
            format!("{caller:?}"),
            captured.lines(),
            serde_json::to_string(&reports).unwrap(),
        ];
        let told = printed.map(|text| (text.contains("k-john"), text.contains("laptop")));
        assert_eq!(told, [(true, false); 4]);
    }
}
