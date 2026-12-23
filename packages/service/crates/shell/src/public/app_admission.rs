use std::fmt;
use std::sync::Arc;

use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::{HeaderMap, StatusCode};
use sync_core::id::AccountId;
use sync_server::envelope::SentCredentials;
use sync_server::errors::CredentialsFault;
use sync_server::ports::principal::{Credentials, Principal};

use crate::failure::Failure;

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

impl From<AppInadmissible> for Failure {
    fn from(inadmissible: AppInadmissible) -> Self {
        match inadmissible {
            AppInadmissible::Unnamed | AppInadmissible::Malformed => {
                Self::refused(StatusCode::UNAUTHORIZED, "unauthenticated", &inadmissible)
            }
            AppInadmissible::Unresolved(_) => Self::busy(&inadmissible),
        }
    }
}

// Whose account an app's REST request reads or acts for, by the web's session cookie or a phone's bearer; none's is anyone.
pub struct AppAdmission<C> {
    credentials: Arc<C>,
}

impl<C: Credentials> AppAdmission<C> {
    pub fn new(credentials: Arc<C>) -> Self {
        Self { credentials }
    }

    pub async fn admit(&self, headers: &HeaderMap) -> Result<Option<AccountId>, AppInadmissible> {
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
            Some(Principal::Account(sessions)) => Ok(Some(sessions.account().clone())),
            Some(Principal::Anonymous) => Ok(None),
            None if lapsed_alone => Ok(None),
            None => Err(AppInadmissible::Unnamed),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use sync_core::clock::EpochMs;
    use sync_server::errors::AdapterReport;
    use sync_server::ports::principal::{Session, SessionId, SessionToken};

    use super::*;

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
                Ok(None) => "anyone".to_owned(),
                Ok(Some(account)) => account.as_str().to_owned(),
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
