use std::convert::Infallible;
use std::sync::Arc;

use actions::action::Action;
use actions::identify_caller::{CallerRequest, IdentifyCaller};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use domain::account::AccountId;
use domain::caller::{Caller, Presented, SignedIn};
use domain::secrets::Digest;
use domain::session::UserAgent;
use sync_http::head::Peer;
use sync_server::client::ClientAddress;
use sync_server::envelope::SentCredentials;

use crate::app::App;
use crate::errors::ApiError;

// Whom the request is served as. Reading it is a use of the session, which rolls it forward.
pub struct Visitor(pub Caller);

impl Visitor {
    pub fn signed_in(&self, otherwise: &'static str) -> Result<&SignedIn, ApiError> {
        self.0.signed_in().ok_or_else(|| ApiError::unauthorized(otherwise))
    }

    // For a door open to anyone. Credentials that name nobody in particular are refused even there.
    pub fn account_if_any(&self) -> Result<Option<AccountId>, ApiError> {
        match &self.0 {
            Caller::SignedIn(signed_in) => Ok(Some(signed_in.account().id())),
            Caller::Anonymous | Caller::Lapsed => Ok(None),
            Caller::Refused => Err(ApiError::disagreeing_credentials()),
        }
    }
}

impl FromRequestParts<Arc<App>> for Visitor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiError> {
        let request = CallerRequest {
            presented: Sent::new(&parts.headers).presented(),
            user_agent: Sent::new(&parts.headers).user_agent(),
        };
        let caller = IdentifyCaller::new(app.workbench.clone()).run(&request).await?;

        Ok(Self(caller))
    }
}

// What a request's headers say of its sender.
pub struct Sent<'h> {
    headers: &'h HeaderMap,
}

impl<'h> Sent<'h> {
    pub fn new(headers: &'h HeaderMap) -> Self {
        Self { headers }
    }

    pub fn user_agent(&self) -> UserAgent {
        let named = self.headers.get(header::USER_AGENT);
        let name = named.and_then(|name| name.to_str().ok()).unwrap_or_default();
        UserAgent::new(name.to_owned())
    }

    pub fn presented(&self) -> Presented {
        match SentCredentials::new(&self.lines()) {
            SentCredentials::None => Presented::Nothing,
            SentCredentials::Unresolvable => Presented::Malformed,
            SentCredentials::Bearer(token) | SentCredentials::Cookie(token) => {
                Presented::One(Digest::new(&token))
            }
            SentCredentials::Both { cookie, bearer } => Presented::Both {
                cookie: Digest::new(&cookie),
                bearer: Digest::new(&bearer),
            },
        }
    }

    pub fn cookie(&self, name: &str) -> Option<&'h str> {
        let lines = self.headers.get_all(header::COOKIE).iter();
        lines
            .filter_map(|line| line.to_str().ok())
            .flat_map(|line| line.split(';'))
            .filter_map(|cookie| cookie.trim().split_once('='))
            .find(|(named, _)| *named == name)
            .map(|(_, value)| value)
    }

    pub fn tokens(&self) -> Vec<Digest> {
        SentCredentials::tokens(&self.lines()).into_iter().map(Digest::new).collect()
    }

    fn lines(&self) -> Vec<(&'h str, &'h [u8])> {
        self.headers.iter().map(|(name, value)| (name.as_str(), value.as_bytes())).collect()
    }
}

// The client's address as the edge names it, which the sign-in limits count by.
pub struct Client(pub Option<ClientAddress>);

impl FromRequestParts<Arc<App>> for Client {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Infallible> {
        let peer = parts.extensions.get::<Peer>().copied();
        Ok(Self(peer.and_then(|peer| {
            app.addresses.address(peer, &parts.headers)
        })))
    }
}
