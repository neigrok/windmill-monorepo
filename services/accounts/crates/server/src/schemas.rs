use std::time::Duration;

use actions::action::ActionError;
use actions::mint_agent_key::MintedKey;
use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::response::{IntoResponse, Response};
use domain::account::{Account, Close};
use domain::agent_client::AgentClient;
use domain::agent_key::AgentKey;
use domain::clock::EpochMillis;
use domain::connection::{ConnectedAgent, IssuedTokens, TokenPair};
use domain::consent::ConsentRequest;
use domain::door::{Door, Provider};
use domain::membership::{Environment, PaidLine, Standing, Store};
use domain::secrets::Token;
use domain::session::{ReplicaId, Session, SessionId};
use domain::tool_scope::ToolScope;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use storage::errors::StoreFault;
use time::OffsetDateTime;
use uuid::Uuid;

// A body its door reads by fields that may be missing: one that is not what the door takes has none of them.
pub struct Fields<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Default> FromRequest<S> for Fields<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        let body = Bytes::from_request(request, state).await;
        let body = body.map_err(IntoResponse::into_response)?;

        Ok(Self(serde_json::from_slice(&body).unwrap_or_default()))
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MagicLinkIn {
    pub email: Option<String>,
    pub fork_of: Option<String>,
    pub door: Option<String>,
}

#[derive(Serialize)]
pub struct MailSentOut {
    pub status: &'static str,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyIn {
    pub token: Option<String>,
    pub session_transport: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCodeIn {
    pub email: Option<String>,
    pub code: Option<String>,
    pub apple_ticket: Option<String>,
    pub session_transport: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleCodeIn {
    pub authorization_code: Option<String>,
    // Apple tells a name once, at a person's first sign-in here.
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleTokenIn {
    pub identity_token: Option<String>,
    pub nonce: Option<String>,
    pub authorization_code: Option<String>,
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleTokenIn {
    pub identity_token: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NonceOut {
    pub nonce: String,
    pub expires_at: i64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketIn {
    pub apple_ticket: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct RenameIn {
    pub name: Option<String>,
}

#[derive(Serialize)]
pub struct UserOut {
    id: Uuid,
    email: String,
    name: String,
}

impl From<&Account> for UserOut {
    fn from(account: &Account) -> Self {
        Self {
            id: account.id().uuid(),
            email: account.email().as_str().to_owned(),
            name: account.name().as_str().to_owned(),
        }
    }
}

#[derive(Default, Deserialize)]
pub struct CloseIn {
    pub account: Option<String>,
}

// Until when a sign-in brings the account back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosingOut {
    closes_ms: i64,
    closing_on: String,
}

impl From<Close> for ClosingOut {
    fn from(close: Close) -> Self {
        let final_at = close.final_at().get();
        let instant = OffsetDateTime::UNIX_EPOCH + Duration::from_millis(final_at.unsigned_abs());
        let (year, month, day) = instant.to_calendar_date();
        let (hour, minute, second) = instant.to_hms();
        let month = u8::from(month);
        Self {
            closes_ms: final_at,
            closing_on: format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"),
        }
    }
}

#[derive(Serialize)]
pub struct AccountOut {
    pub user: UserOut,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedInOut {
    pub user: UserOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_attached: Option<bool>,
    // The copy of the roadmap whose link brought the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_tree: Option<String>,
}

impl SignedInOut {
    // An app that keeps its session itself asks for it in the body.
    pub fn new(account: &Account, token: &Token, transport: Option<&str>) -> Self {
        Self {
            user: UserOut::from(account),
            session: (transport == Some("bearer")).then(|| token.as_str().to_owned()),
            apple_attached: None,
            forked_tree: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSignInOut {
    pub user: UserOut,
    pub session: String,
    pub created: bool,
    pub private_email: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketOut {
    pub apple_ticket: String,
    pub expires_at: i64,
}

#[derive(Serialize)]
pub struct AttachedOut {
    pub user: UserOut,
    pub attached: bool,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SignInMethodOut {
    Email { email: String },
    Google { email: String },
    Apple { email: String, relay: bool },
}

impl From<Door> for SignInMethodOut {
    fn from(door: Door) -> Self {
        let email = door.address().email().as_str().to_owned();
        match door.provider() {
            Provider::Google => Self::Google { email },
            Provider::Apple => Self::Apple {
                email,
                relay: door.address().is_relay(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeOut {
    user: UserOut,
    sign_in_methods: Vec<SignInMethodOut>,
    session: Uuid,
    roadmap_replica: Option<String>,
    gym_replica: Option<String>,
    journal_replica: Option<String>,
}

impl MeOut {
    // The mail opens every account, so it leads the list.
    pub fn new(account: &Account, session: &Session, doors: Vec<Door>) -> Self {
        let mail = SignInMethodOut::Email {
            email: account.email().as_str().to_owned(),
        };
        let replicas = session.replicas();
        let shown = |replica: &ReplicaId| replica.as_str().to_owned();

        Self {
            user: UserOut::from(account),
            sign_in_methods: [mail]
                .into_iter()
                .chain(doors.into_iter().map(SignInMethodOut::from))
                .collect(),
            session: session.id().uuid(),
            roadmap_replica: replicas.roadmap.as_ref().map(shown),
            gym_replica: replicas.gym.as_ref().map(shown),
            journal_replica: replicas.journal.as_ref().map(shown),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOut {
    id: Uuid,
    user_agent: String,
    last_seen_ms: i64,
    created_ms: i64,
    current: bool,
}

impl SessionOut {
    pub fn new(session: &Session, current: SessionId) -> Self {
        Self {
            id: session.id().uuid(),
            user_agent: session.user_agent().as_str().to_owned(),
            last_seen_ms: session.last_seen_at().get(),
            created_ms: session.created_at().get(),
            current: session.id() == current,
        }
    }
}

#[derive(Serialize)]
pub struct SessionsOut {
    pub sessions: Vec<SessionOut>,
}

#[derive(Default, Deserialize)]
pub struct KeyIn {
    pub name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MintedKeyOut {
    id: Uuid,
    name: String,
    token: String,
    created_ms: i64,
}

impl From<MintedKey> for MintedKeyOut {
    fn from(minted: MintedKey) -> Self {
        Self {
            id: minted.key.id().uuid(),
            name: minted.key.name().as_str().to_owned(),
            token: minted.token.as_str().to_owned(),
            created_ms: minted.key.created_at().get(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyOut {
    id: Uuid,
    name: String,
    created_ms: i64,
    last_used_ms: Option<i64>,
}

impl From<&AgentKey> for KeyOut {
    fn from(key: &AgentKey) -> Self {
        Self {
            id: key.id().uuid(),
            name: key.name().as_str().to_owned(),
            created_ms: key.created_at().get(),
            last_used_ms: key.last_used_at().map(EpochMillis::get),
        }
    }
}

#[derive(Serialize)]
pub struct KeysOut {
    pub keys: Vec<KeyOut>,
}

// Every level of every product is published, since an agent cannot ask for one it was never told of.
#[derive(Serialize)]
pub struct OAuthMetadataOut {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: String,
    response_types_supported: [&'static str; 1],
    grant_types_supported: [&'static str; 2],
    code_challenge_methods_supported: [&'static str; 1],
    token_endpoint_auth_methods_supported: [&'static str; 1],
    scopes_supported: Vec<String>,
}

impl OAuthMetadataOut {
    pub fn new(origin: &str) -> Self {
        Self {
            issuer: origin.to_owned(),
            authorization_endpoint: format!("{origin}/oauth/authorize"),
            token_endpoint: format!("{origin}/oauth/token"),
            registration_endpoint: format!("{origin}/oauth/register"),
            response_types_supported: [ConsentRequest::RESPONSE_TYPE],
            grant_types_supported: ["authorization_code", "refresh_token"],
            code_challenge_methods_supported: [ConsentRequest::CHALLENGE_METHOD],
            token_endpoint_auth_methods_supported: ["none"],
            scopes_supported: ToolScope::every().words(),
        }
    }
}

#[derive(Deserialize)]
pub struct ClientIn {
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    #[serde(default)]
    pub client_name: String,
}

#[derive(Serialize)]
pub struct ClientOut {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
}

impl From<&AgentClient> for ClientOut {
    fn from(client: &AgentClient) -> Self {
        let redirects = client.redirects().iter();
        Self {
            client_id: client.id().as_str().to_owned(),
            client_name: client.name().as_str().to_owned(),
            redirect_uris: redirects.map(|redirect| redirect.as_str().to_owned()).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct RegisteredClientOut {
    #[serde(flatten)]
    client: ClientOut,
    token_endpoint_auth_method: &'static str,
    grant_types: [&'static str; 2],
    response_types: [&'static str; 1],
}

impl From<&AgentClient> for RegisteredClientOut {
    fn from(client: &AgentClient) -> Self {
        Self {
            client: ClientOut::from(client),
            token_endpoint_auth_method: "none",
            grant_types: ["authorization_code", "refresh_token"],
            response_types: [ConsentRequest::RESPONSE_TYPE],
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct DecisionIn {
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub resource: String,
    pub scope: String,
    pub state: String,
    pub approve: bool,
}

// The page is reached only by a request that asked for a code and hashed its challenge.
impl From<DecisionIn> for ConsentRequest {
    fn from(sent: DecisionIn) -> Self {
        Self {
            client: sent.client_id,
            redirect: sent.redirect_uri,
            response_type: Self::RESPONSE_TYPE.to_owned(),
            challenge: sent.code_challenge,
            challenge_method: Self::CHALLENGE_METHOD.to_owned(),
            resource: sent.resource,
            scope: sent.scope,
        }
    }
}

#[derive(Serialize)]
pub struct DecisionOut {
    pub redirect: String,
}

#[derive(Serialize)]
pub struct TokensOut {
    access_token: String,
    token_type: &'static str,
    expires_in: u64,
    refresh_token: String,
    scope: String,
}

impl From<IssuedTokens> for TokensOut {
    fn from(issued: IssuedTokens) -> Self {
        Self {
            access_token: issued.access.as_str().to_owned(),
            token_type: "Bearer",
            expires_in: TokenPair::ACCESS_LIFETIME.as_secs(),
            refresh_token: issued.refresh.as_str().to_owned(),
            scope: issued.scope.text(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionOut {
    client_id: String,
    name: String,
    granted_ms: i64,
    last_used_ms: i64,
    scope: String,
    products: Vec<&'static str>,
}

impl From<&ConnectedAgent> for ConnectionOut {
    fn from(agent: &ConnectedAgent) -> Self {
        let connection = &agent.connection;
        Self {
            client_id: connection.client().as_str().to_owned(),
            name: agent.name.as_str().to_owned(),
            granted_ms: connection.granted_at().get(),
            last_used_ms: connection.last_used_at().get(),
            scope: connection.scope().text(),
            products: agent.products.iter().map(|product| product.name()).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct ConnectionsOut {
    pub grants: Vec<ConnectionOut>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimIn {
    pub signed_transaction: Option<String>,
}

// What the subscriptions' ledger said an account holds, bought with money and in the sandbox.
#[derive(Clone, Debug, Default, Deserialize)]
struct StatementIn {
    production: HoldingIn,
    sandbox: HoldingIn,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HoldingIn {
    plan: Value,
    access_until: Value,
    governing: Value,
    others: Vec<Value>,
}

impl HoldingIn {
    // Whether a subscription of it has not ended. One in a state not known here counts, for it may still charge.
    fn is_live(&self) -> bool {
        let mut held = self.others.iter().chain([&self.governing]);
        held.any(|subscription| {
            let state = subscription["state"].as_str();
            subscription.is_object() && !matches!(state, Some("expired" | "revoked"))
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOut {
    windmill_one: bool,
    environment: &'static str,
    // Read by the iPhone's test builds up to 59, which take no answer without it.
    allowlisted: bool,
    plan: Value,
    access_until: Value,
    governing: Value,
    others: Vec<Value>,
    manage: Option<ManageOut>,
    purchasable: Vec<&'static str>,
    offer: Option<OfferOut>,
}

#[derive(Serialize)]
pub struct ManageOut {
    store: &'static str,
    url: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferOut {
    ai_allowance: MoneyOut,
}

#[derive(Serialize)]
pub struct MoneyOut {
    amount: &'static str,
    currency: &'static str,
}

impl SubscriptionOut {
    pub fn new(
        standing: &Standing,
        line: &PaidLine,
        is_purchase_waiting: bool,
    ) -> Result<Self, ActionError> {
        let statement = match standing.entitlement() {
            Some(entitlement) => serde_json::from_str(entitlement.statement()).map_err(|_| {
                ActionError::Store(StoreFault::Unread {
                    column: "account_entitlements.entitlement",
                })
            })?,
            None => StatementIn::default(),
        };

        let environment = standing.shown(statement.production.is_live());
        let shown = match environment {
            Environment::Production => statement.production,
            Environment::Sandbox => statement.sandbox,
        };
        let store = shown.governing["store"].as_str().and_then(Store::parse);
        let manage = store.and_then(|store| {
            store.manage_page().map(|url| ManageOut {
                store: store.name(),
                url,
            })
        });

        let offered = line.offered(standing, shown.is_live(), is_purchase_waiting);
        let offer = OfferOut {
            ai_allowance: MoneyOut {
                amount: PaidLine::AI_ALLOWANCE_USD,
                currency: "USD",
            },
        };
        Ok(Self {
            windmill_one: standing.has_windmill_one(),
            environment: environment.name(),
            allowlisted: true,
            manage,
            purchasable: offered.iter().map(|store| store.name()).collect(),
            offer: (!offered.is_empty()).then_some(offer),
            plan: shown.plan,
            access_until: shown.access_until,
            governing: shown.governing,
            others: shown.others,
        })
    }
}

#[cfg(test)]
mod tests {
    use domain::account::AccountId;
    use domain::membership::Entitlement;

    use super::*;

    // Every example of the contract, from the entitlement it is made of, at an instant its access holds.
    #[test]
    fn a_subscription_is_shown_as_the_contract_states_it() {
        let examples = |file: &str| -> Vec<Value> {
            let contract: Value = serde_json::from_str(file).unwrap();
            contract["examples"].as_array().unwrap().clone()
        };
        let entitlements = examples(include_str!(
            "../../../../../packages/api-contract/subscriptions/entitlement.json"
        ));
        let subscriptions = examples(include_str!(
            "../../../../../packages/api-contract/subscriptions/subscription.json"
        ));

        for example in &subscriptions {
            let name = example["name"].as_str().unwrap();
            let (state, line) = match name.rsplit_once("_line_") {
                Some((state, "open")) => (state, "app_store"),
                Some((state, _)) => (state, ""),
                None => (name, "app_store"),
            };
            let held = entitlements.iter().find(|entitlement| entitlement["name"] == state);
            let until = |body: &Value, environment: &str| {
                body[environment]["accessUntil"].as_i64().map(EpochMillis::new)
            };
            let entitlement = held.map(|held| {
                let body = &held["body"];
                Entitlement::new(
                    AccountId::new(Uuid::from_u128(1)),
                    until(body, "production"),
                    until(body, "sandbox"),
                    body.to_string(),
                    1,
                )
            });
            let shown_until = example["body"]["accessUntil"].as_i64();
            let now = EpochMillis::new(shown_until.map_or(1_900_000_000_000, |until| until - 1));

            let standing = Standing::new(state == "owner", entitlement, now);
            let line = PaidLine::parse(line).unwrap();
            let shown = SubscriptionOut::new(&standing, &line, false).unwrap();

            assert_eq!(
                serde_json::to_value(shown).unwrap(),
                example["body"],
                "{name}"
            );
        }
    }

    #[test]
    fn a_month_of_windmill_one_is_worth_what_the_ai_service_funds_for_it() {
        let tiers = include_str!("../../../../ai/config/tiers.toml");
        let paid = tiers.split("[[").find(|tier| tier.contains("\"one\"")).unwrap();
        let amount = PaidLine::AI_ALLOWANCE_USD.trim_end_matches(".00");

        assert!(paid.contains(&format!("amount = \"{amount}\"")), "{paid}");
    }
}
