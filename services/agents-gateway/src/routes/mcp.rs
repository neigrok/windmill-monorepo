use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{BodyDataStream, Bytes, HttpBody};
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
use sync_core::limits::ByteCount;
use sync_http::allowance::{Allowance, Share};
use sync_http::head::{AddressSource, Peer};
use sync_server::client::Client;
use tokio::time::{Instant, timeout};

use crate::errors::Refused;
use crate::gateway::Gateway;
use crate::relay::Exchange;
use crate::routes::protected_resource::ProtectedResource;
use crate::waits::Waits;

// The one address agents speak to. Whose bearer it is the services judge; here it only has to be there.
pub struct McpRoute {
    gateway: Gateway,
    exchanges: Arc<Allowance>,
    addresses: AddressSource,
    challenge: HeaderValue,
    waits: Waits,
}

impl McpRoute {
    pub const PATH: &str = "/mcp";
    pub const VERSION: &str = "mcp-protocol-version";

    // What an exchange takes beside its body: the services' lists, each 64 KiB at most by a test beside it, and a buffer each is read through. An answer passed on takes less, a few pieces of it however long it is.
    pub const EXCHANGE_HELD: ByteCount = ByteCount::new(160 * 1024);

    // How long the rest of a refused body is waited for: its client reads the refusal once it has sent it.
    pub const DISCARD: Duration = Duration::from_secs(5);

    pub fn new(
        gateway: Gateway,
        exchanges: Arc<Allowance>,
        addresses: AddressSource,
        api_url: &WebOrigin,
        waits: Waits,
    ) -> Self {
        let metadata_url = format!("{}{}", api_url.as_str(), ProtectedResource::PATH);
        let challenge = format!("Bearer resource_metadata=\"{metadata_url}\"");
        let Ok(challenge) = HeaderValue::from_str(&challenge) else {
            unreachable!("the metadata's url is an origin the config admitted and a path");
        };

        Self {
            gateway,
            exchanges,
            addresses,
            challenge,
            waits,
        }
    }

    pub fn router(self) -> Router {
        Router::new().route(Self::PATH, post(Self::post)).with_state(Arc::new(self))
    }

    // Every `401`, a service's as the gateway's own, says where to sign in.
    pub async fn post(State(route): State<Arc<Self>>, request: Request) -> Response {
        let began = Instant::now();
        let (head, body) = request.into_parts();
        let length = body.size_hint().upper();
        let mut body = body.into_data_stream();

        let mut response = match route.answer(&head, length, &mut body, began).await {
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

    // The share goes with the answer, in its extensions, and is given back as the last of it is written.
    pub async fn answer(
        &self,
        head: &Parts,
        length: Option<u64>,
        body: &mut BodyDataStream,
        began: Instant,
    ) -> Result<Response, Refused> {
        let bearer = Self::bearer(&head.headers)?;
        Self::check_version(&head.headers)?;

        let length = Self::held_length(length)?;
        let share = self.share(head, length)?;
        let reading = Self::read(body, length);
        let body = timeout(self.waits.body(), reading).await.map_err(|_| Refused::BodyLate)??;

        let exchange = Exchange::new(bearer, began + self.waits.answer());
        let mut response = self.gateway.answer(&exchange, &body).await?;
        response.extensions_mut().insert(Arc::new(share));
        Ok(response)
    }

    // The one `Authorization` line as it came, since it is a service that reads it.
    pub fn bearer(headers: &HeaderMap) -> Result<HeaderValue, Refused> {
        let mut lines = headers.get_all(AUTHORIZATION).iter();
        match (lines.next(), lines.next()) {
            (Some(bearer), None) => Ok(bearer.clone()),
            (Some(_), Some(_)) => Err(Refused::NotOneBearer),
            (None, _) if headers.contains_key(COOKIE) => Err(Refused::CookieUnread),
            (None, _) => Err(Refused::NoBearer),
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

    // How long a body may turn out: one that does not say is taken for the longest there may be.
    pub fn held_length(told: Option<u64>) -> Result<usize, Refused> {
        let most = PostedBody::MOST_BYTES;
        match told.map(usize::try_from) {
            None => Ok(most),
            Some(Ok(length)) if length <= most => Ok(length),
            Some(_) => Err(TransportRefusal::TooLong { most }.into()),
        }
    }

    // All the exchange will take is asked for before any of it is taken, so no call that ran is told there is no room. It is counted by the client's address, or by its peer's where the edge names none.
    pub fn share(&self, head: &Parts, length: usize) -> Result<Share, Refused> {
        let Some(peer) = head.extensions.get::<Peer>().copied() else {
            unreachable!("the listener tells each request its peer");
        };
        let address = self.addresses.address(peer, &head.headers).unwrap_or(peer.address());

        let mut share = self.exchanges.share(Client::Address(address))?;
        share.hold(length + Self::EXCHANGE_HELD.get())?;
        Ok(share)
    }

    pub async fn read(body: &mut BodyDataStream, length: usize) -> Result<Bytes, Refused> {
        let mut held = Vec::with_capacity(length);
        while let Some(data) = body.next().await {
            let data = data.map_err(Refused::BrokenOff)?;
            if held.len() + data.len() > length {
                let most = PostedBody::MOST_BYTES;
                return Err(TransportRefusal::TooLong { most }.into());
            }
            held.extend_from_slice(&data);
        }
        Ok(held.into())
    }
}
