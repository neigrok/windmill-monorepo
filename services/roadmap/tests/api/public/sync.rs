use std::collections::BTreeMap;
use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn every_credentials_vector_is_served_by_the_mounted_hello_unless_its_head_is_no_http() {
    with_database("credentials", async |database_url| {
        let corpus = include_str!("../../../../../packages/api-contract/sync/corpus/envelope/credentials.json");
        let vectors: Vec<Value> = serde_json::from_str(corpus).unwrap();

        let mut sessions = BTreeMap::new();
        for vector in &vectors {
            let given: BTreeMap<String, String> =
                serde_json::from_value(vector["input"]["sessions"].clone()).unwrap();
            sessions.extend(given);
        }
        let platform = axum::Router::new().route(
            "/internal/credentials/resolve",
            post(async move |Json(body): Json<Value>| {
                let token = body["token"].as_str().unwrap_or_default();
                match sessions.get(token) {
                    Some(account) => Json(json!({
                        "kind": "session",
                        "id": format!("s-{token}"),
                        "account": account,
                        "expiresAt": 4_102_444_800_000_u64,
                    })),
                    None => Json(json!({"kind": "unknown"})),
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });

        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url)).await;
        let hello = served.public_url("/roadmap/v1/sync/hello");
        let address = hello.trim_start_matches("http://").split('/').next().unwrap().to_owned();

        let mut answered = Vec::new();
        let mut expected = Vec::new();
        for vector in &vectors {
            let mut head = b"GET /roadmap/v1/sync/hello HTTP/1.1\r\nHost: roadmap\r\nSync-Schema: 17\r\n".to_vec();
            let lines: Vec<(String, String)> = serde_json::from_value(vector["input"]["headers"].clone()).unwrap();
            for (name, value) in &lines {
                head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
            }
            head.extend_from_slice(b"Connection: close\r\n\r\n");

            let mut stream = TcpStream::connect(&address).await.unwrap();
            stream.write_all(&head).await.unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).await.unwrap();
            let status = String::from_utf8_lossy(&answer[9..12]).into_owned();
            let principal = match status.as_str() {
                "200" => {
                    let head_end = answer.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
                    let hello: Value = serde_json::from_slice(&answer[head_end + 4..]).unwrap();
                    hello.get("as").and_then(Value::as_str).unwrap_or("null").to_owned()
                }
                _ => "-".to_owned(),
            };

            let name = vector["name"].as_str().unwrap();
            let principal_expected = &vector["expect"]["principal"];
            let expected_answer = match principal_expected.get("credential") {
                Some(_) => "401 -".to_owned(),
                None => format!("200 {}", principal_expected["account"].as_str().unwrap_or("null")),
            };
            answered.push((name, format!("{status} {principal}")));
            expected.push((name, expected_answer));
        }
        served.stop().await.unwrap();

        let differing: Vec<(&str, String)> = answered
            .into_iter()
            .zip(expected)
            .filter(|(answered, expected)| answered != expected)
            .map(|(answered, _)| answered)
            .collect();
        // HTTP/1 carries no such head as the vector writes it: sync_http's own claim refuses the same three (conformance's tests/doors/envelope.rs).
        assert_eq!(
            differing,
            [
                (
                    "header names fold ASCII case only: a Kelvin sign (U+212A) for the K of Cookie names another header",
                    "400 -".to_owned()
                ),
                (
                    "a token holding a line tabulation (U+000B) does not resolve",
                    "400 -".to_owned()
                ),
                (
                    "a token holding a form feed (U+000C) does not resolve",
                    "400 -".to_owned()
                ),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_roadmap_and_its_step_pushed_through_the_mounted_doors_are_pulled_back() {
    with_database("round_trip", async |database_url| {
        let platform = axum::Router::new()
            .route(
                "/internal/credentials/resolve",
                post(async |Json(body): Json<Value>| match body["token"].as_str() {
                    Some("s-john") => Json(json!({
                        "kind": "session",
                        "id": "s-john",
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

        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url)).await;
        let client = reqwest::Client::new();
        let roadmap = json!({"n": 1, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000001",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"]}]});
        let step = json!({"n": 2, "scope": "tree/t_0000000000000001", "d": [{"t": "node", "id": "big-task",
            "born": "1000:1:r_aaaaaaaaaaaa", "life": ["alive", "1000:1:r_aaaaaaaaaaaa"],
            "f": {"label": ["Big task", "1000:1:r_aaaaaaaaaaaa"]}}]});
        let mut pending = vec![roadmap, step];
        let mut results = Vec::new();
        while !pending.is_empty() {
            let push = json!({
                "replica": "rp_00000000000000000000000000000001",
                "account": "A",
                "ackThrough": 0,
                "intents": pending,
            });
            let pushed: Value = client
                .post(served.public_url("/roadmap/v1/sync/push"))
                .header("authorization", "Bearer s-john")
                .header("sync-schema", "17")
                .json(&push)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            results.extend(pushed["results"].as_array().unwrap().iter().cloned());

            let Some(retry) = pushed.get("retry").filter(|retry| !retry.is_null()) else {
                break;
            };
            tokio::time::sleep(Duration::from_millis(retry["retryAfterMs"].as_u64().unwrap())).await;
            let from = retry["n"].as_u64().unwrap();
            pending.retain(|intent| intent["n"].as_u64().unwrap() >= from);
        }

        let pull = json!({"scopes": [
            {"scope": "self/roadmap", "cursor": null},
            {"scope": "tree/t_0000000000000001", "cursor": null},
        ]});
        let pulled: Value = client
            .post(served.public_url("/roadmap/v1/sync/pull"))
            .header("authorization", "Bearer s-john")
            .header("sync-schema", "17")
            .json(&pull)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        served.stop().await.unwrap();

        let rows: Vec<(String, String, String, Value)> = pulled["pages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|page| {
                let scope = page["scope"].as_str().unwrap().to_owned();
                let rows = page["rows"].as_array().unwrap().clone();
                rows.into_iter().map(move |row| {
                    let t = row["t"].as_str().unwrap().to_owned();
                    let id = row["id"].as_str().unwrap().to_owned();
                    (scope.clone(), t, id, row["f"].clone())
                })
            })
            .collect();
        assert_eq!(
            results,
            [json!({"n": 1, "s": "ok", "seq": 1}), json!({"n": 2, "s": "ok", "seq": 1})]
        );
        assert_eq!(
            rows,
            [
                ("self/roadmap".to_owned(), "tree".to_owned(), "t_0000000000000001".to_owned(), Value::Null),
                (
                    "tree/t_0000000000000001".to_owned(),
                    "node".to_owned(),
                    "big-task".to_owned(),
                    json!({"label": ["Big task", "1000:1:r_aaaaaaaaaaaa"]})
                ),
            ]
        );
    })
    .await;
}
