use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use service_web::failure::Failure;
use service_web::secret::Secret;

use crate::errors::InternalError;
use crate::internal::doors::InternalErrorOut;
use crate::product::Product;

// What every internal door but `/health` asks for first: the secret the platform sends as its bearer.
pub struct InternalSecret {
    product: Product,
    secret: Secret,
}

impl InternalSecret {
    pub fn new(product: Product, secret: Secret) -> Self {
        Self { product, secret }
    }

    // The doors behind the secret, whichever method they are asked by, and what a router answers for no door of its own.
    pub fn guard(self, doors: Router) -> Router {
        doors.layer(middleware::from_fn_with_state(
            Arc::new(self),
            Self::require,
        ))
    }

    // A door's request names the internal secret as its bearer, or is answered `401` before the door sees it.
    pub async fn require(State(guard): State<Arc<Self>>, request: Request, next: Next) -> Response {
        let presented = request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "));
        if presented.is_some_and(|presented| guard.secret.admits(presented)) {
            return next.run(request).await;
        }

        let product = guard.product;
        tracing::warn!(
            operation = product.operation("internal.secret"),
            outcome = "unauthorized",
            method = %request.method(),
            path = request.uri().path(),
            "an internal door was asked without the internal secret"
        );

        let refused = Failure::from(InternalError::Unauthorized { product });
        InternalErrorOut::new(product, &refused).into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::{get, post};
    use service_process::telemetry::CapturedLines;
    use tower::ServiceExt;

    use super::*;

    // The doors a product mounts behind the secret, beside the one that is open.
    fn doors(own: Router) -> Router {
        let secret = Secret::new("Big internal secret");
        let guard = InternalSecret::new(Product::new("garden", 9000, 9001), secret);

        Router::new().route("/health", get(async || "ok")).merge(guard.guard(own))
    }

    // The statuses of a path asked without the secret, and with it.
    async fn asked(doors: &Router, method: &str, path: &str) -> [u16; 2] {
        let mut statuses = [0; 2];
        for (status, bearer) in statuses.iter_mut().zip(["Bearer no", "Bearer Big internal secret"])
        {
            let request = Request::builder().method(method).uri(path).header(AUTHORIZATION, bearer);
            let request = request.body(Body::empty()).unwrap();
            *status = doors.clone().oneshot(request).await.unwrap().status().as_u16();
        }
        statuses
    }

    #[tokio::test]
    async fn a_products_own_fallback_answers_no_one_without_the_secret() {
        let _installed = CapturedLines::new().install();
        let own = Router::new()
            .route("/internal/seedlings", post(async || "planted"))
            .fallback(async || "no such door");
        let doors = doors(own);

        assert_eq!(
            asked(&doors, "POST", "/internal/seedlings").await,
            [401, 200]
        );
        assert_eq!(
            asked(&doors, "GET", "/internal/seedlings").await,
            [401, 405]
        );
        assert_eq!(asked(&doors, "GET", "/internal/weeds").await, [401, 200]);
        assert_eq!(asked(&doors, "GET", "/health").await, [200, 200]);
    }

    #[tokio::test]
    async fn a_nested_routers_fallback_answers_no_one_without_the_secret() {
        let _installed = CapturedLines::new().install();
        let beds =
            Router::new().route("/roses", get(async || "red")).fallback(async || "no such bed");
        let doors = doors(Router::new().nest("/internal/beds", beds));

        assert_eq!(
            asked(&doors, "GET", "/internal/beds/roses").await,
            [401, 200]
        );
        assert_eq!(
            asked(&doors, "GET", "/internal/beds/weeds").await,
            [401, 200]
        );
    }

    #[tokio::test]
    async fn a_path_that_is_no_door_is_told_to_no_one_without_the_secret() {
        let _installed = CapturedLines::new().install();
        let own = Router::new().route("/internal/seedlings", post(async || "planted"));
        let doors = doors(own);

        assert_eq!(asked(&doors, "GET", "/internal/weeds").await, [401, 404]);
    }
}
