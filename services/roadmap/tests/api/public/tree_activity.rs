use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use serde_json::{Value, json};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use tokio::net::TcpListener;

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn activity_answers_the_events_after_since_as_the_web_parses_them() {
    with_database("rest_activity", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), clock).await;
        let mut intents = sailing();
        intents.push(json!({"n": 4, "scope": "tree/t_0000000000000001", "d": [{"t": "node", "id": "drop-anchor",
            "born": "1000:6:r_aaaaaaaaaaaa", "life": ["alive", "1000:6:r_aaaaaaaaaaaa"],
            "f": {"label": ["Drop anchor", "1000:6:r_aaaaaaaaaaaa"]}}]}));
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents,
            })
            .await;
        let client = reqwest::Client::new();
        let activity = async |query: &str| {
            let url = served.public_url(&format!("/v1/trees/t_0000000000000001/activity{query}"));
            client.get(url).send().await.unwrap().json::<Value>().await.unwrap()
        };

        let whole = activity("?since=0&limit=200").await;
        let after_first = activity("?since=1&limit=1").await;

        served.stop().await.unwrap();

        let sailing = json!({"id": "1", "seq": 1, "at": 1_800_000_000_000_u64, "actor": "", "verb": "added",
            "nodeId": "rig-the-boat", "label": "Rig the boat", "kind": "sky", "summary": "added 3 nodes"});
        let anchor = json!({"id": "2", "seq": 2, "at": 1_800_000_000_000_u64, "actor": "", "verb": "added",
            "nodeId": "drop-anchor", "label": "Drop anchor", "kind": "terracotta", "summary": "added Drop anchor"});
        assert_eq!(whole, json!({"events": [sailing, anchor]}));
        assert_eq!(after_first, json!({"events": [anchor]}));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn what_an_agent_did_names_its_connection_to_the_owner_and_to_nobody_else() {
    with_database("rest_activity_agent", async |database_url| {
        let resolve = post(async |Json(body): Json<Value>| {
            let session = |account: &str| {
                json!({"kind": "session", "id": account, "account": account, "expiresAt": 4_102_444_800_000_u64})
            };
            match body["token"].as_str() {
                Some("ann-key") => Json(json!({
                    "kind": "mcpKey",
                    "id": "k-ann",
                    "account": "A",
                    "name": "Big laptop",
                    "grants": ["roadmap:read", "roadmap:write"],
                })),
                Some("s-ann") => Json(session("A")),
                Some("s-bob") => Json(session("B")),
                Some(_) | None => Json(json!({"kind": "unknown"})),
            }
        });
        let platform = axum::Router::new()
            .route("/internal/credentials/resolve", resolve)
            .route("/internal/sessions/{sid}/replicas/roadmap", put(async || StatusCode::NO_CONTENT));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });

        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url), clock).await;
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents: sailing(),
            })
            .await;

        let client = reqwest::Client::new();
        let tree = "t_0000000000000001";
        let calls = [
            ("roadmap_create_node", json!({"treeId": tree, "id": "big-task", "label": "Big task", "color": "gold"})),
            ("roadmap_update_nodes", json!({"treeId": tree, "updates": [{"nodeId": "dock", "description": "Slowly."}]})),
            ("roadmap_update_tree", json!({"treeId": tree, "guide": "Sail by day."})),
        ];
        let mut failed = Vec::new();
        for (name, arguments) in calls {
            let body = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            });
            let called = client.post(served.internal_url("/mcp")).bearer_auth("ann-key").json(&body).send();
            let answer: Value = called.await.unwrap().json().await.unwrap();
            if answer["result"]["isError"] != false {
                failed.push(answer);
            }
        }

        let url = served.public_url("/v1/trees/t_0000000000000001/activity");
        let mut feeds = Vec::new();
        for reader in [Some("s-ann"), Some("s-bob"), None] {
            let asked = match reader {
                Some(token) => client.get(&url).bearer_auth(token),
                None => client.get(&url),
            };
            feeds.push(asked.send().await.unwrap().json::<Value>().await.unwrap());
        }

        served.stop().await.unwrap();

        let at = 1_800_000_000_000_u64;
        let feed = |agent: &str| {
            json!({"events": [
                {"id": "1", "seq": 1, "at": at, "actor": "", "verb": "added", "nodeId": "rig-the-boat",
                    "label": "Rig the boat", "kind": "sky", "summary": "added 3 nodes"},
                {"id": "2", "seq": 2, "at": at, "actor": agent, "verb": "added", "nodeId": "big-task",
                    "label": "Big task", "kind": "gold", "summary": "added Big task"},
                {"id": "3", "seq": 3, "at": at, "actor": agent, "verb": "described", "nodeId": "dock",
                    "label": "Dock", "kind": "sky", "summary": "changed the description of Dock"},
                {"id": "4", "seq": 4, "at": at, "actor": agent, "verb": "changed-guide",
                    "label": "", "kind": "", "summary": "changed the guide"},
            ]})
        };
        assert_eq!(failed, Vec::<Value>::new());
        assert_eq!(feeds, [feed("Big laptop"), feed(""), feed("")]);
    })
    .await;
}
