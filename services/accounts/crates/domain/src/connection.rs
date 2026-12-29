use std::time::Duration;

use uuid::Uuid;

use crate::account::AccountId;
use crate::agent_client::{ClientId, ClientName};
use crate::clock::EpochMillis;
use crate::consent::Consent;
use crate::owed::ProductService;
use crate::secrets::{Digest, Token};
use crate::tool_scope::{McpResource, ToolScope};
use crate::version::Version;

// A connection by the name the product services know its tokens by, which opens nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionId(Uuid);

impl ConnectionId {
    pub fn new(id: Uuid) -> Self {
        Self(id)
    }

    pub fn uuid(self) -> Uuid {
        self.0
    }
}

// An agent let into an account until its person ends it: one for each client, however often the client signs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    id: ConnectionId,
    account: AccountId,
    client: ClientId,
    scope: ToolScope,
    granted_at: EpochMillis,
    last_used_at: EpochMillis,
    is_ended: bool,
    version: Version,
}

impl Connection {
    // It takes the place of one that ended, whose name the product services still refuse.
    pub fn new(
        id: ConnectionId,
        consent: &Consent,
        ended: Option<&Connection>,
        now: EpochMillis,
    ) -> Self {
        Self {
            id,
            account: consent.account(),
            client: consent.client().clone(),
            scope: consent.scope().clone(),
            granted_at: now,
            last_used_at: now,
            is_ended: false,
            version: ended.map_or(Version::NEW, Connection::version),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        id: ConnectionId,
        account: AccountId,
        client: ClientId,
        scope: ToolScope,
        granted_at: EpochMillis,
        last_used_at: EpochMillis,
        is_ended: bool,
        version: Version,
    ) -> Self {
        Self {
            id,
            account,
            client,
            scope,
            granted_at,
            last_used_at,
            is_ended,
            version,
        }
    }

    pub fn id(&self) -> ConnectionId {
        self.id
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn client(&self) -> &ClientId {
        &self.client
    }

    pub fn scope(&self) -> &ToolScope {
        &self.scope
    }

    pub fn granted_at(&self) -> EpochMillis {
        self.granted_at
    }

    pub fn last_used_at(&self) -> EpochMillis {
        self.last_used_at
    }

    pub fn is_ended(&self) -> bool {
        self.is_ended
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // None where this is still the use noted last.
    pub fn used(&self, now: EpochMillis) -> Option<Self> {
        let is_same_use = now < self.last_used_at.after(EpochMillis::ONE_USE);
        (!is_same_use).then(|| Self {
            last_used_at: now,
            ..self.clone()
        })
    }

    // The newest yes says what every token of the connection opens at most.
    pub fn approved_again(self, consent: &Consent, now: EpochMillis) -> Self {
        Self {
            scope: consent.scope().clone(),
            last_used_at: now,
            ..self
        }
    }
}

// What an agent is given to act with, told to it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedTokens {
    pub access: Token,
    pub refresh: Token,
    pub scope: ToolScope,
}

// What a refresh token is worth when it is brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshUse {
    Live,
    Expired,
    // Spent a moment ago: an agent whose answer was lost asks again so.
    Retried,
    // Spent long ago, so somebody else holds a copy.
    Replayed,
}

// An access token and the refresh token that renews it, which are kept as one. A spent pair stays to tell a replay by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenPair {
    access: Digest,
    refresh: Digest,
    client: ClientId,
    account: AccountId,
    resource: String,
    scope: ToolScope,
    access_expires_at: EpochMillis,
    refresh_expires_at: EpochMillis,
    spent_at: Option<EpochMillis>,
    version: Version,
}

impl TokenPair {
    pub const ACCESS_LIFETIME: Duration = Duration::from_secs(60 * 60);
    pub const REFRESH_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);
    // A spent pair is kept this long, to know a copied refresh token by.
    pub const SPENT_KEPT: Duration = Duration::from_secs(48 * 60 * 60);
    const RETRIED_WITHIN: Duration = Duration::from_secs(30);

    pub fn new(
        issued: &IssuedTokens,
        connection: &Connection,
        resource: &str,
        now: EpochMillis,
    ) -> Self {
        Self {
            access: issued.access.digest(),
            refresh: issued.refresh.digest(),
            client: connection.client.clone(),
            account: connection.account,
            resource: resource.to_owned(),
            scope: issued.scope.clone(),
            access_expires_at: now.after(Self::ACCESS_LIFETIME),
            refresh_expires_at: now.after(Self::REFRESH_LIFETIME),
            spent_at: None,
            version: Version::NEW,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stored(
        access: Digest,
        refresh: Digest,
        client: ClientId,
        account: AccountId,
        resource: String,
        scope: ToolScope,
        access_expires_at: EpochMillis,
        refresh_expires_at: EpochMillis,
        spent_at: Option<EpochMillis>,
        version: Version,
    ) -> Self {
        Self {
            access,
            refresh,
            client,
            account,
            resource,
            scope,
            access_expires_at,
            refresh_expires_at,
            spent_at,
            version,
        }
    }

    pub fn access(&self) -> &Digest {
        &self.access
    }

    pub fn refresh(&self) -> &Digest {
        &self.refresh
    }

    pub fn client(&self) -> &ClientId {
        &self.client
    }

    pub fn account(&self) -> AccountId {
        self.account
    }

    pub fn resource(&self) -> &str {
        &self.resource
    }

    pub fn scope(&self) -> &ToolScope {
        &self.scope
    }

    pub fn access_expires_at(&self) -> EpochMillis {
        self.access_expires_at
    }

    pub fn refresh_expires_at(&self) -> EpochMillis {
        self.refresh_expires_at
    }

    pub fn spent_at(&self) -> Option<EpochMillis> {
        self.spent_at
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // What a renewed pair would open, and None where that is nothing, so that its agent signs in again.
    pub fn renewed_scope(&self, connection: &Connection, mcp: &McpResource) -> Option<ToolScope> {
        self.scope.within(&connection.scope).filter(|_| mcp.is_named_by(&self.resource))
    }

    pub fn refresh_use(&self, now: EpochMillis) -> RefreshUse {
        match self.spent_at {
            Some(spent_at) if now <= spent_at.after(Self::RETRIED_WITHIN) => RefreshUse::Retried,
            Some(_) => RefreshUse::Replayed,
            None if now < self.refresh_expires_at => RefreshUse::Live,
            None => RefreshUse::Expired,
        }
    }

    // Its access token ends with it, so an agent never holds two that serve.
    pub fn spent(self, now: EpochMillis) -> Self {
        Self {
            access_expires_at: EpochMillis::new(0),
            spent_at: Some(now),
            ..self
        }
    }
}

// A connection as its person sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedAgent {
    pub connection: Connection,
    pub name: ClientName,
    // None for an agent that signed in at an address since closed.
    pub products: Vec<ProductService>,
}

impl ConnectedAgent {
    // `pairs` are the account's unspent ones, of every client.
    pub fn new(
        connection: Connection,
        name: ClientName,
        pairs: &[TokenPair],
        mcp: &McpResource,
    ) -> Self {
        let is_served = pairs
            .iter()
            .any(|pair| pair.client == connection.client && mcp.is_named_by(&pair.resource));
        let products = if is_served {
            connection.scope.products()
        } else {
            Vec::new()
        };

        Self {
            connection,
            name,
            products,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spent_refresh_token_is_a_retry_for_half_a_minute_and_a_replay_after() {
        let start = EpochMillis::new(1_000_000);
        let pair = TokenPair::stored(
            Digest::new("access"),
            Digest::new("refresh"),
            ClientId::stored("claude".to_owned()),
            AccountId::new(Uuid::from_u128(1)),
            "https://windmill.example/mcp".to_owned(),
            ToolScope::every(),
            start.after(TokenPair::ACCESS_LIFETIME),
            start.after(TokenPair::REFRESH_LIFETIME),
            None,
            Version::new(1),
        );
        let spent = pair.clone().spent(start);

        assert_eq!(pair.refresh_use(start), RefreshUse::Live);
        assert_eq!(
            pair.refresh_use(pair.refresh_expires_at),
            RefreshUse::Expired
        );
        assert_eq!(spent.access_expires_at, EpochMillis::new(0));
        assert_eq!(
            [30, 31].map(|seconds| spent.refresh_use(start.after(Duration::from_secs(seconds)))),
            [RefreshUse::Retried, RefreshUse::Replayed]
        );
    }

    #[test]
    fn a_connection_approved_for_less_narrows_what_its_tokens_renew_to() {
        let start = EpochMillis::new(1_000_000);
        let mcp = McpResource::new("https://windmill.example/mcp".to_owned());
        let connection = |scope: &str| {
            Connection::stored(
                ConnectionId::new(Uuid::from_u128(2)),
                AccountId::new(Uuid::from_u128(1)),
                ClientId::stored("claude".to_owned()),
                ToolScope::stored(scope),
                start,
                start,
                false,
                Version::new(1),
            )
        };
        let issued = IssuedTokens {
            access: Token::new("access".to_owned()),
            refresh: Token::new("refresh".to_owned()),
            scope: ToolScope::stored("gym:read gym:write"),
        };
        let whole = connection("gym:read gym:write");
        let here = TokenPair::new(&issued, &whole, mcp.uri(), start);
        let elsewhere = TokenPair::new(&issued, &whole, "https://old.example/mcp", start);

        let read = Some(ToolScope::stored("gym:read"));
        assert_eq!(
            here.renewed_scope(&connection("gym:read roadmap:read"), &mcp),
            read
        );
        assert_eq!(here.renewed_scope(&connection("roadmap:read"), &mcp), None);
        assert_eq!(elsewhere.renewed_scope(&whole, &mcp), None);

        let shown = |pair: TokenPair| {
            ConnectedAgent::new(whole.clone(), ClientName::new("Claude"), &[pair], &mcp).products
        };
        assert_eq!(shown(here), [ProductService::Gym]);
        assert_eq!(shown(elsewhere), []);
    }
}
