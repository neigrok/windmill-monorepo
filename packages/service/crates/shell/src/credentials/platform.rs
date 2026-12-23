use std::time::Duration;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use service_mcp::tools::AgentName;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Session, SessionId, SessionToken};
use url::Url;

use crate::credentials::credential::{
    AppSession, Audience, Credential, CredentialId, CredentialSource, McpCredential, McpKind,
};
use crate::errors::PlatformError;
use crate::product::Product;
use crate::settings::{PlatformConfig, Secret};

// The C++ backend's credentials through its resolve door; no report names a token.
pub struct PlatformCredentials {
    product: Product,
    client: reqwest::Client,
    resolve_url: Url,
    secret: Secret,
}

impl PlatformCredentials {
    pub const ADAPTER: &str = "platform";
    pub const DOOR: &str = "POST /internal/credentials/resolve";
    pub const PATH: &str = "/internal/credentials/resolve";

    // A request waits no longer for who it is served as: the door reads one row.
    pub const DEADLINE: Duration = Duration::from_secs(2);

    pub fn new(product: Product, config: &PlatformConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder().timeout(Self::DEADLINE).build()?;
        let mut resolve_url = config.url().clone();
        resolve_url.set_path(Self::PATH);

        Ok(Self {
            product,
            client,
            resolve_url,
            secret: config.secret().clone(),
        })
    }

    pub async fn resolve_token(
        &self,
        token: &SessionToken,
        audience: Audience,
    ) -> Result<Option<Credential>, PlatformError> {
        let request = ResolveOut {
            token: token.as_str(),
            audience: audience.name(),
        };
        let response = self
            .client
            .post(self.resolve_url.clone())
            .bearer_auth(self.secret.expose())
            .json(&request)
            .send()
            .await
            .map_err(|error| PlatformError::late_or(&error, PlatformError::Unreachable))?;

        let status = response.status();
        if matches!(
            status,
            StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
        ) {
            return Err(PlatformError::Unavailable(status));
        }
        if status != StatusCode::OK {
            return Err(PlatformError::Refused(status));
        }

        let body = response
            .bytes()
            .await
            .map_err(|error| PlatformError::late_or(&error, PlatformError::BrokenOff))?;
        let resolution: ResolutionIn =
            serde_json::from_slice(&body).map_err(|_| PlatformError::Misshapen)?;

        match (resolution, audience) {
            (ResolutionIn::Unknown, Audience::App | Audience::Mcp) => Ok(None),
            (ResolutionIn::Session(session), Audience::App | Audience::Mcp) => {
                let session = AppSession::try_from(session)?;
                Ok(Some(Credential::Session(session)))
            }
            (ResolutionIn::McpKey(_), Audience::App) => Err(PlatformError::Foreign {
                kind: McpKind::Key,
                product: self.product,
            }),
            (ResolutionIn::OAuthToken(_), Audience::App) => Err(PlatformError::Foreign {
                kind: McpKind::OAuthToken,
                product: self.product,
            }),
            (ResolutionIn::McpKey(key), Audience::Mcp) => {
                let key = key.credential(McpKind::Key)?;
                Ok(Some(Credential::Mcp(key)))
            }
            (ResolutionIn::OAuthToken(token), Audience::Mcp) => {
                let token = token.credential(McpKind::OAuthToken)?;
                Ok(Some(Credential::Mcp(token)))
            }
        }
    }
}

impl CredentialSource for PlatformCredentials {
    async fn resolve(
        &self,
        token: &SessionToken,
        audience: Audience,
    ) -> Result<Option<Credential>, CredentialsFault> {
        let credential = self.resolve_token(token, audience).await?;

        Ok(credential)
    }
}

#[derive(Serialize)]
struct ResolveOut<'a> {
    token: &'a str,
    audience: &'a str,
}

// A field the door adds that no kind here names is ignored, so the platform can grow its answer first.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ResolutionIn {
    Session(SessionIn),
    McpKey(McpIn),
    #[serde(rename = "oauthToken")]
    OAuthToken(McpIn),
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionIn {
    id: String,
    account: String,
    expires_at: u64,
    // Told only to a product that asks whose the session is: one told nothing takes it for anyone's.
    #[serde(default)]
    owner: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpIn {
    id: String,
    account: String,
    name: String,
    expires_at: Option<u64>,
    grants: Vec<String>,
}

impl McpIn {
    // Every grant is kept by its name: one that is another product's opens no tool here.
    fn credential(self, kind: McpKind) -> Result<McpCredential, PlatformError> {
        let account = AccountId::new(&self.account).map_err(|_| PlatformError::Misshapen)?;
        let expires_at = match self.expires_at {
            Some(expires_at) => Some(EpochMs::new(expires_at).ok_or(PlatformError::Misshapen)?),
            None => None,
        };
        let id = CredentialId::new(&self.id);
        let agent = AgentName::new(&self.name);

        Ok(McpCredential::new(
            kind,
            id,
            account,
            agent,
            expires_at,
            self.grants,
        ))
    }
}

// A session whose account or expiry the engine cannot hold is a misshapen answer, never papered over.
impl TryFrom<SessionIn> for AppSession {
    type Error = PlatformError;

    fn try_from(session: SessionIn) -> Result<Self, Self::Error> {
        let account = AccountId::new(&session.account).map_err(|_| PlatformError::Misshapen)?;
        let expires_at = EpochMs::new(session.expires_at).ok_or(PlatformError::Misshapen)?;

        let id = SessionId::new(&session.id);

        Ok(AppSession::new(
            Session::new(id, account, expires_at),
            session.owner,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::routing::post;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use super::*;
    use crate::settings::Variables;

    #[tokio::test]
    async fn the_door_resolves_each_kind_for_the_audiences_it_serves_or_fails_by_what_it_said() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let door = axum::Router::new()
            .route(
                PlatformCredentials::PATH,
                post(
                    async |State(asked): State<Arc<Mutex<Vec<Value>>>>,
                           headers: HeaderMap,
                           Json(body): Json<Value>| {
                        if headers["authorization"] != "Bearer Big secret" {
                            return (
                                StatusCode::UNAUTHORIZED,
                                Json(json!({"error": "unauthorized"})),
                            );
                        }
                        asked.lock().unwrap().push(body.clone());

                        let answer = match (body["token"].as_str(), body["audience"].as_str()) {
                            (Some("john-web"), _) => json!({
                                "kind": "session",
                                "id": "s-john-web",
                                "account": "John Doe",
                                "expiresAt": 200_000,
                                "label": "Big laptop",
                            }),
                            (Some("owner-web"), _) => json!({
                                "kind": "session",
                                "id": "s-owner-web",
                                "account": "Mary Major",
                                "expiresAt": 200_000,
                                "owner": true,
                            }),
                            (Some("john-key"), Some("mcp")) => json!({
                                "kind": "mcpKey",
                                "id": "k-john",
                                "account": "John Doe",
                                "name": "Big laptop",
                                "grants": ["garden:read", "garden:write", "orchard:read"],
                            }),
                            (Some("john-oauth"), Some("mcp")) => json!({
                                "kind": "oauthToken",
                                "id": "g-john-claude",
                                "account": "John Doe",
                                "name": "",
                                "expiresAt": 300_000,
                                "grants": ["garden:read"],
                            }),
                            (Some("misplaced-key"), _) => json!({
                                "kind": "mcpKey",
                                "id": "k-misplaced",
                                "account": "John Doe",
                                "name": "Big laptop",
                                "grants": [],
                            }),
                            (Some("restarting"), _) => {
                                return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
                            }
                            (Some("odd-account"), _) => json!({
                                "kind": "session",
                                "id": "s-odd",
                                "account": "",
                                "expiresAt": 200_000,
                            }),
                            (Some("unbounded-session"), _) => json!({
                                "kind": "session",
                                "id": "s-unbounded",
                                "account": "John Doe",
                            }),
                            (Some("new-kind"), _) => json!({
                                "kind": "apiKey",
                                "id": "a-john",
                                "account": "John Doe",
                            }),
                            (Some("ungranted-key"), _) => json!({
                                "kind": "mcpKey",
                                "id": "k-ungranted",
                                "account": "John Doe",
                                "name": "Big laptop",
                            }),
                            (Some("unnamed-key"), _) => json!({
                                "kind": "mcpKey",
                                "id": "k-unnamed",
                                "account": "John Doe",
                                "grants": ["garden:read"],
                            }),
                            (Some("unnamed-oauth"), _) => json!({
                                "kind": "oauthToken",
                                "id": "g-unnamed",
                                "account": "John Doe",
                                "name": null,
                                "expiresAt": 300_000,
                                "grants": ["garden:read"],
                            }),
                            (Some(_) | None, _) => json!({"kind": "unknown"}),
                        };
                        (StatusCode::OK, Json(answer))
                    },
                ),
            )
            .with_state(asked.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, door).await });

        let gone = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();

        let garden = Product::new("garden", 9000, 9001);
        let platform = |url: String, secret: &str| {
            let variables = BTreeMap::from([
                ("GARDEN_PLATFORM_URL".into(), url.into()),
                ("GARDEN_PLATFORM_SECRET".into(), secret.into()),
            ]);
            let config = PlatformConfig::new(garden, &Variables::new(variables)).unwrap();
            PlatformCredentials::new(garden, &config).unwrap()
        };
        let credentials = platform(format!("http://{address}"), "Big secret");
        let strangers = platform(format!("http://{address}"), "Wrong secret");
        let unreachable = platform(format!("http://{gone}"), "Big secret");

        let mut resolutions = Vec::new();
        for (token, audience) in [
            ("john-web", Audience::App),
            ("john-web", Audience::Mcp),
            ("owner-web", Audience::App),
            ("john-key", Audience::App),
            ("john-key", Audience::Mcp),
            ("john-oauth", Audience::App),
            ("john-oauth", Audience::Mcp),
            ("misplaced-key", Audience::App),
            ("restarting", Audience::App),
            ("odd-account", Audience::App),
            ("unbounded-session", Audience::Mcp),
            ("new-kind", Audience::Mcp),
            ("ungranted-key", Audience::Mcp),
            ("unnamed-key", Audience::Mcp),
            ("unnamed-oauth", Audience::Mcp),
        ] {
            resolutions.push(credentials.resolve_token(&SessionToken::new(token), audience).await);
        }
        resolutions
            .push(strangers.resolve_token(&SessionToken::new("john-web"), Audience::App).await);
        resolutions
            .push(unreachable.resolve_token(&SessionToken::new("john-web"), Audience::App).await);

        let john = AccountId::new("John Doe").unwrap();
        let session = |id: &str, account: &AccountId| {
            let expires_at = EpochMs::new(200_000).unwrap();
            Session::new(SessionId::new(id), account.clone(), expires_at)
        };
        let john_web = Credential::Session(AppSession::new(session("s-john-web", &john), false));
        let mary = AccountId::new("Mary Major").unwrap();
        let owner_web = Credential::Session(AppSession::new(session("s-owner-web", &mary), true));
        let john_key = Credential::Mcp(McpCredential::new(
            McpKind::Key,
            CredentialId::new("k-john"),
            john.clone(),
            AgentName::new("Big laptop"),
            None,
            ["garden:read", "garden:write", "orchard:read"].map(str::to_owned).to_vec(),
        ));
        let john_oauth = Credential::Mcp(McpCredential::new(
            McpKind::OAuthToken,
            CredentialId::new("g-john-claude"),
            john,
            AgentName::new(""),
            EpochMs::new(300_000),
            vec!["garden:read".to_owned()],
        ));
        assert_eq!(
            resolutions,
            [
                Ok(Some(john_web.clone())),
                Ok(Some(john_web)),
                Ok(Some(owner_web)),
                Ok(None),
                Ok(Some(john_key)),
                Ok(None),
                Ok(Some(john_oauth)),
                Err(PlatformError::Foreign {
                    kind: McpKind::Key,
                    product: garden,
                }),
                Err(PlatformError::Unavailable(StatusCode::SERVICE_UNAVAILABLE)),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Refused(StatusCode::UNAUTHORIZED)),
                Err(PlatformError::Unreachable),
            ]
        );

        let asked = asked.lock().unwrap();
        assert_eq!(
            asked[..2],
            [
                json!({"token": "john-web", "audience": "app"}),
                json!({"token": "john-web", "audience": "mcp"}),
            ]
        );
    }

    #[test]
    fn a_platform_error_is_a_transient_or_faulted_resolution_worded_without_the_token() {
        let errors = [
            PlatformError::Unreachable,
            PlatformError::Late,
            PlatformError::BrokenOff,
            PlatformError::Unavailable(StatusCode::BAD_GATEWAY),
            PlatformError::Refused(StatusCode::NOT_FOUND),
            PlatformError::Misshapen,
            PlatformError::Foreign {
                kind: McpKind::OAuthToken,
                product: Product::new("garden", 9000, 9001),
            },
        ];

        let faults = errors.map(|error| CredentialsFault::from(error).to_string());

        assert_eq!(
            faults,
            [
                "transient: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 could not be reached)",
                "transient: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 did not answer within 2000 ms)",
                "transient: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 broke off its answer before its end)",
                "transient: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered 502)",
                "fault: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered 404)",
                "fault: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered a body that is no resolution)",
                "fault: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered the app's audience an OAuth token, which only /garden/mcp takes)",
            ]
        );
    }
}
