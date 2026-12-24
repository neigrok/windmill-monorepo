use std::fmt;
use std::sync::Arc;

use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use sync_server::envelope::SentCredentials;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::SessionToken;

use crate::credentials::credential::{Audience, Credential, CredentialSource, McpCredential};
use crate::product::Product;

// Why an MCP endpoint admits a request as no one, each answered as the request's own client can act on it.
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

// What an MCP endpoint admits: a bearer carrying grants, never a cookie, so no page calls MCP as its visitor.
pub struct McpAdmission<S> {
    product: Product,
    credentials: Arc<S>,
    challenge: HeaderValue,
}

impl<S: CredentialSource> McpAdmission<S> {
    pub fn new(product: Product, credentials: Arc<S>, metadata_url: &str) -> Self {
        let challenge = format!("Bearer resource_metadata=\"{metadata_url}\"");
        let Ok(challenge) = HeaderValue::from_str(&challenge) else {
            unreachable!("the metadata url is built from an origin the config admitted and a path");
        };

        Self {
            product,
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
                let operation = self.product.operation("mcp.admission");
                tracing::warn!(operation, %fault, "a bearer could not be resolved");
                Err(unadmitted(Inadmissible::Unresolved(fault)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use serde_json::Value;
    use service_mcp::tools::AgentName;
    use service_process::telemetry::CapturedLines;
    use sync_core::clock::EpochMs;
    use sync_core::id::AccountId;
    use sync_server::errors::AdapterReport;
    use sync_server::ports::principal::{Session, SessionId};

    use super::*;
    use crate::credentials::credential::{AppSession, CredentialId, McpKind};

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
                        AgentName::new("Big laptop"),
                        None,
                        vec!["garden:read".to_owned()],
                    );
                    Ok(Some(Credential::Mcp(key)))
                }
                "john-doe-session" => {
                    let expires_at = EpochMs::new(4_102_444_800_000).unwrap();
                    let session = Session::new(SessionId::new("s-john"), john, expires_at);
                    Ok(Some(Credential::Session(AppSession::new(session, false))))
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
            Product::new("garden", 9000, 9001),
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
}
