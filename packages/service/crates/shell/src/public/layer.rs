use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use service_process::rate_limit::{RateLimit, RateLimited};
use sync_http::head::{AddressSource, Peer};

use crate::product::Product;
use crate::public::cors::Cors;

// The service's own layer in front of every public route, the sync doors among them.
pub struct PublicLayer {
    operation: String,
    cors: Cors,
    rate_limit: RateLimit,
    addresses: AddressSource,
}

impl PublicLayer {
    pub fn new(
        product: Product,
        cors: Cors,
        rate_limit: RateLimit,
        addresses: AddressSource,
    ) -> Self {
        Self {
            operation: product.operation("public.rate_limit"),
            cors,
            rate_limit,
            addresses,
        }
    }

    pub fn wrap(self, routes: Router) -> Router {
        routes.layer(middleware::from_fn_with_state(Arc::new(self), Self::guard))
    }

    // A preflight is answered here, and none is counted.
    pub async fn guard(State(layer): State<Arc<Self>>, request: Request, next: Next) -> Response {
        let exposure = layer.cors.exposure(request.headers());
        if request.method() == Method::OPTIONS {
            return Cors::preflight(exposure);
        }

        let operation = &layer.operation;
        let peer = request.extensions().get::<Peer>().copied();
        let address = peer.and_then(|peer| layer.addresses.address(peer, request.headers()));
        match address {
            Some(address) if !layer.rate_limit.admit(address, Instant::now()) => {
                tracing::info!(
                    operation,
                    outcome = "rate_limited",
                    "a request is refused: its address is past {} requests a second",
                    RateLimit::PER_SECOND
                );
                let mut refused = RateLimited.into_response();
                exposure.dress(refused.headers_mut());
                return refused;
            }
            Some(_) => {}
            None => tracing::info!(
                operation,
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
    use std::net::{IpAddr, Ipv4Addr};

    use axum::body::{Body, to_bytes};
    use axum::http::{HeaderName, StatusCode};
    use axum::routing::get;
    use service_process::environment::Variables;
    use service_process::telemetry::CapturedLines;
    use tower::ServiceExt;

    use super::*;
    use crate::settings::AllowedOrigins;

    #[tokio::test]
    async fn the_layers_lines_name_no_address_origin_or_credential() {
        let variables =
            BTreeMap::from([("WINDMILL_APP_URL".into(), "https://windmill.works".into())]);
        let origins = AllowedOrigins::new(&Variables::new(variables)).unwrap();
        let addresses = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let routes = Router::new().route("/garden/v1/sync/hello", get(async || "Hello"));
        let layer = PublicLayer::new(
            Product::new("garden", 9000, 9001),
            Cors::new(origins),
            RateLimit::new(),
            addresses,
        );
        let service = layer.wrap(routes);
        let captured = CapturedLines::new();
        let _installed = captured.install();

        let mut statuses = Vec::new();
        for addressed in [true; 51].into_iter().chain([false]) {
            let mut request = Request::get("/garden/v1/sync/hello")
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

        let lines = captured.lines();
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
    async fn the_layers_429_is_dressed_as_any_answer_so_the_app_reads_it() {
        let variables =
            BTreeMap::from([("WINDMILL_APP_URL".into(), "https://windmill.works".into())]);
        let origins = AllowedOrigins::new(&Variables::new(variables)).unwrap();
        let addresses = AddressSource::Edge(HeaderName::from_static("cf-connecting-ip"));
        let routes = Router::new().route("/garden/v1/sync/hello", get(async || "Hello"));
        let layer = PublicLayer::new(
            Product::new("garden", 9000, 9001),
            Cors::new(origins),
            RateLimit::new(),
            addresses,
        );
        let service = layer.wrap(routes);
        let _installed = CapturedLines::new().install();

        let mut last = None;
        for _ in 0..51 {
            let mut request = Request::get("/garden/v1/sync/hello")
                .header("origin", "https://windmill.works")
                .header("cf-connecting-ip", "192.0.2.77")
                .body(Body::empty())
                .unwrap();
            request.extensions_mut().insert(Peer::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9))));
            last = Some(service.clone().oneshot(request).await.unwrap());
        }

        let refused = last.unwrap();
        let headers: Vec<(String, String)> = refused
            .headers()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
            .collect();
        let readable_by_the_app_with_its_cookie = [
            ("content-type", "application/json"),
            ("vary", "Origin"),
            ("access-control-allow-origin", "https://windmill.works"),
            ("access-control-allow-credentials", "true"),
            ("content-length", "46"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()));
        assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(headers, readable_by_the_app_with_its_cookie);
    }
}
