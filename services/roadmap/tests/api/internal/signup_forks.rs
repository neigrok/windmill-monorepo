use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use serde_json::{Value, json};
use service_shell::clock::WallClock;
use sqlx::{Connection, PgConnection};
use tokio::net::TcpListener;

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_signup_fork_is_described_by_its_title_and_steps_and_planted_once_however_often_it_is_sent()
 {
    with_database("signup_forks", async |database_url| {
        let platform = axum::Router::new()
            .route(
                "/internal/credentials/resolve",
                post(async |Json(body): Json<Value>| match body["token"].as_str() {
                    Some("s-ann") => Json(json!({
                        "kind": "session",
                        "id": "s-ann",
                        "account": "A",
                        "expiresAt": 4_102_444_800_000_u64,
                    })),
                    Some(_) | None => Json(json!({"kind": "unknown"})),
                }),
            )
            .route("/internal/sessions/{sid}/replicas/roadmap", put(async || StatusCode::NO_CONTENT));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url), Arc::new(WallClock)).await;
        let client = reqwest::Client::new();

        let stamp = |counter: u32| format!("1000:{counter}:r_aaaaaaaaaaaa");
        let step = |id: &str, label: &str, counter: u32| {
            json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
                "f": {"label": [label, stamp(counter)]}})
        };
        let roadmap = json!({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000001",
            "born": stamp(0), "life": ["alive", stamp(0)]}]});
        let content = json!({"n": 2, "scope": "tree/t_0000000000000001", "d": [
            {"t": "meta", "id": "meta", "f": {"title": ["Reading", stamp(1)], "visibility": ["public", stamp(1)]}},
            step("big-task", "Big task", 2),
            step("small-task", "Small task", 3),
            {"t": "node", "id": "gone-task", "born": stamp(4), "life": ["dead", stamp(4)],
                "f": {"label": ["Gone task", stamp(4)]}},
        ]});
        let push = async |intent: Value| {
            let push = json!({
                "replica": "rp_00000000000000000000000000000001",
                "account": "A",
                "ackThrough": 0,
                "intents": [intent],
            });
            let pushed = client
                .post(served.public_url("/roadmap/v1/sync/push"))
                .header("authorization", "Bearer s-ann")
                .header("sync-schema", "17")
                .json(&push)
                .send()
                .await
                .unwrap();
            pushed.json::<Value>().await.unwrap()["results"].clone()
        };
        let pushed = [push(roadmap).await, push(content).await];

        let internal = |path: &str, body: Value, secret: &str| {
            client
                .post(served.internal_url(path))
                .header("authorization", format!("Bearer {secret}"))
                .json(&body)
                .send()
        };
        let answer = async |response: reqwest::Response| {
            let status = response.status().as_u16();
            (status, response.json::<Value>().await.unwrap())
        };
        let source = json!({"source": "t_0000000000000001"});
        let plant = json!({"source": "t_0000000000000001", "account": "B"});

        let described = answer(
            internal("/internal/signup-forks/describe", source.clone(), "Big internal secret")
                .await
                .unwrap(),
        )
        .await;
        let unguarded =
            answer(internal("/internal/signup-forks", plant.clone(), "Wrong secret").await.unwrap()).await;

        let planted =
            answer(internal("/internal/signup-forks", plant.clone(), "Big internal secret").await.unwrap())
                .await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let written = "select key, seq from sync.scopes order by key";
        let stored: Vec<(String, i64)> = sqlx::query_as(written).fetch_all(&mut tool).await.unwrap();

        let planted_again =
            answer(internal("/internal/signup-forks", plant, "Big internal secret").await.unwrap()).await;
        let stored_again: Vec<(String, i64)> =
            sqlx::query_as(written).fetch_all(&mut tool).await.unwrap();
        served.stop().await.unwrap();

        assert_eq!(
            pushed,
            [
                json!([{"n": 1, "s": "ok", "seq": 1}]),
                json!([{"n": 2, "s": "ok", "seq": 1}])
            ]
        );
        assert_eq!(described, (200, json!({"title": "Reading", "meta": "2 steps"})));
        assert_eq!(
            unguarded,
            (
                401,
                json!({
                    "code": "unauthorized",
                    "error": "the request's bearer is not the internal secret: send ROADMAP_INTERNAL_SECRET",
                })
            )
        );
        assert_eq!(planted, (200, json!({"tree": "t_014ad5469e7e3a35"})));
        assert_eq!(planted_again, planted);
        assert_eq!(stored_again, stored);
    })
    .await;
}
