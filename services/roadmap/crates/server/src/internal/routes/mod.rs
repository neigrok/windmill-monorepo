pub mod account_footprint;
pub mod erase_account;
pub mod health;
pub mod put_account;
pub mod revoke_credential;

use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use sqlx::PgPool;

use crate::config::Secret;
use crate::credentials::platform::PlatformCredentials;
use crate::credentials::revocation::Revocation;
use crate::errors::{InternalError, InternalOutcome};
use crate::internal::accounts::Accounts;

// The internal listener's doors, which only the services beside this one reach: `/health` open, the rest guarded.
pub fn router<A: Accounts>(pool: PgPool, secret: Secret, doors: InternalDoors<A>) -> Router {
    let account = put(put_account::put_account::<A>).delete(erase_account::erase_account::<A>);
    let guarded = Router::new()
        .route("/internal/accounts/{id}", account)
        .route(
            "/internal/accounts/{id}/footprint",
            get(account_footprint::account_footprint::<A>),
        )
        .route(
            "/internal/credentials/{id}/revoke",
            post(revoke_credential::revoke_credential::<A>),
        )
        .route_layer(middleware::from_fn_with_state(
            Arc::new(secret),
            require_secret,
        ))
        .with_state(Arc::new(doors));

    Router::new().route("/health", get(health::health)).with_state(pool).merge(guarded)
}

// A door's request names the internal secret as its bearer, or is answered 401 before the door sees it.
pub async fn require_secret(
    State(secret): State<Arc<Secret>>,
    request: Request,
    next: Next,
) -> Response {
    let presented = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if presented.is_some_and(|presented| secret.admits(presented)) {
        return next.run(request).await;
    }

    tracing::warn!(
        operation = "roadmap.internal.secret",
        outcome = "unauthorized",
        method = %request.method(),
        path = request.uri().path(),
        "an internal door was asked without the internal secret"
    );
    StatusCode::UNAUTHORIZED.into_response()
}

// What the doors behind the secret act through: the account operations and a credential's revocation.
pub struct InternalDoors<A> {
    accounts: A,
    revocation: Revocation<PlatformCredentials>,
}

impl<A: Accounts> InternalDoors<A> {
    pub fn new(accounts: A, revocation: Revocation<PlatformCredentials>) -> Self {
        Self {
            accounts,
            revocation,
        }
    }

    pub fn accounts(&self) -> &A {
        &self.accounts
    }

    pub fn revocation(&self) -> &Revocation<PlatformCredentials> {
        &self.revocation
    }
}

// The doors behind the secret, each by the name its lines carry (roadmap-service.md §12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalDoor {
    PutAccount,
    EraseAccount,
    AccountFootprint,
    RevokeCredential,
}

impl InternalDoor {
    pub fn operation(self) -> &'static str {
        match self {
            Self::PutAccount => "roadmap.internal.put_account",
            Self::EraseAccount => "roadmap.internal.erase_account",
            Self::AccountFootprint => "roadmap.internal.account_footprint",
            Self::RevokeCredential => "roadmap.internal.revoke_credential",
        }
    }

    // The door's answer, logged once with its outcome, its status and how long it took; a fault reaches Sentry.
    pub fn answer(self, began: Instant, answered: Result<Response, InternalError>) -> Response {
        let operation = self.operation();
        let micros = began.elapsed().as_micros();

        match answered {
            Ok(response) => {
                let status = response.status().as_u16();
                tracing::info!(operation, outcome = "ok", status, micros);
                response
            }
            Err(error) => {
                let outcome = error.outcome();
                let status = error.status();
                match outcome {
                    InternalOutcome::Refused | InternalOutcome::Transient => tracing::warn!(
                        operation,
                        outcome = outcome.name(),
                        status = status.as_u16(),
                        micros,
                        %error
                    ),
                    InternalOutcome::Fault => tracing::error!(
                        operation,
                        outcome = outcome.name(),
                        status = status.as_u16(),
                        micros,
                        %error
                    ),
                }
                status.into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use axum::body::Body;
    use axum::http::Method;
    use sqlx::postgres::PgPoolOptions;
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, AccountName};
    use sync_memory::clock::MemoryClock;
    use sync_server::errors::{
        AdapterReport, EngineRefusal, FaultCause, StoreFault, TransientCause,
    };
    use sync_server::live::hub::LiveHub;
    use tower::ServiceExt;

    use super::*;
    use crate::clock::WallClock;
    use crate::config::{PlatformConfig, Variables};
    use crate::credentials::cache::CredentialCache;
    use crate::errors::{EngineFailure, PutAccountFailure};

    // Records each call, and fails one whose account names a failure; every other account succeeds.
    struct FakeAccounts {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeAccounts {
        fn new(calls: Arc<Mutex<Vec<String>>>) -> Self {
            Self { calls }
        }

        fn engine_answer(&self, call: String, account: &AccountId) -> Result<(), EngineFailure> {
            self.calls.lock().unwrap().push(call);

            let report = AdapterReport::new("postgres", "Big outage");
            match account.as_str() {
                "u-busy" => Err(EngineFailure::Threads(EngineRefusal::QueueFull)),
                "u-locked" => {
                    let locked = TransientCause::LockTimeout(report);
                    Err(EngineFailure::Store(StoreFault::Transient(locked)))
                }
                "u-broken" => {
                    let broken = FaultCause::Adapter(report);
                    Err(EngineFailure::Store(StoreFault::Fault(broken)))
                }
                _ => Ok(()),
            }
        }
    }

    impl Accounts for FakeAccounts {
        async fn put(&self, account: &AccountId, name: &str) -> Result<(), PutAccountFailure> {
            self.calls.lock().unwrap().push(format!("put {} {name}", account.as_str()));

            match account.as_str() {
                "u-nameless" => {
                    let refused = AccountName::new(&"J".repeat(400)).unwrap_err();
                    Err(PutAccountFailure::Name(refused))
                }
                "u-erased" => Err(PutAccountFailure::Erased),
                _ => Ok(()),
            }
        }

        async fn erase(&self, account: &AccountId) -> Result<(), EngineFailure> {
            self.engine_answer(format!("erase {}", account.as_str()), account)
        }

        async fn holds_data(&self, account: &AccountId) -> Result<bool, EngineFailure> {
            self.engine_answer(format!("holds_data {}", account.as_str()), account)?;
            Ok(true)
        }
    }

    // The router as the service builds it, over the fake, a database nobody serves and a platform nobody asks.
    struct ServedDoors {
        router: Router,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl ServedDoors {
        fn new() -> Self {
            let platform = BTreeMap::from([
                ("ROADMAP_PLATFORM_URL".into(), "http://127.0.0.1:9".into()),
                ("ROADMAP_PLATFORM_SECRET".into(), "Big secret".into()),
            ]);
            let platform = PlatformConfig::new(&Variables::new(platform)).unwrap();
            let platform = PlatformCredentials::new(&platform).unwrap();
            let credentials = Arc::new(CredentialCache::new(platform, Arc::new(WallClock)));
            let clock = MemoryClock::new(EpochMs::new(100_000).unwrap());
            let hub = Arc::new(LiveHub::new(Arc::new(clock)));
            let revocation = Revocation::new(credentials, hub);

            let calls = Arc::new(Mutex::new(Vec::new()));
            let accounts = FakeAccounts::new(Arc::clone(&calls));
            let pool = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:9/nobody").unwrap();
            let doors = InternalDoors::new(accounts, revocation);

            Self {
                router: router(pool, Secret::new("Big internal secret"), doors),
                calls,
            }
        }

        // The status a request is answered, sent with the authorization given, if any.
        async fn status(
            &self,
            method: Method,
            path: &str,
            authorization: Option<&str>,
            body: &str,
        ) -> u16 {
            let mut request = Request::builder().method(method).uri(path);
            if let Some(authorization) = authorization {
                request = request.header(AUTHORIZATION, authorization);
            }
            let request = request.body(Body::from(body.to_owned())).unwrap();

            self.router.clone().oneshot(request).await.unwrap().status().as_u16()
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[tokio::test]
    async fn every_door_and_method_but_health_answers_401_to_a_missing_or_wrong_secret_and_touches_nothing()
     {
        let served = ServedDoors::new();
        let named = r#"{"name": "John Doe"}"#;
        let presented = [
            None,
            Some("Bearer Wrong secret"),
            Some("Bearer Big internal secret "),
            Some("Basic Big internal secret"),
            Some("Bearer Big internal secret"),
        ];

        let mut answered = Vec::new();
        for authorization in presented {
            answered.push([
                served
                    .status(
                        Method::PUT,
                        "/internal/accounts/u-john",
                        authorization,
                        named,
                    )
                    .await,
                served
                    .status(
                        Method::DELETE,
                        "/internal/accounts/u-john",
                        authorization,
                        "",
                    )
                    .await,
                served
                    .status(
                        Method::GET,
                        "/internal/accounts/u-john/footprint",
                        authorization,
                        "",
                    )
                    .await,
                served
                    .status(
                        Method::POST,
                        "/internal/credentials/s-john/revoke",
                        authorization,
                        "",
                    )
                    .await,
                served
                    .status(
                        Method::PATCH,
                        "/internal/accounts/u-john",
                        authorization,
                        named,
                    )
                    .await,
            ]);
        }
        let health = served.status(Method::GET, "/health", None, "").await;

        assert_eq!(
            answered,
            [
                [401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401],
                [204, 204, 200, 204, 405],
            ]
        );
        assert_eq!(
            served.calls(),
            ["put u-john John Doe", "erase u-john", "holds_data u-john"]
        );
        assert_eq!(health, 503);
    }

    #[tokio::test]
    async fn each_failure_answers_the_status_class_the_platform_reads() {
        let served = ServedDoors::new();
        let bearer = Some("Bearer Big internal secret");
        let named = r#"{"name": "John Doe", "since": 1}"#;
        let titled = r#"{"title": "John Doe"}"#;

        let answered = [
            served.status(Method::PUT, "/internal/accounts/u-john", bearer, named).await,
            served.status(Method::PUT, "/internal/accounts/u-john", bearer, titled).await,
            served.status(Method::PUT, "/internal/accounts/u%22john", bearer, named).await,
            served.status(Method::PUT, "/internal/accounts/u-nameless", bearer, named).await,
            served.status(Method::PUT, "/internal/accounts/u-erased", bearer, named).await,
            served.status(Method::DELETE, "/internal/accounts/u-busy", bearer, "").await,
            served.status(Method::DELETE, "/internal/accounts/u-locked", bearer, "").await,
            served
                .status(
                    Method::GET,
                    "/internal/accounts/u-broken/footprint",
                    bearer,
                    "",
                )
                .await,
        ];

        assert_eq!(answered, [204, 400, 400, 400, 410, 503, 503, 500]);
    }
}
