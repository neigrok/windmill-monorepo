pub mod signup_forks;
pub mod signup_forks_describe;

use std::sync::Arc;

use axum::Router;
use axum::routing::post;

use crate::internal::signup_forks::SignupForks;

// The sign-up fork doors, which the host puts behind the internal secret beside those every product has.
pub fn router<F: SignupForks>(forks: F) -> Router {
    Router::new()
        .route(
            "/internal/signup-forks",
            post(signup_forks::plant_signup_fork::<F>),
        )
        .route(
            "/internal/signup-forks/describe",
            post(signup_forks_describe::describe_signup_fork::<F>),
        )
        .with_state(Arc::new(forks))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use actions::errors::{ForkFailure, ReadFailure, StoredFailure};
    use axum::body::{Body, to_bytes};
    use axum::http::header::AUTHORIZATION;
    use axum::http::{Method, Request};
    use binding::errors::CallRefusal;
    use domain::errors::{CopyId, ForkError};
    use domain::ids::{AccountId, RequestId, TreeId, TreeSeq};
    use domain::plans::fork::{ForkDescription, Forked, SourceHeads};
    use serde_json::{Value, json};
    use service_shell::internal::secret::InternalSecret;
    use service_shell::settings::Secret;
    use sync_server::errors::{AdapterReport, FaultCause, StoreFault};
    use tower::ServiceExt;

    use super::*;
    use crate::product::ROADMAP;

    // Records each call; every `u-` account but `u-john` fails as its name says.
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

        async fn plant(&self, account: &AccountId, source: TreeId) -> Result<Forked, ForkFailure> {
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

    // The doors behind the internal secret, as the host puts them, over the fake.
    struct ServedDoors {
        router: Router,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl ServedDoors {
        fn new() -> Self {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let forks = FakeForks::new(Arc::clone(&calls));
            let secret = InternalSecret::new(ROADMAP, Secret::new("Big internal secret"));

            Self {
                router: secret.guard(router(forks)),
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
    async fn both_doors_answer_401_to_a_missing_or_wrong_secret_and_touch_nothing() {
        let served = ServedDoors::new();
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
            ]);
        }

        assert_eq!(
            answered,
            [[401, 401], [401, 401], [401, 401], [401, 401], [404, 200],]
        );
        assert_eq!(
            served.calls(),
            [
                "describe t_0000000000000001",
                "plant u-john t_0000000000000001",
            ]
        );
    }

    #[tokio::test]
    async fn each_failure_answers_its_status_class_and_code_with_a_sentence_that_never_echoes_a_fault()
     {
        let served = ServedDoors::new();
        let bearer = Some("Bearer Big internal secret");
        let fork = "/internal/signup-forks";
        let plant = |account: &str| {
            format!(r#"{{"source": "t_0000000000000001", "account": "{account}"}}"#)
        };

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
