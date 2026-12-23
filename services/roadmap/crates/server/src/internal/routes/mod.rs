pub mod account_footprint;
pub mod erase_account;
pub mod fence_account;
pub mod health;
pub mod put_account;
pub mod release_fence;
pub mod revoke_credential;
pub mod signup_forks;
pub mod signup_forks_describe;

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Serialize;
use sqlx::PgPool;

use crate::config::Secret;
use crate::credentials::platform::PlatformCredentials;
use crate::credentials::revocation::Revocation;
use crate::errors::{InternalError, Outcome};
use crate::internal::accounts::Accounts;
use crate::internal::signup_forks::SignupForks;

// The internal listener's doors, which only the services beside this one reach: `/health` open, the rest guarded.
pub fn router<A: Accounts, F: SignupForks>(
    pool: PgPool,
    secret: Secret,
    doors: InternalDoors<A, F>,
) -> Router {
    let account =
        put(put_account::put_account::<A, F>).delete(erase_account::erase_account::<A, F>);
    let guarded = Router::new()
        .route("/internal/accounts/{id}", account)
        .route(
            "/internal/accounts/{id}/footprint",
            get(account_footprint::account_footprint::<A, F>),
        )
        .route(
            "/internal/accounts/{id}/fence",
            post(fence_account::fence_account::<A, F>).delete(release_fence::release_fence::<A, F>),
        )
        .route(
            "/internal/credentials/{id}/revoke",
            post(revoke_credential::revoke_credential::<A, F>),
        )
        .route(
            "/internal/signup-forks",
            post(signup_forks::plant_signup_fork::<A, F>),
        )
        .route(
            "/internal/signup-forks/describe",
            post(signup_forks_describe::describe_signup_fork::<A, F>),
        )
        .route_layer(middleware::from_fn_with_state(
            Arc::new(secret),
            require_secret,
        ))
        .with_state(Arc::new(doors));

    Router::new().route("/health", get(health::health)).with_state(pool).merge(guarded)
}

// A door's request names the internal secret as its bearer, or is answered `401` before the door sees it.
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

    let refused = InternalError::Unauthorized;
    (
        refused.code().status(),
        Json(InternalErrorOut::from(&refused)),
    )
        .into_response()
}

// What the doors behind the secret act through: the accounts, the sign-up forks and a credential's revocation.
pub struct InternalDoors<A, F> {
    accounts: A,
    forks: F,
    revocation: Revocation<PlatformCredentials>,
}

impl<A: Accounts, F: SignupForks> InternalDoors<A, F> {
    pub fn new(accounts: A, forks: F, revocation: Revocation<PlatformCredentials>) -> Self {
        Self {
            accounts,
            forks,
            revocation,
        }
    }

    pub fn accounts(&self) -> &A {
        &self.accounts
    }

    pub fn forks(&self) -> &F {
        &self.forks
    }

    pub fn revocation(&self) -> &Revocation<PlatformCredentials> {
        &self.revocation
    }
}

// The doors behind the secret, each by the name its lines carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalDoor {
    PutAccount,
    EraseAccount,
    AccountFootprint,
    FenceAccount,
    ReleaseFence,
    RevokeCredential,
    DescribeSignupFork,
    PlantSignupFork,
}

impl InternalDoor {
    pub fn operation(self) -> &'static str {
        match self {
            Self::PutAccount => "roadmap.internal.put_account",
            Self::EraseAccount => "roadmap.internal.erase_account",
            Self::AccountFootprint => "roadmap.internal.account_footprint",
            Self::FenceAccount => "roadmap.internal.fence_account",
            Self::ReleaseFence => "roadmap.internal.release_fence",
            Self::RevokeCredential => "roadmap.internal.revoke_credential",
            Self::DescribeSignupFork => "roadmap.internal.describe_signup_fork",
            Self::PlantSignupFork => "roadmap.internal.plant_signup_fork",
        }
    }

    // The door's answer, logged once with its outcome, status and time; a fault reaches Sentry, and no body says it.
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
                let code = error.code();
                let outcome = code.outcome();
                let status = code.status();
                match outcome {
                    Outcome::Refused | Outcome::Transient => tracing::warn!(
                        operation,
                        outcome = outcome.name(),
                        status = status.as_u16(),
                        micros,
                        error = error.logged()
                    ),
                    Outcome::Failed | Outcome::Fault => tracing::error!(
                        operation,
                        outcome = outcome.name(),
                        status = status.as_u16(),
                        micros,
                        error = error.logged()
                    ),
                }
                (status, Json(InternalErrorOut::from(&error))).into_response()
            }
        }
    }
}

// A failure as its body tells it: its code, and a sentence that never says what failed.
#[derive(Serialize)]
pub struct InternalErrorOut {
    code: &'static str,
    error: String,
}

impl From<&InternalError> for InternalErrorOut {
    fn from(error: &InternalError) -> Self {
        let code = error.code();
        let sentence = match code.outcome() {
            Outcome::Refused => error.to_string(),
            Outcome::Failed => {
                "the roadmap service failed for good, and the failure is reported: sending it again answers the same"
                    .to_owned()
            }
            Outcome::Transient => {
                "the roadmap service is busy for now: send the request again after a backoff"
                    .to_owned()
            }
            Outcome::Fault => {
                "the roadmap service failed, and the failure is reported".to_owned()
            }
        };

        Self {
            code: code.name(),
            error: sentence,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use actions::errors::{ForkFailure, ReadFailure, StoredFailure};
    use axum::body::{Body, to_bytes};
    use axum::http::Method;
    use binding::errors::CallRefusal;
    use domain::errors::{CopyId, ForkError};
    use domain::ids::{AccountId as DomainAccount, RequestId, TreeId, TreeSeq};
    use domain::plans::fork::{ForkDescription, Forked, SourceHeads};
    use serde_json::{Value, json};
    use sqlx::postgres::PgPoolOptions;
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, AccountName};
    use sync_core::seq::{FenceOrder, NameOrder};
    use sync_memory::clock::MemoryClock;
    use sync_server::actions::put_account::Named;
    use sync_server::errors::{
        AdapterReport, EngineRefusal, FaultCause, StoreFault, TransientCause,
    };
    use sync_server::fence::Released;
    use sync_server::live::hub::LiveHub;
    use sync_server::ports::store::{AccountFence, Footprint};
    use tower::ServiceExt;

    use super::*;
    use crate::clock::WallClock;
    use crate::config::{PlatformConfig, Variables};
    use crate::credentials::cache::CredentialCache;
    use crate::errors::{EngineFailure, FenceFailure, PutAccountFailure};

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
        async fn put(
            &self,
            account: &AccountId,
            name: &str,
            order: NameOrder,
        ) -> Result<Named, PutAccountFailure> {
            let call = format!("put {} {name} {}", account.as_str(), order.get());
            self.calls.lock().unwrap().push(call);

            match account.as_str() {
                "u-nameless" => {
                    let refused = AccountName::new(&"J".repeat(400)).unwrap_err();
                    Err(PutAccountFailure::Name(refused))
                }
                "u-fenced" => Err(PutAccountFailure::Fenced),
                "u-erased" => Err(PutAccountFailure::Erased),
                "u-renamed" => Ok(Named::Superseded {
                    kept: NameOrder::new(9).unwrap(),
                }),
                _ => Ok(Named::Kept),
            }
        }

        async fn erase(&self, account: &AccountId) -> Result<(), EngineFailure> {
            self.engine_answer(format!("erase {}", account.as_str()), account)
        }

        async fn footprint(&self, account: &AccountId) -> Result<Footprint, EngineFailure> {
            self.engine_answer(format!("footprint {}", account.as_str()), account)?;
            Ok(Footprint::Holds)
        }

        async fn fence(
            &self,
            account: &AccountId,
            order: FenceOrder,
        ) -> Result<Footprint, FenceFailure> {
            let call = format!("fence {} {}", account.as_str(), order.get());
            self.calls.lock().unwrap().push(call);

            let report = AdapterReport::new("postgres", "Big outage");
            match account.as_str() {
                "u-busy" => Err(FenceFailure::Threads(EngineRefusal::QueueFull)),
                "u-late" => Err(FenceFailure::Superseded {
                    sent: order,
                    kept: FenceOrder::new(9).unwrap(),
                }),
                "u-broken" => Err(FenceFailure::Store(StoreFault::Fault(FaultCause::Adapter(
                    report,
                )))),
                _ => Ok(Footprint::Empty),
            }
        }

        async fn release_fence(
            &self,
            account: &AccountId,
            order: FenceOrder,
        ) -> Result<Released, EngineFailure> {
            let call = format!("release_fence {} {}", account.as_str(), order.get());
            self.engine_answer(call, account)?;
            Ok(Released::Lifted(AccountFence::new(
                account.clone(),
                order,
                false,
            )))
        }
    }

    // Records each call beside the accounts'; every `u-` account but `u-john` fails as its name says.
    struct FakeForks {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeForks {
        fn new(calls: Arc<Mutex<Vec<String>>>) -> Self {
            Self { calls }
        }
    }

    impl SignupForks for FakeForks {
        async fn describe(&self, source: TreeId) -> Result<Option<ForkDescription>, ReadFailure> {
            self.calls.lock().unwrap().push(format!("describe {}", source.text()));
            Ok(None)
        }

        async fn plant(
            &self,
            account: &DomainAccount,
            source: TreeId,
        ) -> Result<Forked, ForkFailure> {
            self.calls.lock().unwrap().push(format!(
                "plant {} {}",
                account.as_str(),
                source.text()
            ));

            let copy = TreeId::new("t_00000000000000aa").unwrap();
            match account.as_str() {
                "u-taken" => Err(ForkFailure::from(ForkError::TreeIdTaken {
                    tree: copy,
                    id: CopyId::Derived,
                })),
                "u-moved" => Err(ForkFailure::from(ForkError::SourceMoved { tree: source })),
                "u-gone" => Err(ForkFailure::from(ForkError::CopyGone { tree: copy })),
                "u-failed" => {
                    let request = RequestId::new("signup-t_0000000000000001").unwrap();
                    let failure = StoredFailure::new(request, Some("forbidden"));
                    Err(ForkFailure::Stored(failure))
                }
                "u-running" => Err(ForkFailure::Refused(CallRefusal::RequestRunning)),
                "u-large" => Err(ForkFailure::Refused(CallRefusal::TooLarge)),
                "u-broken" => {
                    let broken = FaultCause::Adapter(AdapterReport::new("postgres", "Big outage"));
                    Err(ForkFailure::Store(StoreFault::Fault(broken)))
                }
                _ => {
                    let copies = BTreeMap::from([(source, copy)]);
                    let trees = BTreeMap::from([(source, TreeSeq::new(1))]);
                    let heads = SourceHeads::new(trees, BTreeMap::new());
                    Ok(Forked::new(copy, copies, heads))
                }
            }
        }
    }

    // A door's answer: its status, and its JSON body, null where it has none.
    #[derive(Debug, PartialEq)]
    struct Answered {
        status: u16,
        body: Value,
    }

    impl Answered {
        fn new(status: u16, body: Value) -> Self {
            Self { status, body }
        }
    }

    // The router as the service builds it, over the fakes, a database nobody serves and a platform nobody asks.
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
            let forks = FakeForks::new(Arc::clone(&calls));
            let pool = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:9/nobody").unwrap();
            let doors = InternalDoors::new(accounts, forks, revocation);

            Self {
                router: router(pool, Secret::new("Big internal secret"), doors),
                calls,
            }
        }

        // How the doors answer a request sent with the authorization given.
        async fn answered(
            &self,
            method: Method,
            path: &str,
            authorization: Option<&str>,
            body: &str,
        ) -> Answered {
            let mut request = Request::builder().method(method).uri(path);
            if let Some(authorization) = authorization {
                request = request.header(AUTHORIZATION, authorization);
            }
            let request = request.body(Body::from(body.to_owned())).unwrap();

            let response = self.router.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            if body.is_empty() {
                return Answered::new(status, Value::Null);
            }

            Answered::new(status, serde_json::from_slice(&body).unwrap())
        }

        async fn status(
            &self,
            method: Method,
            path: &str,
            authorization: Option<&str>,
            body: &str,
        ) -> u16 {
            self.answered(method, path, authorization, body).await.status
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[tokio::test]
    async fn every_door_and_method_but_health_answers_401_to_a_missing_or_wrong_secret_and_touches_nothing()
     {
        let served = ServedDoors::new();
        let named = r#"{"name": "John Doe", "order": 1}"#;
        let ordered = r#"{"order": 1}"#;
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
                        "/internal/accounts/u-john/fence",
                        authorization,
                        ordered,
                    )
                    .await,
                served
                    .status(
                        Method::DELETE,
                        "/internal/accounts/u-john/fence",
                        authorization,
                        ordered,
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
                        Method::POST,
                        "/internal/signup-forks/describe",
                        authorization,
                        r#"{"source": "t_0000000000000001"}"#,
                    )
                    .await,
                served
                    .status(
                        Method::POST,
                        "/internal/signup-forks",
                        authorization,
                        r#"{"source": "t_0000000000000001", "account": "u-john"}"#,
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
                [401, 401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401, 401],
                [204, 204, 200, 200, 204, 204, 404, 200, 405],
            ]
        );
        assert_eq!(
            served.calls(),
            [
                "put u-john John Doe 1",
                "erase u-john",
                "footprint u-john",
                "fence u-john 1",
                "release_fence u-john 1",
                "describe t_0000000000000001",
                "plant u-john t_0000000000000001",
            ]
        );
        assert_eq!(health, 503);
    }

    #[tokio::test]
    async fn each_failure_answers_its_status_class_and_code_with_a_sentence_that_never_echoes_a_fault()
     {
        let served = ServedDoors::new();
        let bearer = Some("Bearer Big internal secret");
        let named = r#"{"name": "John Doe", "order": 1, "since": 1}"#;
        let titled = r#"{"title": "John Doe"}"#;
        let unordered = r#"{"name": "John Doe"}"#;
        let past_safe = r#"{"name": "John Doe", "order": 9007199254740992}"#;
        let unnamed_order = r#"{"name": "John Doe", "order": 0}"#;
        let ordered = r#"{"order": 1}"#;
        let fence = |account: &str| format!("/internal/accounts/{account}/fence");
        let fork = "/internal/signup-forks";
        let plant = |account: &str| {
            format!(r#"{{"source": "t_0000000000000001", "account": "{account}"}}"#)
        };

        let accounts = [
            served.answered(Method::PUT, "/internal/accounts/u-john", None, named).await,
            served.answered(Method::PUT, "/internal/accounts/u-john", bearer, named).await,
            served.answered(Method::PUT, "/internal/accounts/u-john", bearer, titled).await,
            served.answered(Method::PUT, "/internal/accounts/u-john", bearer, unordered).await,
            served.answered(Method::PUT, "/internal/accounts/u-john", bearer, past_safe).await,
            served
                .answered(
                    Method::PUT,
                    "/internal/accounts/u-john",
                    bearer,
                    unnamed_order,
                )
                .await,
            served.answered(Method::PUT, "/internal/accounts/u-renamed", bearer, named).await,
            served.answered(Method::PUT, "/internal/accounts/u-fenced", bearer, named).await,
            served.answered(Method::PUT, "/internal/accounts/u%22john", bearer, named).await,
            served.answered(Method::PUT, "/internal/accounts/u-nameless", bearer, named).await,
            served.answered(Method::PUT, "/internal/accounts/u-erased", bearer, named).await,
            served.answered(Method::DELETE, "/internal/accounts/u-busy", bearer, "").await,
            served.answered(Method::DELETE, "/internal/accounts/u-locked", bearer, "").await,
            served
                .answered(
                    Method::GET,
                    "/internal/accounts/u-broken/footprint",
                    bearer,
                    "",
                )
                .await,
            served.answered(Method::POST, &fence("u-john"), bearer, ordered).await,
            served.answered(Method::POST, &fence("u%22john"), bearer, ordered).await,
            served.answered(Method::POST, &fence("u-busy"), bearer, ordered).await,
            served.answered(Method::POST, &fence("u-late"), bearer, ordered).await,
            served.answered(Method::POST, &fence("u-john"), bearer, r#"{"order": 0}"#).await,
            served.answered(Method::DELETE, &fence("u-john"), bearer, "").await,
            served.answered(Method::DELETE, &fence("u-locked"), bearer, ordered).await,
            served.answered(Method::DELETE, &fence("u-broken"), bearer, ordered).await,
        ];

        let forks = [
            served.answered(Method::POST, fork, bearer, &plant("u-john")).await,
            served.answered(Method::POST, fork, bearer, "{").await,
            served
                .answered(
                    Method::POST,
                    "/internal/signup-forks/describe",
                    bearer,
                    r#"{"source": "t_1"}"#,
                )
                .await,
            served.answered(Method::POST, fork, bearer, &plant("u-taken")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-moved")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-gone")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-failed")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-large")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-running")).await,
            served.answered(Method::POST, fork, bearer, &plant("u-broken")).await,
        ];

        assert_eq!(
            accounts,
            [
                Answered::new(
                    401,
                    json!({
                        "code": "unauthorized",
                        "error": "the request's bearer is not the internal secret: send ROADMAP_INTERNAL_SECRET",
                    })
                ),
                Answered::new(204, Value::Null),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the body is not the JSON object the door takes: missing field `name` at line 1 column 21",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the body is not the JSON object the door takes: missing field `order` at line 1 column 20",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the name's order 9007199254740992 is outside 1 to 2^53 - 1, the orders a name is sent with",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the name's order 0 is outside 1 to 2^53 - 1, the orders a name is sent with",
                    })
                ),
                Answered::new(204, Value::Null),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the request names no account: \"u\\\"john\" is no account id: 1 to 64 bytes with no control character, quote, backslash or slash",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the account is not named: an account name of 400 bytes is longer than 320",
                    })
                ),
                Answered::new(
                    410,
                    json!({"code": "erased", "error": "the account is erased: it is named no more"})
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    500,
                    json!({
                        "code": "internal",
                        "error": "the roadmap service failed, and the failure is reported",
                    })
                ),
                Answered::new(200, json!({"holds": false})),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the request names no account: \"u\\\"john\" is no account id: 1 to 64 bytes with no control character, quote, backslash or slash",
                    })
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "fence-superseded",
                        "error": "the fence of order 1 is not raised: the account's fence was raised or released at order 9 already",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the fence's order 0 is outside 1 to 2^53 - 1, the orders a link draws",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the body is not the JSON object the door takes: EOF while parsing a value at line 1 column 0",
                    })
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    500,
                    json!({
                        "code": "internal",
                        "error": "the roadmap service failed, and the failure is reported",
                    })
                ),
            ]
        );
        assert_eq!(
            forks,
            [
                Answered::new(200, json!({"tree": "t_00000000000000aa"})),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the body is not the JSON object the door takes: EOF while parsing an object at line 1 column 1",
                    })
                ),
                Answered::new(
                    400,
                    json!({
                        "code": "invalid",
                        "error": "the source is no tree id: a tree id is t_ and 16 lowercase hex digits, and \"t_1\" is not",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "id-taken",
                        "error": "the copy's tree id t_00000000000000aa is taken: send the fork under a new request id",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "source-moved",
                        "error": "t_0000000000000001 changed while the fork was cut short, so its copies were removed: fork again under a new request id",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "copy-gone",
                        "error": "the copy t_00000000000000aa, or one beneath it, was deleted before the fork landed: fork again under a new request id",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "fork-failed",
                        "error": "the roadmap service failed for good, and the failure is reported: sending it again answers the same",
                    })
                ),
                Answered::new(
                    409,
                    json!({
                        "code": "too-large",
                        "error": "an admit of the call outgrew what the engine admits: the call wrote what stands before it",
                    })
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the roadmap service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    500,
                    json!({
                        "code": "internal",
                        "error": "the roadmap service failed, and the failure is reported",
                    })
                ),
            ]
        );
    }
}
