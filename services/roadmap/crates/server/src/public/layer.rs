use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use sync_http::head::{AddressSource, Peer};

use crate::errors::Refusal;
use crate::public::cors::{Cors, Exposure};
use crate::public::rate_limit::RateLimit;

// The service's own layer in front of every public route, the sync doors among them (roadmap-service.md §8.1).
pub struct PublicLayer {
    cors: Cors,
    rate_limit: RateLimit,
    addresses: AddressSource,
}

impl PublicLayer {
    pub fn new(cors: Cors, rate_limit: RateLimit, addresses: AddressSource) -> Self {
        Self {
            cors,
            rate_limit,
            addresses,
        }
    }

    pub fn wrap(self, routes: Router) -> Router {
        routes.layer(middleware::from_fn_with_state(Arc::new(self), Self::guard))
    }

    // A preflight is answered here unless its route has a policy of its own, and no preflight is counted.
    pub async fn guard(State(layer): State<Arc<Self>>, request: Request, next: Next) -> Response {
        let exposure = layer.cors.exposure(request.uri().path(), request.headers());
        let preflight = request.method() == Method::OPTIONS;
        if preflight && exposure != Exposure::Own {
            return Cors::preflight(exposure);
        }

        let peer = request.extensions().get::<Peer>().copied();
        let address = peer.and_then(|peer| layer.addresses.address(peer, request.headers()));
        match address {
            Some(address) if !preflight && !layer.rate_limit.admit(address, Instant::now()) => {
                tracing::info!(
                    operation = "roadmap.public.rate_limit",
                    outcome = "rate_limited",
                    "a request is refused: its address is past {} requests a second",
                    RateLimit::PER_SECOND
                );
                let mut refused = Refusal::RateLimited.into_response();
                exposure.dress(refused.headers_mut());
                return refused;
            }
            Some(_) => {}
            None => tracing::info!(
                operation = "roadmap.public.rate_limit",
                addressed = false,
                "a request is not counted: the edge named no one address for its client"
            ),
        }

        let mut response = next.run(request).await;
        exposure.dress(response.headers_mut());
        response
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::{HeaderMap, HeaderName, StatusCode};
    use axum::routing::{any, get};
    use tower::ServiceExt;
    use tracing_subscriber::fmt::MakeWriter;
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;
    use crate::config::{AllowedOrigins, Variables};
    use crate::telemetry::Telemetry;

    #[derive(Clone)]
    struct CapturedLines(Arc<Mutex<Vec<u8>>>);

    impl io::Write for CapturedLines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let mut lines = self.0.lock().unwrap();
            lines.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'writer> MakeWriter<'writer> for CapturedLines {
        type Writer = Self;

        fn make_writer(&'writer self) -> Self::Writer {
            self.clone()
        }
    }

    #[tokio::test]
    async fn the_layers_lines_name_no_address_origin_or_credential() {
        let variables =
            BTreeMap::from([("WINDMILL_APP_URL".into(), "https://windmill.works".into())]);
        let origins = AllowedOrigins::new(&Variables::new(variables)).unwrap();
        let addresses = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let routes = Router::new().route("/roadmap/v1/sync/hello", get(async || "Hello"));
        let layer = PublicLayer::new(Cors::new(origins), RateLimit::new(), addresses);
        let service = layer.wrap(routes);

        let captured = CapturedLines(Arc::new(Mutex::new(Vec::new())));
        let subscriber =
            tracing_subscriber::registry().with(Telemetry::json_lines(captured.clone()));
        let _lines = tracing::subscriber::set_default(subscriber);

        let mut statuses = Vec::new();
        for addressed in [true; 51].into_iter().chain([false]) {
            let mut request = Request::get("/roadmap/v1/sync/hello")
                .header("origin", "https://john-doe.example")
                .header("authorization", "Bearer John Doe's token")
                .header("cookie", "wm_session=John Doe's cookie")
                .body(Body::empty())
                .unwrap();
            request.extensions_mut().insert(Peer::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9))));
            if addressed {
                request.headers_mut().insert("cf-connecting-ip", "192.0.2.77".parse().unwrap());
            }
            let response = service.clone().oneshot(request).await.unwrap();
            statuses.push(response.status());
            to_bytes(response.into_body(), 1_024).await.unwrap();
        }

        let lines = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        let named: Vec<&str> = ["john-doe", "John Doe", "192.0.2.77", "10.0.0.9"]
            .into_iter()
            .filter(|identifying| lines.contains(identifying))
            .collect();
        let expected_statuses: Vec<StatusCode> = (0..52)
            .map(|request| match request {
                50 => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::OK,
            })
            .collect();
        assert_eq!(statuses, expected_statuses);
        assert_eq!(lines.lines().count(), 2);
        assert_eq!(named, Vec::<&str>::new());
    }

    #[tokio::test]
    async fn a_route_with_a_policy_of_its_own_keeps_its_answers_and_its_preflights_go_uncounted() {
        let variables =
            BTreeMap::from([("WINDMILL_APP_URL".into(), "https://windmill.works".into())]);
        let origins = AllowedOrigins::new(&Variables::new(variables)).unwrap();
        let addresses = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let own_policy = [
            ("access-control-allow-origin", "*"),
            ("access-control-expose-headers", "Mcp-Session-Id"),
        ];
        let routes = Router::new().route("/roadmap/mcp", any(async move || (own_policy, "MCP")));
        let layer = PublicLayer::new(Cors::new(origins), RateLimit::new(), addresses);
        let service = layer.wrap(routes);

        let mut statuses = Vec::new();
        let mut headers = Vec::new();
        for method in std::iter::repeat_n(Method::OPTIONS, 60).chain([Method::POST]) {
            let mut request = Request::builder()
                .method(method)
                .uri("/roadmap/mcp")
                .header("origin", "https://windmill.works")
                .header("cf-connecting-ip", "192.0.2.77")
                .body(Body::empty())
                .unwrap();
            request.extensions_mut().insert(Peer::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9))));
            let response = service.clone().oneshot(request).await.unwrap();
            statuses.push(response.status());
            headers.push(response.headers().clone());
        }

        let lines = |headers: &HeaderMap| -> Vec<(String, String)> {
            headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
                .collect()
        };
        let own_answer = [
            ("content-type", "text/plain; charset=utf-8"),
            ("access-control-allow-origin", "*"),
            ("access-control-expose-headers", "Mcp-Session-Id"),
            ("content-length", "3"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()));
        assert_eq!(statuses, [StatusCode::OK; 61]);
        assert_eq!(lines(&headers[0]), own_answer);
        assert_eq!(lines(&headers[60]), own_answer);
    }
}
