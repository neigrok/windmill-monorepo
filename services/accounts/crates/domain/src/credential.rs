use crate::account::AccountId;
use crate::agent_client::AgentClient;
use crate::agent_key::AgentKey;
use crate::caller::SignedIn;
use crate::clock::EpochMillis;
use crate::connection::{Connection, ConnectionId, TokenPair};
use crate::tool_scope::{McpResource, ToolScope};

// Where a product service was sent a token. An app sends a session alone, an agent whatever it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    App,
    Mcp,
}

// What a token opens, by what it was given out as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    Session(Box<SignedIn>),
    Key(AgentKey),
    Access(AgentAccess),
}

// What an agent's access token opens for the hour it serves: what both it and its connection name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAccess {
    connection: ConnectionId,
    account: AccountId,
    name: String,
    scope: ToolScope,
    expires_at: EpochMillis,
}

impl AgentAccess {
    // None where the token's hour is over, its connection has ended, or it is bound to another address.
    pub fn new(
        pair: &TokenPair,
        connection: &Connection,
        client: Option<&AgentClient>,
        mcp: &McpResource,
        now: EpochMillis,
    ) -> Option<Self> {
        let is_served = now < pair.access_expires_at()
            && !connection.is_ended()
            && mcp.is_named_by(pair.resource());

        is_served.then(|| Self {
            connection: connection.id(),
            account: connection.account(),
            name: client.map(|client| client.name().as_str().to_owned()).unwrap_or_default(),
            scope: pair.scope().within(connection.scope()).unwrap_or(ToolScope::nothing()),
            expires_at: pair.access_expires_at(),
        })
    }

    pub fn connection(&self) -> ConnectionId {
        self.connection
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scope(&self) -> &ToolScope {
        &self.scope
    }

    pub fn expires_at(&self) -> EpochMillis {
        self.expires_at
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::agent_client::ClientId;
    use crate::connection::IssuedTokens;
    use crate::secrets::Token;
    use crate::version::Version;

    #[test]
    fn an_access_token_opens_what_it_shares_with_its_connection_while_both_stand() {
        let start = EpochMillis::new(1_000_000);
        let mcp = McpResource::new("https://windmill.example/mcp".to_owned());
        let connection = |scope: &str, is_ended: bool| {
            Connection::stored(
                ConnectionId::new(Uuid::from_u128(2)),
                AccountId::new(Uuid::from_u128(1)),
                ClientId::stored("claude".to_owned()),
                ToolScope::stored(scope),
                start,
                start,
                is_ended,
                Version::new(1),
            )
        };
        let whole = connection("gym:read gym:write roadmap:read", false);
        let issued = IssuedTokens {
            access: Token::new("access".to_owned()),
            refresh: Token::new("refresh".to_owned()),
            scope: ToolScope::stored("gym:read gym:write"),
        };
        let pair = TokenPair::new(&issued, &whole, mcp.uri(), start);
        let elsewhere = TokenPair::new(&issued, &whole, "https://old.example/mcp", start);
        let opened = |pair: &TokenPair, connection: &Connection, now: EpochMillis| {
            let access = AgentAccess::new(pair, connection, None, &mcp, now);
            access.map(|access| access.scope.text())
        };

        assert_eq!(
            opened(&pair, &whole, start),
            Some("gym:read gym:write".to_owned())
        );
        assert_eq!(
            opened(&pair, &connection("gym:read", false), start),
            Some("gym:read".to_owned())
        );
        assert_eq!(
            opened(&pair, &connection("roadmap:read", false), start),
            Some(String::new())
        );
        assert_eq!(opened(&pair, &connection("gym:read", true), start), None);
        assert_eq!(opened(&pair, &whole, pair.access_expires_at()), None);
        assert_eq!(opened(&elsewhere, &whole, start), None);
        assert_eq!(opened(&pair.clone().spent(start), &whole, start), None);
    }
}
