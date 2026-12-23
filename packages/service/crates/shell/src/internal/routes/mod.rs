pub mod account_footprint;
pub mod erase_account;
pub mod fence_account;
pub mod health;
pub mod put_account;
pub mod release_fence;
pub mod revoke_credential;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post, put};
use sqlx::PgPool;

use crate::credentials::platform::PlatformCredentials;
use crate::credentials::revocation::Revocation;
use crate::engine::accounts::Accounts;
use crate::internal::doors::InternalDoor;
use crate::internal::routes::health::HealthCheck;
use crate::internal::secret::InternalSecret;
use crate::product::Product;
use crate::settings::Secret;

// The internal listener's doors, which only the services beside this one reach: all but `/health` guarded, `own` too.
pub fn router<A: Accounts>(
    pool: PgPool,
    secret: Secret,
    doors: AccountDoors<A>,
    own: Router,
) -> Router {
    let product = doors.product();
    let account = put(put_account::put_account::<A>).delete(erase_account::erase_account::<A>);
    let shared = Router::new()
        .route("/internal/accounts/{id}", account)
        .route(
            "/internal/accounts/{id}/footprint",
            get(account_footprint::account_footprint::<A>),
        )
        .route(
            "/internal/accounts/{id}/fence",
            post(fence_account::fence_account::<A>).delete(release_fence::release_fence::<A>),
        )
        .route(
            "/internal/credentials/{id}/revoke",
            post(revoke_credential::revoke_credential::<A>),
        )
        .with_state(Arc::new(doors));
    let doors = shared.merge(own).layer(DefaultBodyLimit::max(InternalDoor::BODY_BYTES.get()));
    let guarded = InternalSecret::new(product, secret).guard(doors);

    Router::new()
        .route("/health", get(HealthCheck::get))
        .with_state(Arc::new(HealthCheck::new(product, pool)))
        .merge(guarded)
}

// What the doors every product has act through: the accounts the engine holds, and a credential's revocation.
pub struct AccountDoors<A> {
    product: Product,
    accounts: A,
    revocation: Revocation<PlatformCredentials>,
}

impl<A: Accounts> AccountDoors<A> {
    pub fn new(product: Product, accounts: A, revocation: Revocation<PlatformCredentials>) -> Self {
        Self {
            product,
            accounts,
            revocation,
        }
    }

    pub fn product(&self) -> Product {
        self.product
    }

    pub fn accounts(&self) -> &A {
        &self.accounts
    }

    pub fn revocation(&self) -> &Revocation<PlatformCredentials> {
        &self.revocation
    }

    pub fn door(&self, name: &'static str) -> InternalDoor {
        InternalDoor::new(self.product, name)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::header::AUTHORIZATION;
    use axum::http::{Method, Request, StatusCode};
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
    use crate::credentials::cache::CredentialCache;
    use crate::credentials::platform_client::PlatformClient;
    use crate::errors::{EngineFailure, FenceFailure, PutAccountFailure};
    use crate::settings::{PlatformConfig, Variables};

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
            let garden = Product::new("garden", 9000, 9001);
            let platform = BTreeMap::from([
                ("GARDEN_PLATFORM_URL".into(), "http://127.0.0.1:9".into()),
                ("GARDEN_PLATFORM_SECRET".into(), "Big secret".into()),
            ]);
            let platform = PlatformConfig::new(garden, &Variables::new(platform)).unwrap();
            let platform = PlatformClient::new(&platform).unwrap();
            let credentials = PlatformCredentials::new(garden, Arc::new(platform));
            let credentials = Arc::new(CredentialCache::new(credentials, Arc::new(WallClock)));
            let clock = MemoryClock::new(EpochMs::new(100_000).unwrap());
            let hub = Arc::new(LiveHub::new(Arc::new(clock)));
            let revocation = Revocation::new(credentials, hub);

            let calls = Arc::new(Mutex::new(Vec::new()));
            let accounts = FakeAccounts::new(Arc::clone(&calls));
            let pool = PgPoolOptions::new().connect_lazy("postgres://127.0.0.1:9/nobody").unwrap();
            let doors = AccountDoors::new(garden, accounts, revocation);
            let own =
                Router::new().route("/internal/plantings", post(async || StatusCode::CREATED));

            Self {
                router: router(pool, Secret::new("Big internal secret"), doors, own),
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
            Some("Big internal secret"),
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
                served.status(Method::POST, "/internal/plantings", authorization, "").await,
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
                [401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401],
                [401, 401, 401, 401, 401, 401, 401, 401],
                [204, 204, 200, 200, 204, 204, 201, 405],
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

        assert_eq!(
            accounts,
            [
                Answered::new(
                    401,
                    json!({
                        "code": "unauthorized",
                        "error": "the request's bearer is not the internal secret: send GARDEN_INTERNAL_SECRET",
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
                        "error": "the garden service is busy for now: send the request again after a backoff",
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
                        "error": "the garden service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    503,
                    json!({
                        "code": "busy",
                        "error": "the garden service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    500,
                    json!({
                        "code": "internal",
                        "error": "the garden service failed, and the failure is reported",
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
                        "error": "the garden service is busy for now: send the request again after a backoff",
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
                        "error": "the garden service is busy for now: send the request again after a backoff",
                    })
                ),
                Answered::new(
                    500,
                    json!({
                        "code": "internal",
                        "error": "the garden service failed, and the failure is reported",
                    })
                ),
            ]
        );
    }
}
