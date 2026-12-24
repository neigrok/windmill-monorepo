use std::sync::Arc;

use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use service_mcp::protocol::RpcError;
use sync_server::envelope::SentCredentials;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::SessionToken;

use crate::credentials::credential::{Audience, Credential, CredentialSource, McpCredential};
use crate::product::Product;

// Why an MCP endpoint admits a request as no one, each answered as the request's own client can act on it.
#[derive(Debug)]
pub enum Inadmissible {
    NoBearer,
    Malformed,
    Unknown,
    Session,
    Unresolved(CredentialsFault),
}

impl Inadmissible {
    // Only a platform that could not be asked is worth asking again; every other cause needs another credential.
    pub fn status(&self) -> StatusCode {
        match self {
            Inadmissible::NoBearer
            | Inadmissible::Malformed
            | Inadmissible::Unknown
            | Inadmissible::Session => StatusCode::UNAUTHORIZED,
            Inadmissible::Unresolved(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    // Said before any message is read. Whom a `401` sends its client to for a token is the agents' gateway's to say.
    pub fn error(&self) -> RpcError {
        let told = match self {
            Inadmissible::NoBearer => return RpcError::no_bearer(),
            Inadmissible::Malformed => return RpcError::not_one_bearer(),
            Inadmissible::Unknown => "the bearer is unknown, expired or revoked",
            Inadmissible::Session => {
                "a session signs in to the app, not to MCP: send a personal MCP key or an OAuth token"
            }
            Inadmissible::Unresolved(_) => "the bearer could not be checked; retry shortly",
        };
        RpcError::new(-32001, told.to_owned())
    }
}

// What an MCP endpoint admits: a bearer carrying grants, never a session's.
pub struct McpAdmission<S> {
    product: Product,
    credentials: Arc<S>,
}

impl<S: CredentialSource> McpAdmission<S> {
    pub fn new(product: Product, credentials: Arc<S>) -> Self {
        Self {
            product,
            credentials,
        }
    }

    pub async fn admit(&self, headers: &HeaderMap) -> Result<McpCredential, Inadmissible> {
        let authorization: Vec<(&str, &[u8])> = headers
            .get_all(AUTHORIZATION)
            .iter()
            .map(|value| (AUTHORIZATION.as_str(), value.as_bytes()))
            .collect();
        let bearer = match SentCredentials::new(&authorization) {
            SentCredentials::Bearer(bearer) => bearer,
            SentCredentials::None => return Err(Inadmissible::NoBearer),
            SentCredentials::Unresolvable => return Err(Inadmissible::Malformed),
            SentCredentials::Cookie(_) | SentCredentials::Both { .. } => {
                unreachable!("admission reads the Authorization lines alone, never a cookie")
            }
        };

        let resolved = self.credentials.resolve(&SessionToken::new(&bearer), Audience::Mcp).await;
        match resolved {
            Ok(Some(Credential::Mcp(credential))) => Ok(credential),
            Ok(Some(Credential::Session(_))) => Err(Inadmissible::Session),
            Ok(None) => Err(Inadmissible::Unknown),
            Err(fault) => {
                let operation = self.product.operation("mcp.admission");
                tracing::warn!(operation, %fault, "a bearer could not be resolved");
                Err(Inadmissible::Unresolved(fault))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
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
    async fn a_bearer_alone_is_judged_and_each_refusal_says_what_was_sent() {
        let captured = CapturedLines::new();
        let _installed = captured.install();
        let product = Product::new("garden", 9000, 9001);
        let admission = McpAdmission::new(product, Arc::new(FakePlatform));

        let sent: [&[(&str, &str)]; 8] = [
            &[],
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
                Err(unadmitted) => Err((unadmitted.status().as_u16(), unadmitted.error())),
            };
            answered.push(answer);
        }

        let refused =
            |status: u16, message: &str| Err((status, RpcError::new(-32001, message.to_owned())));
        assert_eq!(
            answered,
            [
                refused(
                    401,
                    "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"
                ),
                refused(
                    401,
                    "the Authorization header must be sent once, as \"Bearer <token>\""
                ),
                refused(
                    401,
                    "the Authorization header must be sent once, as \"Bearer <token>\""
                ),
                refused(
                    401,
                    "a session signs in to the app, not to MCP: send a personal MCP key or an OAuth token"
                ),
                refused(401, "the bearer is unknown, expired or revoked"),
                refused(503, "the bearer could not be checked; retry shortly"),
                refused(401, "the bearer is unknown, expired or revoked"),
                Ok("k-john".to_owned()),
            ]
        );
        assert_eq!(captured.lines().matches("outage").count(), 0);
    }
}
