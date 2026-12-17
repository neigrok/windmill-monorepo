use std::time::Duration;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Credentials, Session, SessionId, SessionToken};
use url::Url;

use crate::config::{PlatformConfig, Secret};
use crate::errors::PlatformError;

// The C++ backend's sessions through its internal door (roadmap-service.md §8.2); the token is never in a report.
pub struct PlatformSessions {
    client: reqwest::Client,
    resolve_url: Url,
    secret: Secret,
}

impl PlatformSessions {
    pub const ADAPTER: &str = "platform";
    pub const DOOR: &str = "POST /internal/credentials/resolve";
    pub const PATH: &str = "/internal/credentials/resolve";

    // A request waits no longer for who it is served as: the door reads one row.
    pub const DEADLINE: Duration = Duration::from_secs(2);

    pub fn new(config: &PlatformConfig) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder().timeout(Self::DEADLINE).build()?;
        let mut resolve_url = config.url().clone();
        resolve_url.set_path(Self::PATH);

        Ok(Self {
            client,
            resolve_url,
            secret: config.secret().clone(),
        })
    }

    pub async fn resolve_token(
        &self,
        token: &SessionToken,
    ) -> Result<Option<Session>, PlatformError> {
        let response = self
            .client
            .post(self.resolve_url.clone())
            .bearer_auth(self.secret.expose())
            .json(&TokenOut {
                token: token.as_str(),
            })
            .send()
            .await?;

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

        let body = response.bytes().await?;
        let resolution: ResolutionIn =
            serde_json::from_slice(&body).map_err(|_| PlatformError::Misshapen)?;
        match resolution {
            ResolutionIn::Session(session) => Session::try_from(session).map(Some),
            ResolutionIn::Unknown => Ok(None),
        }
    }
}

impl Credentials for PlatformSessions {
    async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
        let session = self.resolve_token(token).await?;

        Ok(session)
    }
}

#[derive(Serialize)]
struct TokenOut<'a> {
    token: &'a str,
}

#[derive(Deserialize)]
#[serde(tag = "resolution", rename_all = "camelCase")]
enum ResolutionIn {
    Session(SessionIn),
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionIn {
    session: String,
    account: String,
    expires_at: u64,
}

// A session whose account or expiry the engine cannot hold is a misshapen answer, never papered over.
impl TryFrom<SessionIn> for Session {
    type Error = PlatformError;

    fn try_from(session: SessionIn) -> Result<Self, Self::Error> {
        let account = AccountId::new(&session.account).map_err(|_| PlatformError::Misshapen)?;
        let expires_at = EpochMs::new(session.expires_at).ok_or(PlatformError::Misshapen)?;

        Ok(Session::new(
            SessionId::new(&session.session),
            account,
            expires_at,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::Json;
    use axum::http::HeaderMap;
    use axum::routing::post;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use super::*;
    use crate::config::Variables;

    #[tokio::test]
    async fn the_platforms_answers_resolve_a_token_or_fail_by_what_the_door_said() {
        let door = axum::Router::new().route(
            PlatformSessions::PATH,
            post(async |headers: HeaderMap, Json(body): Json<Value>| {
                if headers["authorization"] != "Bearer Big secret" {
                    return (
                        StatusCode::UNAUTHORIZED,
                        Json(json!({"error": "unauthorized"})),
                    );
                }

                match body["token"].as_str() {
                    Some("john-web") => (
                        StatusCode::OK,
                        Json(json!({
                            "resolution": "session",
                            "session": "s-john-web",
                            "account": "John Doe",
                            "expiresAt": 200_000,
                        })),
                    ),
                    Some("restarting") => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({}))),
                    Some("odd-account") => (
                        StatusCode::OK,
                        Json(json!({
                            "resolution": "session",
                            "session": "s-odd",
                            "account": "",
                            "expiresAt": 200_000,
                        })),
                    ),
                    Some("odd-shape") => (StatusCode::OK, Json(json!({"session": null}))),
                    Some(_) | None => (StatusCode::OK, Json(json!({"resolution": "unknown"}))),
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, door).await });

        let gone = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();

        let platform = |url: String, secret: &str| {
            let variables = BTreeMap::from([
                ("ROADMAP_PLATFORM_URL".to_string(), url),
                ("ROADMAP_PLATFORM_SECRET".to_string(), secret.to_string()),
            ]);
            let config = PlatformConfig::new(&Variables::new(variables)).unwrap();
            PlatformSessions::new(&config).unwrap()
        };
        let sessions = platform(format!("http://{address}"), "Big secret");
        let strangers = platform(format!("http://{address}"), "Wrong secret");
        let unreachable = platform(format!("http://{gone}"), "Big secret");

        let mut resolutions = Vec::new();
        for token in [
            "john-web",
            "nobody",
            "restarting",
            "odd-account",
            "odd-shape",
        ] {
            resolutions.push(sessions.resolve_token(&SessionToken::new(token)).await);
        }
        resolutions.push(strangers.resolve_token(&SessionToken::new("john-web")).await);
        resolutions.push(unreachable.resolve_token(&SessionToken::new("john-web")).await);

        let john = AccountId::new("John Doe").unwrap();
        let john_web = Session::new(
            SessionId::new("s-john-web"),
            john,
            EpochMs::new(200_000).unwrap(),
        );
        assert_eq!(
            resolutions,
            [
                Ok(Some(john_web)),
                Ok(None),
                Err(PlatformError::Unavailable(StatusCode::SERVICE_UNAVAILABLE)),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Misshapen),
                Err(PlatformError::Refused(StatusCode::UNAUTHORIZED)),
                Err(PlatformError::Unreachable),
            ]
        );
    }

    #[test]
    fn a_platform_error_is_a_transient_or_faulted_resolution_worded_without_the_token() {
        let errors = [
            PlatformError::Unreachable,
            PlatformError::Late,
            PlatformError::Unavailable(StatusCode::BAD_GATEWAY),
            PlatformError::Refused(StatusCode::NOT_FOUND),
            PlatformError::Misshapen,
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
                 answered 502)",
                "fault: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered 404)",
                "fault: the sessions did not resolve a token (platform: POST /internal/credentials/resolve \
                 answered a body that is no resolution)",
            ]
        );
    }
}
