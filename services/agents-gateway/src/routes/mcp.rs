use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{BodyDataStream, Bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, COOKIE, WWW_AUTHENTICATE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use futures_util::StreamExt;
use service_mcp::protocol::{PostedBody, TransportRefusal};
use service_mcp::protocol_version::ProtocolVersion;
use service_process::environment::WebOrigin;
use sync_http::allowance::{Allowance, Share};
use sync_http::head::{AddressSource, Peer};
use sync_server::client::Client;
use tokio::time::timeout;

use crate::errors::Refused;
use crate::gateway::Gateway;
use crate::routes::protected_resource::ProtectedResource;

// The one address agents speak to. Whose bearer it is the services judge; here it only has to be there.
pub struct McpRoute {
    gateway: Gateway,
    bodies: Arc<Allowance>,
    addresses: AddressSource,
    challenge: HeaderValue,
}

impl McpRoute {
    pub const PATH: &str = "/mcp";
    pub const VERSION: &str = "mcp-protocol-version";

    // How long the rest of a refused body is waited for: its client reads the refusal once it has sent it.
    pub const DISCARD: Duration = Duration::from_secs(5);

    pub fn new(
        gateway: Gateway,
        bodies: Arc<Allowance>,
        addresses: AddressSource,
        api_url: &WebOrigin,
    ) -> Self {
        let metadata_url = format!("{}{}", api_url.as_str(), ProtectedResource::PATH);
        let challenge = format!("Bearer resource_metadata=\"{metadata_url}\"");
        let Ok(challenge) = HeaderValue::from_str(&challenge) else {
            unreachable!("the metadata's url is an origin the config admitted and a path");
        };

        Self {
            gateway,
            bodies,
            addresses,
            challenge,
        }
    }

    pub fn router(self) -> Router {
        Router::new().route(Self::PATH, post(Self::post)).with_state(Arc::new(self))
    }

    // Every `401`, a service's as the gateway's own, says where to sign in.
    pub async fn post(State(route): State<Arc<Self>>, request: Request) -> Response {
        let began = Instant::now();
        let (head, body) = request.into_parts();
        let mut body = body.into_data_stream();

        let mut response = match route.answer(&head, &mut body).await {
            Ok(response) => response,
            Err(refused) => {
                tracing::info!(
                    operation = Gateway::OPERATION,
                    outcome = refused.outcome(),
                    status = refused.status().as_u16(),
                    duration_ms = began.elapsed().as_millis() as u64,
                    "a request is refused"
                );
                let rest = async { while let Some(Ok(_)) = body.next().await {} };
                let _discarded = timeout(Self::DISCARD, rest).await;
                refused.into_response()
            }
        };

        if response.status() == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(WWW_AUTHENTICATE, route.challenge.clone());
        }
        response
    }

    pub async fn answer(
        &self,
        head: &Parts,
        body: &mut BodyDataStream,
    ) -> Result<Response, Refused> {
        let authorization = Self::authorization(&head.headers)?;
        Self::check_version(&head.headers)?;

        let mut share = self.share(head)?;
        let body = Self::read(body, &mut share).await?;

        self.gateway.answer(&authorization, &body).await
    }

    // Every line of it as it came, since it is a service that reads them.
    pub fn authorization(headers: &HeaderMap) -> Result<HeaderMap, Refused> {
        let mut authorization = HeaderMap::new();
        for line in headers.get_all(AUTHORIZATION) {
            authorization.append(AUTHORIZATION, line.clone());
        }

        match authorization.is_empty() {
            false => Ok(authorization),
            true if headers.contains_key(COOKIE) => Err(Refused::CookieUnread),
            true => Err(Refused::NoBearer),
        }
    }

    // A request that names no version is of a revision before the header, which the protocol has us serve.
    pub fn check_version(headers: &HeaderMap) -> Result<(), Refused> {
        let Some(version) = headers.get(Self::VERSION) else {
            return Ok(());
        };

        let version = String::from_utf8_lossy(version.as_bytes());
        match ProtocolVersion::named(&version) {
            Some(_) => Ok(()),
            None => Err(TransportRefusal::VersionUnsupported(version.into_owned()).into()),
        }
    }

    // Counted by the client's address, or by its peer's where the edge names none.
    pub fn share(&self, head: &Parts) -> Result<Share, Refused> {
        let Some(peer) = head.extensions.get::<Peer>().copied() else {
            unreachable!("the listener tells each request its peer");
        };
        let address = self.addresses.address(peer, &head.headers).unwrap_or(peer.address());

        let share = self.bodies.share(Client::Address(address))?;
        Ok(share)
    }

    pub async fn read(body: &mut BodyDataStream, share: &mut Share) -> Result<Bytes, Refused> {
        let mut held = Vec::new();
        while let Some(data) = body.next().await {
            let data = data.map_err(Refused::BrokenOff)?;
            if held.len() + data.len() > PostedBody::MOST_BYTES {
                let most = PostedBody::MOST_BYTES;
                return Err(TransportRefusal::TooLong { most }.into());
            }
            held.extend_from_slice(&data);
            share.hold(held.capacity())?;
        }
        Ok(held.into())
    }
}
