use std::fmt;
use std::sync::Arc;

use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use domain::ids::AccountId as DomainAccount;
use domain::reads::reader::Reader;
use serde_json::json;
use sync_server::envelope::SentCredentials;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Credentials, Principal, SessionToken};

use crate::credentials::credential::{Audience, Credential, CredentialSource, McpCredential};

// Why `/roadmap/mcp` admits a request as no one, each answered as the request's own client can act on it.
#[derive(Debug)]
pub enum Inadmissible {
    NoBearer,
    CookieUnread,
    Malformed,
    Unknown,
    Session,
    Unresolved(CredentialsFault),
}

// A request refused before any message is read, which answers itself: a 401 names the metadata of who issues tokens.
#[derive(Debug)]
pub struct Unadmitted {
    cause: Inadmissible,
    challenge: HeaderValue,
}

impl Inadmissible {
    // Only a platform that could not be asked is the server's to retry; every other cause needs another credential.
    pub fn status(&self) -> StatusCode {
        match self {
            Inadmissible::NoBearer
            | Inadmissible::CookieUnread
            | Inadmissible::Malformed
            | Inadmissible::Unknown
            | Inadmissible::Session => StatusCode::UNAUTHORIZED,
            Inadmissible::Unresolved(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

impl fmt::Display for Inadmissible {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Inadmissible::NoBearer => write!(
                formatter,
                "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"
            ),
            Inadmissible::CookieUnread => write!(
                formatter,
                "MCP reads no cookie: send a personal MCP key or an OAuth token as an Authorization bearer"
            ),
            Inadmissible::Malformed => write!(
                formatter,
                "the Authorization header must be sent once, as \"Bearer <token>\""
            ),
            Inadmissible::Unknown => write!(formatter, "the bearer is unknown, expired or revoked"),
            Inadmissible::Session => write!(
                formatter,
                "a session signs in to the app, not to MCP: send a personal MCP key or an OAuth token"
            ),
            Inadmissible::Unresolved(_) => {
                write!(formatter, "the bearer could not be checked; retry shortly")
            }
        }
    }
}

impl IntoResponse for Unadmitted {
    fn into_response(self) -> Response {
        let status = self.cause.status();
        let body = json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": {"code": -32001, "message": self.cause.to_string()},
        });

        let mut response = (
            status,
            [(CONTENT_TYPE, "application/json")],
            body.to_string(),
        )
            .into_response();
        if status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(WWW_AUTHENTICATE, self.challenge);
        }
        response
    }
}

// What `/roadmap/mcp` admits (§8.2): a bearer carrying grants, never a cookie, so no page calls MCP as its visitor.
pub struct McpAdmission<S> {
    credentials: Arc<S>,
    challenge: HeaderValue,
}

impl<S: CredentialSource> McpAdmission<S> {
    pub fn new(credentials: Arc<S>, metadata_url: &str) -> Self {
        let challenge = format!("Bearer resource_metadata=\"{metadata_url}\"");
        let Ok(challenge) = HeaderValue::from_str(&challenge) else {
            unreachable!("the metadata url is built from an origin the config admitted and a path");
        };

        Self {
            credentials,
            challenge,
        }
    }

    pub async fn admit(&self, headers: &HeaderMap) -> Result<McpCredential, Unadmitted> {
        let unadmitted = |cause: Inadmissible| Unadmitted {
            cause,
            challenge: self.challenge.clone(),
        };
        let authorization: Vec<(&str, &[u8])> = headers
            .get_all(AUTHORIZATION)
            .iter()
            .map(|value| (AUTHORIZATION.as_str(), value.as_bytes()))
            .collect();
        let bearer = match SentCredentials::new(&authorization) {
            SentCredentials::Bearer(bearer) => bearer,
            SentCredentials::None if headers.contains_key(COOKIE) => {
                return Err(unadmitted(Inadmissible::CookieUnread));
            }
            SentCredentials::None => return Err(unadmitted(Inadmissible::NoBearer)),
            SentCredentials::Unresolvable => return Err(unadmitted(Inadmissible::Malformed)),
            SentCredentials::Cookie(_) | SentCredentials::Both { .. } => {
                unreachable!("admission reads the Authorization lines alone, never a cookie")
            }
        };

        let resolved = self.credentials.resolve(&SessionToken::new(&bearer), Audience::Mcp).await;
        match resolved {
            Ok(Some(Credential::Mcp(credential))) => Ok(credential),
            Ok(Some(Credential::Session(_))) => Err(unadmitted(Inadmissible::Session)),
            Ok(None) => Err(unadmitted(Inadmissible::Unknown)),
            Err(fault) => {
                tracing::warn!(operation = "roadmap.mcp.admission", %fault, "a bearer could not be resolved");
                Err(unadmitted(Inadmissible::Unresolved(fault)))
            }
        }
    }
}

// Why an app's REST request is admitted as no one: its credentials are malformed, name no one account, or went unasked.
#[derive(Debug)]
pub enum AppInadmissible {
    Malformed,
    Unnamed,
    Unresolved(CredentialsFault),
}

impl fmt::Display for AppInadmissible {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppInadmissible::Malformed => write!(
                formatter,
                "the request's credentials are malformed: send at most one Authorization: Bearer token and one wm_session cookie"
            ),
            AppInadmissible::Unnamed => write!(
                formatter,
                "Sign in again: this request's credentials do not name one signed-in account."
            ),
            AppInadmissible::Unresolved(fault) => {
                write!(
                    formatter,
                    "the request's credentials could not be checked: {fault}"
                )
            }
        }
    }
}

// Who an app's REST request reads or acts as (§8.2), by the web's session cookie or the iPhone's bearer.
pub struct AppAdmission<C> {
    credentials: Arc<C>,
}

impl<C: Credentials> AppAdmission<C> {
    pub fn new(credentials: Arc<C>) -> Self {
        Self { credentials }
    }

    pub async fn admit(&self, headers: &HeaderMap) -> Result<Reader, AppInadmissible> {
        let lines: Vec<(&str, &[u8])> = headers
            .iter()
            .filter(|(name, _)| **name == AUTHORIZATION || **name == COOKIE)
            .map(|(name, value)| (name.as_str(), value.as_bytes()))
            .collect();
        let sent = SentCredentials::new(&lines);
        let lapsed_alone = match sent {
            SentCredentials::Unresolvable => return Err(AppInadmissible::Malformed),
            SentCredentials::Bearer(_) | SentCredentials::Cookie(_) => true,
            SentCredentials::None | SentCredentials::Both { .. } => false,
        };

        let resolved = sent.resolve(self.credentials.as_ref()).await;
        match resolved.map_err(AppInadmissible::Unresolved)? {
            Some(Principal::Account(sessions)) => Ok(Reader::Account(DomainAccount::new(
                sessions.account().as_str(),
            ))),
            Some(Principal::Anonymous) => Ok(Reader::Anonymous),
            None if lapsed_alone => Ok(Reader::Anonymous),
            None => Err(AppInadmissible::Unnamed),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use domain::plans::planned::Grant;
    use serde_json::Value;
    use sync_core::clock::EpochMs;
    use sync_core::id::AccountId;
    use sync_server::errors::AdapterReport;
    use sync_server::ports::principal::{Session, SessionId};

    use super::*;
    use crate::credentials::credential::{CredentialId, McpKind};
    use crate::telemetry::CapturedLines;

    // The platform as admission meets it: John's read key, his app session, an outage, and no one else.
    struct FakePlatform;

    impl CredentialSource for FakePlatform {
        async fn resolve(
            &self,
            token: &SessionToken,
            _audience: Audience,
        ) -> Result<Option<Credential>, CredentialsFault> {
            let john = AccountId::new("john-doe").unwrap();
            match token.as_str() {
                "john-doe-key" => {
                    let key = McpCredential::new(
                        McpKind::Key,
                        CredentialId::new("k-john"),
                        john,
                        None,
                        vec![Grant::Read],
                    );
                    Ok(Some(Credential::Mcp(key)))
                }
                "john-doe-session" => {
                    let expires_at = EpochMs::new(4_102_444_800_000).unwrap();
                    let session = Session::new(SessionId::new("s-john"), john, expires_at);
                    Ok(Some(Credential::Session(session)))
                }
                "outage" => {
                    let report = AdapterReport::new("platform", "John Doe's platform restarts");
                    Err(CredentialsFault::Transient(report))
                }
                _ => Ok(None),
            }
        }
    }

    #[tokio::test]
    async fn a_bearer_alone_is_judged_never_a_cookie_and_each_refusal_says_what_was_sent() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let admission = McpAdmission::new(
            Arc::new(FakePlatform),
            "https://api.windmill.works/metadata",
        );

        let sent: [&[(&str, &str)]; 9] = [
            &[],
            &[("cookie", "wm_session=john-doe-key")],
            &[
                ("authorization", "Bearer john-doe-key"),
                ("authorization", "Bearer john-doe-key"),
            ],
            &[("authorization", "Basic am9obi1kb2U=")],
            &[("authorization", "Bearer john-doe-session")],
            &[("authorization", "Bearer jane-roe-key")],
            &[("authorization", "Bearer outage")],
            &[
                ("authorization", "Bearer jane-roe-key"),
                ("cookie", "wm_session=john-doe-key"),
            ],
            &[
                ("authorization", "Bearer john-doe-key"),
                ("cookie", "wm_session=one; wm_session=two"),
            ],
        ];
        let mut answered = Vec::new();
        for lines in sent {
            let mut headers = HeaderMap::new();
            for (name, value) in lines {
                headers.append(*name, HeaderValue::from_static(value));
            }

            let answer = match admission.admit(&headers).await {
                Ok(credential) => Ok(credential.id().as_str().to_owned()),
                Err(unadmitted) => {
                    let refused = unadmitted.into_response();
                    let status = refused.status().as_u16();
                    let challenge = refused
                        .headers()
                        .get(WWW_AUTHENTICATE)
                        .map(|value| value.to_str().unwrap().to_owned());
                    let body = to_bytes(refused.into_body(), 1_024).await.unwrap();
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    Err((status, challenge, body))
                }
            };
            answered.push(answer);
        }

        let challenge =
            Some("Bearer resource_metadata=\"https://api.windmill.works/metadata\"".to_owned());
        let refused = |status: u16, challenge: &Option<String>, message: &str| {
            let body = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32001, "message": message}});
            Err((status, challenge.clone(), body))
        };
        assert_eq!(
            answered,
            [
                refused(
                    401,
                    &challenge,
                    "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"
                ),
                refused(
                    401,
                    &challenge,
                    "MCP reads no cookie: send a personal MCP key or an OAuth token as an Authorization bearer"
                ),
                refused(
                    401,
                    &challenge,
                    "the Authorization header must be sent once, as \"Bearer <token>\""
                ),
                refused(
                    401,
                    &challenge,
                    "the Authorization header must be sent once, as \"Bearer <token>\""
                ),
                refused(
                    401,
                    &challenge,
                    "a session signs in to the app, not to MCP: send a personal MCP key or an OAuth token"
                ),
                refused(401, &challenge, "the bearer is unknown, expired or revoked"),
                refused(503, &None, "the bearer could not be checked; retry shortly"),
                refused(401, &challenge, "the bearer is unknown, expired or revoked"),
                Ok("k-john".to_owned()),
            ]
        );
        assert_eq!(captured.lines().matches("outage").count(), 0);
    }

    // The sessions an app's request may carry: John's and Jane's, an outage, and no one else.
    struct FakeSessions;

    impl Credentials for FakeSessions {
        async fn resolve(&self, token: &SessionToken) -> Result<Option<Session>, CredentialsFault> {
            let expires_at = EpochMs::new(4_102_444_800_000).unwrap();
            let session = |id: &str, account: &str| {
                let account = AccountId::new(account).unwrap();
                Ok(Some(Session::new(SessionId::new(id), account, expires_at)))
            };
            match token.as_str() {
                "john-doe-session" => session("s-john", "john-doe"),
                "jane-roe-session" => session("s-jane", "jane-roe"),
                "outage" => {
                    let report = AdapterReport::new("platform", "John Doe's platform restarts");
                    Err(CredentialsFault::Transient(report))
                }
                _ => Ok(None),
            }
        }
    }

    #[tokio::test]
    async fn an_app_reads_as_its_session_or_anyone_when_a_lone_one_lapsed_and_two_that_disagree_are_refused()
     {
        let admission = AppAdmission::new(Arc::new(FakeSessions));

        let sent: [&[(&str, &str)]; 8] = [
            &[],
            &[("cookie", "theme=dark; wm_session=john-doe-session")],
            &[(
                "cookie",
                "wm_session=john-doe-session; wm_session=jane-roe-session",
            )],
            &[("authorization", "Bearer jane-roe-session")],
            &[("authorization", "Bearer lapsed-session")],
            &[
                ("authorization", "Bearer john-doe-session"),
                ("cookie", "wm_session=john-doe-session"),
            ],
            &[
                ("authorization", "Bearer john-doe-session"),
                ("cookie", "wm_session=jane-roe-session"),
            ],
            &[("authorization", "Bearer outage")],
        ];
        let mut answered = Vec::new();
        for lines in sent {
            let mut headers = HeaderMap::new();
            for (name, value) in lines {
                headers.append(*name, HeaderValue::from_static(value));
            }

            let answer = match admission.admit(&headers).await {
                Ok(Reader::Anonymous) => "anyone".to_owned(),
                Ok(Reader::Account(account)) => account.as_str().to_owned(),
                Err(inadmissible) => inadmissible.to_string(),
            };
            answered.push(answer);
        }

        assert_eq!(
            answered,
            [
                "anyone",
                "john-doe",
                "the request's credentials are malformed: send at most one Authorization: Bearer token and one wm_session cookie",
                "jane-roe",
                "anyone",
                "john-doe",
                "Sign in again: this request's credentials do not name one signed-in account.",
                "the request's credentials could not be checked: transient: the sessions did not resolve a token \
                 (platform: John Doe's platform restarts)",
            ]
        );
    }
}
