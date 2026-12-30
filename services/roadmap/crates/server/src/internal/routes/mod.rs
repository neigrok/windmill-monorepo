pub mod close_roadmap;
pub mod reopen_roadmap;
pub mod reported_roadmap;
pub mod signup_forks;
pub mod signup_forks_describe;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, post};

use crate::internal::closed_roadmaps::ClosedRoadmaps;
use crate::internal::signup_forks::SignupForks;

// Roadmap's own doors, which the host puts behind the internal secret beside those every product has.
pub fn router<F: SignupForks, C: ClosedRoadmaps>(forks: F, closed_roadmaps: C) -> Router {
    let closing = Router::new()
        .route(
            "/internal/closed-roadmaps/{tree}",
            get(reported_roadmap::reported_roadmap::<C>)
                .put(close_roadmap::close_roadmap::<C>)
                .delete(reopen_roadmap::reopen_roadmap::<C>),
        )
        .with_state(Arc::new(closed_roadmaps));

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
        .merge(closing)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use actions::errors::{ClosingFailure, ForkFailure, ReadFailure, StoredFailure};
    use axum::body::{Body, to_bytes};
    use axum::http::header::AUTHORIZATION;
    use axum::http::{Method, Request};
    use binding::errors::CallRefusal;
    use domain::closed_roadmaps::{ClosedRoadmap, ReportedRoadmap};
    use domain::errors::{CopyId, ForkError};
    use domain::ids::{AccountId, RequestId, TreeId, TreeSeq};
    use domain::plans::fork::{ForkDescription, Forked, SourceHeads};
    use domain::reads::heading::Heading;
    use domain::records::{Meta, Tree, Visibility};
    use domain::time::{EpochMillis, RecordStamp, Stamp};
    use domain::values::PageAsk;
    use serde_json::{Value, json};
    use service_shell::internal::secret::InternalSecret;
    use service_web::secret::Secret;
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

    // Records each call; roadmap 1 stands closed with one public copy, and every other fails by its id.
    struct FakeClosings {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl FakeClosings {
        fn new(calls: Arc<Mutex<Vec<String>>>) -> Self {
            Self { calls }
        }
    }

    impl ClosedRoadmaps for FakeClosings {
        async fn read(&self, tree: TreeId, asked: PageAsk) -> Result<ReportedRoadmap, ReadFailure> {
            self.calls.lock().unwrap().push(format!("read {}", tree.text()));
            if tree != TreeId::derived(1) {
                return Ok(ReportedRoadmap::new(tree, None, None, &[], asked));
            }

            let heading = |tree: u64, owner: &str, reach: Visibility| {
                let born = RecordStamp::Minted(Stamp::new(2_000, 0, "srv"));
                let tree = Tree::new(TreeId::derived(tree), None).with_born(born);
                let meta = Meta::new("Secret plan".to_owned()).with_reach(reach);
                Heading::new(AccountId::new(owner), tree, meta)
            };
            let root = heading(1, "u-john", Visibility::Private);
            let closed_at = EpochMillis::new(9_000);
            let closed = ClosedRoadmap::new(tree, AccountId::new("u-john"), closed_at);
            let copy = heading(2, "u-jane", Visibility::Public);
            Ok(ReportedRoadmap::new(
                tree,
                Some(&root),
                Some(closed),
                &[copy],
                asked,
            ))
        }

        async fn close(&self, tree: TreeId) -> Result<(), ClosingFailure> {
            self.calls.lock().unwrap().push(format!("close {}", tree.text()));
            if tree == TreeId::derived(1) {
                return Ok(());
            }

            Err(ClosingFailure::Crowded { most: 1 })
        }

        async fn reopen(&self, tree: TreeId) -> Result<(), ClosingFailure> {
            self.calls.lock().unwrap().push(format!("reopen {}", tree.text()));
            if tree == TreeId::derived(1) {
                return Ok(());
            }

            Err(ClosingFailure::TooLarge { root: tree })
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
            let closed_roadmaps = FakeClosings::new(Arc::clone(&calls));
            let secret = InternalSecret::new(ROADMAP, Secret::new("Big internal secret"));

            Self {
                router: secret.guard(router(forks, closed_roadmaps)),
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
                        "error": "the body ends early, at line 1 column 1",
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

    #[tokio::test]
    async fn the_doors_of_a_closed_roadmap_need_the_secret_and_tell_ids_and_dates_and_each_failure()
    {
        let served = ServedDoors::new();
        let bearer = Some("Bearer Big internal secret");
        let first = "/internal/closed-roadmaps/t_0000000000000001";
        let second = "/internal/closed-roadmaps/t_0000000000000002";
        let refused = |status: u16, code: &str, error: &str| {
            Answered::new(status, json!({"code": code, "error": error}))
        };

        let without_secret = [
            served.status(Method::GET, first, None, "").await,
            served.status(Method::PUT, first, None, "").await,
            served.status(Method::DELETE, first, None, "").await,
        ];
        let done = [
            served.answered(Method::PUT, first, bearer, "").await,
            served.answered(Method::GET, first, bearer, "").await,
            served.answered(Method::DELETE, first, bearer, "").await,
            served.answered(Method::GET, second, bearer, "").await,
        ];
        let failed = [
            served.answered(Method::PUT, "/internal/closed-roadmaps/t_1", bearer, "").await,
            served.answered(Method::GET, &format!("{first}?offset=-1"), bearer, "").await,
            served.answered(Method::PUT, second, bearer, "").await,
            served.answered(Method::DELETE, second, bearer, "").await,
        ];

        assert_eq!(without_secret, [401, 401, 401]);
        assert_eq!(
            done,
            [
                Answered::new(204, Value::Null),
                Answered::new(
                    200,
                    json!({
                        "tree": "t_0000000000000001",
                        "owner": "u-john",
                        "public": false,
                        "closedAt": 9000,
                        "copies": [
                            {"tree": "t_0000000000000002", "owner": "u-jane", "copiedAt": 2000},
                        ],
                        "count": 1,
                    })
                ),
                Answered::new(204, Value::Null),
                Answered::new(
                    200,
                    json!({
                        "tree": "t_0000000000000002",
                        "owner": null,
                        "public": false,
                        "closedAt": null,
                        "copies": [],
                        "count": 0,
                    })
                ),
            ]
        );
        assert_eq!(
            failed,
            [
                refused(404, "no-such-tree", "no such tree: t_1 is no tree id"),
                refused(
                    400,
                    "bad-offset",
                    "offset must be how many copies to skip, 0 or more; got -1",
                ),
                refused(
                    503,
                    "busy",
                    "the roadmap service is busy for now: send the request again after a backoff",
                ),
                refused(
                    409,
                    "too-large",
                    "the roadmap service failed for good, and the failure is reported: sending it again answers the same",
                ),
            ]
        );
        assert_eq!(
            served.calls(),
            [
                "close t_0000000000000001",
                "read t_0000000000000001",
                "reopen t_0000000000000001",
                "read t_0000000000000002",
                "close t_0000000000000002",
                "reopen t_0000000000000002",
            ]
        );
    }
}
