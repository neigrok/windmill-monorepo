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

        let sailing = json!({"id": "1", "seq": 1, "at": 1_800_000_000_000_u64, "actor": "",
            "changes": [{"verb": "added", "count": 3, "named": [
                {"nodeId": "rig-the-boat", "label": "Rig the boat", "kind": "sky"},
                {"nodeId": "hoist-the-sail", "label": "Hoist the sail", "kind": "sky"},
                {"nodeId": "dock", "label": "Dock", "kind": "sky"},
            ]}],
            "verb": "added", "nodeId": "rig-the-boat", "label": "Rig the boat", "kind": "sky", "summary": "added 3 nodes"});
        let anchor = json!({"id": "2", "seq": 2, "at": 1_800_000_000_000_u64, "actor": "",
            "changes": [{"verb": "added", "count": 1, "named": [
                {"nodeId": "drop-anchor", "label": "Drop anchor", "kind": "terracotta"},
            ]}],
            "verb": "added", "nodeId": "drop-anchor", "label": "Drop anchor", "kind": "terracotta",
            "summary": "added Drop anchor"});
        assert_eq!(whole, json!({"events": [sailing, anchor]}));
        assert_eq!(after_first, json!({"events": [anchor]}));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn what_an_agent_did_tells_every_change_and_names_its_connection_to_the_owner_and_to_nobody_else()
 {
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
                    "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"],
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
        let many_tasks: Vec<Value> =
            (0..51).map(|task| json!({"id": format!("task-{task:02}"), "label": "Task", "color": "plum"})).collect();
        let calls = [
            ("roadmap_create_node", json!({"treeId": tree, "id": "big-task", "label": "Big task", "color": "gold"})),
            ("roadmap_update_nodes", json!({"treeId": tree, "updates": [
                {"nodeId": "dock", "description": "Slowly."},
                {"nodeId": "big-task", "label": "Bigger task", "description": "By hand."},
            ]})),
            ("roadmap_change_edges", json!({"treeId": tree, "add": [{"from": "big-task", "to": "dock"}]})),
            ("roadmap_delete_node", json!({"treeId": tree, "nodeId": "big-task"})),
            ("roadmap_update_tree", json!({"treeId": tree, "guide": "Sail by day."})),
            ("roadmap_add_kind", json!({"treeId": tree, "id": "draw", "hue": "plum", "label": "Draw"})),
            ("roadmap_import_subgraph", json!({"treeId": tree, "nodes": [
                {"id": "small-task", "label": "Small task", "color": "plum"},
                {"id": "dock", "description": "By hand."},
            ]})),
            ("roadmap_import_subgraph", json!({"treeId": tree, "nodes": many_tasks})),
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

        let told = |feed: &Value| -> Vec<Value> {
            let events = feed["events"].as_array().unwrap();
            events
                .iter()
                .map(|event| {
                    let first_shown = json!([event["verb"], event["nodeId"], event["label"], event["kind"]]);
                    json!([event["actor"], event["summary"], first_shown, event["changes"]])
                })
                .collect()
        };
        let feed = |agent: &str| {
            let dock = json!({"nodeId": "dock", "label": "Dock", "kind": "sky"});
            let gone = json!({"nodeId": "big-task", "label": "Bigger task", "kind": "gold"});
            let small = json!({"nodeId": "small-task", "label": "Small task", "kind": "plum"});
            let first_50: Vec<Value> = (0..50)
                .map(|task| json!({"nodeId": format!("task-{task:02}"), "label": "Task", "kind": "plum"}))
                .collect();
            vec![
                json!(["", "added 3 nodes", ["added", "rig-the-boat", "Rig the boat", "sky"], [
                    {"verb": "added", "count": 3, "named": [
                        {"nodeId": "rig-the-boat", "label": "Rig the boat", "kind": "sky"},
                        {"nodeId": "hoist-the-sail", "label": "Hoist the sail", "kind": "sky"},
                        dock,
                    ]},
                ]]),
                json!([agent, "added Bigger task", ["added", "big-task", "Bigger task", "gold"], [
                    {"verb": "added", "count": 1, "named": [gone]},
                ]]),
                json!([
                    agent,
                    "renamed a step to Bigger task and described 2 nodes",
                    ["described", "big-task", "Bigger task", "gold"],
                    [
                        {"verb": "renamed", "count": 1, "named": [gone]},
                        {"verb": "described", "count": 2, "named": [gone, dock]},
                    ],
                ]),
                json!([agent, "linked Bigger task → Dock", ["linked", "dock", "Dock", "sky"], [
                    {"verb": "linked", "count": 1, "named": [
                        {"nodeId": "dock", "from": gone, "label": "Dock", "kind": "sky"},
                    ]},
                ]]),
                json!([agent, "removed Bigger task", ["removed", "big-task", "Bigger task", "gold"], [
                    {"verb": "removed", "count": 1, "named": [gone]},
                ]]),
                json!([agent, "changed the guide", ["changed-guide", null, "", ""], [
                    {"verb": "changed-guide", "count": 1, "named": [{"label": "", "kind": ""}]},
                ]]),
                json!([agent, "added a plum kind", ["added-kind", null, "Draw", "plum"], [
                    {"verb": "added-kind", "count": 1, "named": [
                        {"kindId": "draw", "label": "Draw", "kind": "plum"},
                    ]},
                ]]),
                json!([
                    agent,
                    "added Small task and changed the description of Dock",
                    ["described", "dock", "Dock", "sky"],
                    [
                        {"verb": "added", "count": 1, "named": [small]},
                        {"verb": "described", "count": 1, "named": [dock]},
                    ],
                ]),
                json!([agent, "added 51 nodes", ["added", "task-00", "Task", "plum"], [
                    {"verb": "added", "count": 51, "named": first_50},
                ]]),
            ]
        };
        assert_eq!(failed, Vec::<Value>::new());
        assert_eq!(feeds.iter().map(told).collect::<Vec<_>>(), [feed("Big laptop"), feed(""), feed("")]);
    })
    .await;
}
