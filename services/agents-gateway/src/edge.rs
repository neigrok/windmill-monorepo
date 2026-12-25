use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use service_mcp::protocol::TransportRefusal;
use service_process::rate_limit::{RateLimit, RateLimited};
use sync_http::head::{AddressSource, Peer};

use crate::cors::{Exposure, McpOrigins};
use crate::errors::Refused;

// What stands in front of both public routes: a page's origin, then an address's 25 requests a second. The services behind count neither.
pub struct Edge {
    origins: McpOrigins,
    rate_limit: RateLimit,
    addresses: AddressSource,
}

impl Edge {
    pub const OPERATION: &str = "gateway.edge";

    pub fn new(origins: McpOrigins, addresses: AddressSource) -> Self {
        Self {
            origins,
            rate_limit: RateLimit::new(),
            addresses,
        }
    }

    pub fn wrap(self, routes: Router) -> Router {
        routes.layer(middleware::from_fn_with_state(Arc::new(self), Self::guard))
    }

    // A preflight is answered here, and none is counted.
    pub async fn guard(State(edge): State<Arc<Self>>, request: Request, next: Next) -> Response {
        let exposure = edge.origins.exposure(request.headers());
        if request.method() == Method::OPTIONS {
            return exposure.preflight();
        }

        let mut response = match edge.refusal(&exposure, &request) {
            Some(refusal) => refusal,
            None => next.run(request).await,
        };
        exposure.dress(response.headers_mut());
        response
    }

    pub fn refusal(&self, exposure: &Exposure, request: &Request) -> Option<Response> {
        if *exposure == Exposure::Refused {
            tracing::info!(
                operation = Self::OPERATION,
                outcome = "origin_refused",
                "a request is refused: a page of another origin sent it"
            );
            return Some(Refused::Transport(TransportRefusal::OriginRefused).into_response());
        }

        let peer = request.extensions().get::<Peer>().copied();
        let address = peer.and_then(|peer| self.addresses.address(peer, request.headers()));
        let Some(address) = address else {
            tracing::info!(
                operation = Self::OPERATION,
                addressed = false,
                "a request is not counted: the edge named no one address for its client"
            );
            return None;
        };
        if self.rate_limit.admit(address, Instant::now()) {
            return None;
        }

        tracing::info!(
            operation = Self::OPERATION,
            outcome = "rate_limited",
            "a request is refused: its address is past {} requests a second",
            RateLimit::PER_SECOND
        );
        Some(RateLimited.into_response())
    }
}
