mod support;

use ai_server::{Service, config::Config, doors::internal, internal_router, public_router};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use support::{
    Database, NOW,
    capture::{Captured, Keep},
};
use tower::ServiceExt;

async fn service(database: &Database, reader: &str) -> Arc<Service> {
    let variables = HashMap::from([
        ("AI_ENVIRONMENT", "development".to_owned()),
        ("AI_DATABASE_URL", database.url.clone()),
        ("AI_CARRY_KEY", URL_SAFE_NO_PAD.encode([42; 32])),
        ("AI_FUNDING_SECRET", "f".repeat(32)),
        ("AI_OPERATOR_SECRET", "o".repeat(32)),
        ("AI_READER_SECRET", reader.to_owned()),
    ]);
    let config = Config::from_environment(|key| variables.get(key).cloned()).unwrap();
    let policy = support::policy();
    Arc::new(Service::new(
        Arc::new(config),
        database.ledger(&policy).await,
        Arc::new(policy),
        None,
        None,
        Arc::new(|| NOW),
    ))
}

async fn answer(router: &Router, method: &str, path: &str, authorization: &str) -> (u16, Value) {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::AUTHORIZATION, authorization)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status().as_u16();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = serde_json::from_slice(&body)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()));
    (status, body)
}

#[test]
fn the_reader_secret_opens_the_budgets_door_and_no_other_route() {
    let logs = Captured::new(Keep::ServiceLines);
    let events = sentry::test::with_captured_events(|| {
        logs.during(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(60), async {
                        let database = Database::new().await;
                        let service = service(&database, &"r".repeat(32)).await;
                        let internal = internal_router(service.clone());
                        let public = public_router(service.clone());
                        let reader = format!("Bearer {}", "r".repeat(32));
                        let operator = format!("Bearer {}", "o".repeat(32));
                        let wrong = format!("Bearer {}", "w".repeat(32));
                        let refused = (401, json!({"code":"pass_signature","allowance":null}));
                        let budgets = answer(&internal, "GET", internal::BUDGETS, &operator).await;
                        assert_eq!(budgets.0, 200);
                        assert_eq!(
                            answer(&internal, "GET", internal::BUDGETS, &reader).await,
                            budgets
                        );
                        for (method, path) in [
                            ("PUT", "/internal/v1/grants/reader-reference"),
                            ("POST", "/internal/v1/grants/reader-reference/close"),
                            ("POST", "/internal/v1/grants/reader-reference/reopen"),
                            ("GET", "/internal/v1/principals/account/reader-account"),
                            ("GET", "/internal/v1/calls"),
                            ("GET", "/internal/v1/calls/1"),
                            ("POST", "/internal/v1/calls/1/correct"),
                        ] {
                            assert_eq!(
                                answer(&internal, method, path, &reader).await,
                                refused,
                                "{method} {path}"
                            );
                            assert_eq!(
                                answer(&internal, method, path, &wrong).await,
                                refused,
                                "{method} {path}"
                            );
                        }
                        for (router, method, path) in [
                            (&internal, "GET", "/health"),
                            (&public, "GET", "/health"),
                            (&public, "PUT", "/v1/calls/readercallfixture00001/text"),
                            (
                                &public,
                                "GET",
                                "/v1/calls/readercallfixture00001/transcription",
                            ),
                            (&public, "GET", "/v1/calls/readercallfixture00001/result"),
                            (&public, "GET", "/v1/calls/readercallfixture00001"),
                            (&public, "GET", "/v1/allowance"),
                            (&public, "PUT", "/v1/pictures/readerpicturefixture0001"),
                            (&public, "GET", internal::BUDGETS),
                        ] {
                            assert_eq!(
                                answer(router, method, path, &reader).await,
                                answer(router, method, path, &wrong).await,
                                "{method} {path}"
                            );
                        }
                        let elsewhere = Router::new()
                            .route("/internal/v1/elsewhere", get(internal::budgets))
                            .route(internal::BUDGETS, post(internal::budgets))
                            .with_state(service.clone());
                        for (method, path) in [
                            ("GET", "/internal/v1/elsewhere"),
                            ("POST", internal::BUDGETS),
                        ] {
                            assert_eq!(answer(&elsewhere, method, path, &operator).await, budgets);
                            assert_eq!(answer(&elsewhere, method, path, &reader).await, refused);
                        }
                        service.drain.cancel();
                        drop((internal, public, elsewhere, service));
                        database.finish().await;
                    })
                    .await
                    .unwrap()
                })
        })
    });
    assert!(events.is_empty());
    for operation in ["grant.fund", "grant.close", "grant.reopen", "call.correct"] {
        assert_eq!(
            logs.calls(operation),
            vec![
                json!({"level":"INFO","message":"write","operation":operation,"product":"ai","door":"internal","outcome":"pass_signature"});
                2
            ]
        );
    }
    assert!(
        logs.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .all(|line| line["level"] == "INFO" || line["level"] == "DEBUG"),
        "{}",
        logs.text()
    );
}

#[tokio::test]
async fn an_empty_reader_secret_opens_nothing() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let database = Database::new().await;
        let service = service(&database, "").await;
        let internal = internal_router(service.clone());
        for authorization in [
            String::new(),
            "Bearer".to_owned(),
            "Bearer ".to_owned(),
            format!("Bearer {}", "r".repeat(32)),
        ] {
            assert_eq!(
                answer(&internal, "GET", internal::BUDGETS, &authorization).await,
                (401, json!({"code":"pass_signature","allowance":null})),
                "{authorization:?}"
            );
        }
        let operator = format!("Bearer {}", "o".repeat(32));
        assert_eq!(
            answer(&internal, "GET", internal::BUDGETS, &operator)
                .await
                .0,
            200
        );
        service.drain.cancel();
        drop((internal, service));
        database.finish().await;
    })
    .await
    .unwrap();
}
