use std::iter;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::routing::{post, put};
use serde_json::{Value, json};
use service_shell::clock::WallClock;
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};

use crate::support::{Push, Served, roadmap, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_read_key_opens_a_session_reads_through_it_and_ends_it() {
    with_database("mcp", async |database_url| {
        let platform = axum::Router::new().route(
            "/internal/credentials/resolve",
            post(async |Json(body): Json<Value>| match body["token"].as_str() {
                Some("john-doe-key") => Json(json!({
                    "kind": "mcpKey",
                    "id": "k-john",
                    "account": "john-doe",
                    "name": "Big laptop",
                    "grants": ["roadmap:read"],
                })),
                Some("john-doe-session") => Json(json!({
                    "kind": "session",
                    "id": "s-john",
                    "account": "john-doe",
                    "expiresAt": 4_102_444_800_000_u64,
                })),
                Some(_) | None => Json(json!({"kind": "unknown"})),
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url), Arc::new(WallClock)).await;
        let endpoint = served.public_url("/roadmap/mcp");
        let client = reqwest::Client::new();

        let anonymous = client.post(&endpoint).body("{}").send().await.unwrap();
        let session_bearer = client.post(&endpoint).bearer_auth("john-doe-session").body("{}").send().await.unwrap();
        let session_cookie = client
            .post(&endpoint)
            .header("cookie", "wm_session=john-doe-session")
            .body("{}")
            .send()
            .await
            .unwrap();
        let initialized = client
            .post(&endpoint)
            .bearer_auth("john-doe-key")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
            .send()
            .await
            .unwrap();
        let session = initialized.headers()["mcp-session-id"].to_str().unwrap().to_owned();
        let initialize: Value = initialized.json().await.unwrap();

        let call = |body: &'static str| {
            client
                .post(&endpoint)
                .bearer_auth("john-doe-key")
                .header("mcp-session-id", &session)
                .header("mcp-protocol-version", "2025-06-18")
                .body(body)
                .send()
        };
        let listed: Value = call(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let absent: Value = call(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"roadmap_get_tree","arguments":{"treeId":"t_0000000000000001"}}}"#,
        )
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let trees: Value = call(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"roadmap_list_trees","arguments":{}}}"#,
        )
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let resources: Value = call(r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#)
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let old_version = client
            .post(&endpoint)
            .bearer_auth("john-doe-key")
            .header("mcp-session-id", &session)
            .header("mcp-protocol-version", "2023-01-01")
            .body(r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#)
            .send()
            .await
            .unwrap();
        let old_version = (old_version.status().as_u16(), old_version.json::<Value>().await.unwrap());
        let mut ended = Vec::new();
        for _ in 0..2 {
            let response = client
                .delete(&endpoint)
                .bearer_auth("john-doe-key")
                .header("mcp-session-id", &session)
                .send()
                .await
                .unwrap();
            ended.push((response.status().as_u16(), response.text().await.unwrap()));
        }
        let metadata: Value = client
            .get(served.public_url("/.well-known/oauth-protected-resource/roadmap/mcp"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        let tools: Vec<&str> =
            listed["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        let challenge = "Bearer resource_metadata=\"https://api.windmill.works/.well-known/oauth-protected-resource/roadmap/mcp\"";
        let mut refusals = Vec::new();
        for refused in [anonymous, session_bearer, session_cookie] {
            let status = refused.status().as_u16();
            let challenge = refused.headers()["www-authenticate"].to_str().unwrap().to_owned();
            refusals.push((status, challenge, refused.json::<Value>().await.unwrap()));
        }
        let unadmitted = |message: &str| {
            let body = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32001, "message": message}});
            (401, challenge.to_owned(), body)
        };
        let resource_uris: Vec<&str> =
            resources["result"]["resources"].as_array().unwrap().iter().map(|resource| resource["uri"].as_str().unwrap()).collect();
        assert_eq!(
            refusals,
            [
                unadmitted("authorization required: send a personal MCP key or an OAuth token as an Authorization bearer"),
                unadmitted("a session signs in to the app, not to MCP: send a personal MCP key or an OAuth token"),
                unadmitted("MCP reads no cookie: send a personal MCP key or an OAuth token as an Authorization bearer"),
            ]
        );
        assert_eq!(initialize["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            tools,
            [
                "roadmap_get_nodes",
                "roadmap_list_trees",
                "roadmap_get_tree",
                "roadmap_get_diagnostics",
                "roadmap_get_progress",
                "roadmap_find_nodes"
            ]
        );
        assert_eq!(
            absent,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "result": {
                    "content": [{"type": "text", "text": "roadmap_get_tree: no such tree \"t_0000000000000001\""}],
                    "isError": true,
                },
            })
        );
        assert_eq!(trees["result"]["structuredContent"], json!({"trees": []}));
        assert_eq!(resource_uris, ["windmill://quickstart"]);
        assert_eq!(
            old_version,
            (
                400,
                json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {
                        "code": -32600,
                        "message": "MCP-Protocol-Version \"2023-01-01\" is not one this server speaks: 2025-06-18, 2025-03-26, \
                                    2024-11-05",
                    },
                })
            )
        );
        assert_eq!(
            ended,
            [
                (204, String::new()),
                (404, r#"{"error":{"code":-32001,"message":"unknown or expired session"},"id":null,"jsonrpc":"2.0"}"#.to_owned()),
            ]
        );
        assert_eq!(
            metadata,
            json!({
                "resource": "https://api.windmill.works/roadmap/mcp",
                "authorization_servers": ["https://api.windmill.works"],
                "bearer_methods_supported": ["header"],
                "scopes_supported": ["roadmap:read", "roadmap:write", "roadmap:delete"],
            })
        );

        served.stop().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_write_key_edits_a_roadmap_through_the_tools_and_reads_it_back_whole() {
    with_database("mcp_writes", async |database_url| {
        let platform = axum::Router::new()
            .route(
                "/internal/credentials/resolve",
                post(async |Json(body): Json<Value>| match body["token"].as_str() {
                    Some("john-doe-key") => Json(json!({
                        "kind": "mcpKey",
                        "id": "k-john",
                        "account": "john-doe",
                        "name": "Big laptop",
                        "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"],
                    })),
                    Some("john-doe-session") => Json(json!({
                        "kind": "session",
                        "id": "s-john",
                        "account": "john-doe",
                        "expiresAt": 4_102_444_800_000_u64,
                    })),
                    Some(_) | None => Json(json!({"kind": "unknown"})),
                }),
            )
            .route("/internal/sessions/{sid}/replicas/roadmap", put(async || StatusCode::NO_CONTENT));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let served = Served::serve(
            &Served::config_with_platform(database_url, &platform_url),
            Arc::new(WallClock),
        )
        .await;

        let mut intents = roadmap("t_0000000000000001");
        intents.push(json!({"n": 3, "scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Big roadmap", "1000:2:r_aaaaaaaaaaaa"]}}]}));
        let pushed = served
            .push(Push {
                token: "john-doe-session",
                account: "john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents,
            })
            .await;

        let endpoint = served.public_url("/roadmap/mcp");
        let client = reqwest::Client::new();
        let initialized = client
            .post(&endpoint)
            .bearer_auth("john-doe-key")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
            .send()
            .await
            .unwrap();
        let session = initialized.headers()["mcp-session-id"].to_str().unwrap().to_owned();
        let call = async |id: u64, name: &str, arguments: Value| -> Value {
            let body = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            });
            client
                .post(&endpoint)
                .bearer_auth("john-doe-key")
                .header("mcp-session-id", &session)
                .header("mcp-protocol-version", "2025-06-18")
                .json(&body)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap()
        };
        let answered = |id: u64, answer: Value| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": answer.to_string()}],
                    "structuredContent": answer,
                    "isError": false,
                },
            })
        };
        let refused = |id: u64, sentence: &str| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"content": [{"type": "text", "text": sentence}], "isError": true},
            })
        };

        let tree = "t_0000000000000001";
        let created = call(
            2,
            "roadmap_create_node",
            json!({"treeId": tree, "id": "small-task", "label": "Small task", "color": "sky"}),
        )
        .await;

        let link = json!({"treeId": tree, "add": [{"from": "big-task", "to": "small-task"}], "expectedSeq": 3});
        let linked = call(3, "roadmap_change_edges", link.clone()).await;
        let linked_again = call(4, "roadmap_change_edges", link).await;

        let last = json!({
            "treeId": tree,
            "id": "last-task",
            "label": "Last task",
            "color": "gold",
            "prerequisites": ["small-task"],
            "requestId": "req-1",
        });
        let created_last = call(5, "roadmap_create_node", last.clone()).await;
        let resent_last = call(6, "roadmap_create_node", last).await;

        let deleted = call(
            7,
            "roadmap_delete_node",
            json!({"treeId": tree, "nodeIds": ["last-task"], "prune": true}),
        )
        .await;
        let renamed = call(
            8,
            "roadmap_update_nodes",
            json!({"treeId": tree, "updates": [
                {"nodeId": "small-task", "label": "Smaller task"},
                {"nodeId": "big-task", "status": "complete"},
            ]}),
        )
        .await;
        let imported = call(
            9,
            "roadmap_import_subgraph",
            json!({
                "treeId": tree,
                "nodes": [{"id": "new-task", "label": "New task", "kind": "build", "prerequisites": ["small-task"]}],
                "kinds": [{"id": "build", "hue": "plum", "label": "Build"}],
            }),
        )
        .await;

        let read = call(
            10,
            "roadmap_get_tree",
            json!({"treeId": tree, "fields": ["id", "label", "color", "prerequisites", "status"], "includeEdges": true}),
        )
        .await;

        let pushed: Vec<&Value> = pushed.iter().map(|result| &result["s"]).collect();
        assert_eq!(pushed, ["ok", "ok", "ok"]);

        let small_created =
            json!({"applied": true, "diagnosticsClean": true, "id": "small-task", "introducedDiagnostics": [], "seq": 3});
        assert_eq!(created, answered(2, small_created));
        assert_eq!(
            linked,
            answered(
                3,
                json!({
                    "addedEdges": [{"from": "big-task", "to": "small-task"}],
                    "applied": true,
                    "diagnosticsClean": true,
                    "dryRun": false,
                    "introducedDiagnostics": [],
                    "removedEdges": [],
                    "seq": 4,
                    "treeId": "t_0000000000000001",
                    "unchangedEdges": 0,
                })
            )
        );
        assert_eq!(
            linked_again,
            refused(
                4,
                "roadmap_change_edges: expectedSeq conflict: requested 3, current seq is 4. Nothing changed; read \
                 get_nodes or get_tree and retry with the current seq."
            )
        );

        let last_created =
            json!({"applied": true, "diagnosticsClean": true, "id": "last-task", "introducedDiagnostics": [], "seq": 5});
        assert_eq!(
            [created_last, resent_last],
            [answered(5, last_created.clone()), answered(6, last_created)]
        );

        assert_eq!(
            deleted,
            answered(7, json!({
                "applied": true,
                "diagnosticsClean": true,
                "ids": ["last-task"],
                "introducedDiagnostics": [],
                "pruned": {"edges": 1, "progress": 0},
                "seq": 6,
            }))
        );
        assert_eq!(
            renamed,
            answered(8, json!({
                "applied": true,
                "changedNodeIds": ["small-task"],
                "diagnosticsClean": true,
                "dryRun": false,
                "introducedDiagnostics": [],
                "progress": [{"nodeId": "big-task", "prerequisitesMet": true, "status": "complete"}],
                "seq": 7,
                "treeId": "t_0000000000000001",
                "unchangedNodeIds": [],
            }))
        );

        assert_eq!(
            imported,
            answered(9, json!({
                "diagnosticsClean": true,
                "edges": 1,
                "graphApplied": true,
                "imported": true,
                "introducedDiagnostics": [],
                "keptEdgeCount": 0,
                "keptEdges": [],
                "kindCollisions": [],
                "kinds": 1,
                "newKinds": 1,
                "newNodes": 1,
                "nodeCollisions": [],
                "nodes": 1,
                "prerequisiteMode": "merge",
                "progressApplied": true,
                "seq": 8,
                "tombstoned": {"edges": 0, "nodes": 0},
            }))
        );

        assert_eq!(
            read,
            answered(10, json!({
                "count": 3,
                "edges": [{"from": "big-task", "to": "small-task"}, {"from": "small-task", "to": "new-task"}],
                "seq": 8,
                "tree": {
                    "depth": 0,
                    "guide": {"text": "", "yours": true},
                    "guides": [],
                    "id": "t_0000000000000001",
                    "kinds": [{"hue": "plum", "id": "build", "label": "Build"}],
                    "nodes": [
                        {
                            "color": "terracotta",
                            "id": "big-task",
                            "label": "Big task",
                            "prerequisites": [],
                            "status": "complete",
                        },
                        {
                            "color": "sky",
                            "id": "small-task",
                            "label": "Smaller task",
                            "prerequisites": ["big-task"],
                            "status": "none",
                        },
                        {
                            "color": "plum",
                            "id": "new-task",
                            "label": "New task",
                            "prerequisites": ["small-task"],
                            "status": "none",
                        },
                    ],
                    "parent": null,
                    "path": [],
                    "root": "t_0000000000000001",
                    "title": "Big roadmap",
                    "url": "https://windmill.works/#/app/t_0000000000000001",
                },
            }))
        );

        served.stop().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_write_key_makes_files_branches_and_deletes_a_roadmap_through_the_tools() {
    with_database("mcp_tree_writes", async |database_url| {
        let platform = axum::Router::new().route(
            "/internal/credentials/resolve",
            post(async |Json(body): Json<Value>| match body["token"].as_str() {
                Some("john-doe-key") => Json(json!({
                    "kind": "mcpKey",
                    "id": "k-john",
                    "account": "john-doe",
                    "name": "Big laptop",
                    "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"],
                })),
                Some(_) | None => Json(json!({"kind": "unknown"})),
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, &platform_url), clock).await;

        let endpoint = served.public_url("/roadmap/mcp");
        let client = reqwest::Client::new();
        let initialized = client
            .post(&endpoint)
            .bearer_auth("john-doe-key")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
            .send()
            .await
            .unwrap();
        let session = initialized.headers()["mcp-session-id"].to_str().unwrap().to_owned();
        let call = async |id: u64, name: &str, arguments: Value| -> Value {
            let body = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            });
            let answer: Value = client
                .post(&endpoint)
                .bearer_auth("john-doe-key")
                .header("mcp-session-id", &session)
                .header("mcp-protocol-version", "2025-06-18")
                .json(&body)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            match answer["result"].get("structuredContent") {
                Some(content) => content.clone(),
                None => answer,
            }
        };

        let created = call(2, "roadmap_create_tree", json!({"title": "Big roadmap", "requestId": "req-tree"})).await;
        let tree = created["treeId"].as_str().unwrap().to_owned();

        let added = call(3, "roadmap_add_kind", json!({"treeId": tree, "id": "draw", "hue": "plum", "label": "Draw"})).await;
        let updated = call(4, "roadmap_update_kind", json!({"treeId": tree, "id": "draw", "hue": "sky"})).await;

        let foldered = call(
            5,
            "roadmap_update_folders",
            json!({"rows": [{"op": "create", "name": "Big folder"}], "requestId": "req-folder"}),
        )
        .await;
        let folder = foldered["rows"][0]["folderId"].as_str().unwrap().to_owned();
        let filed = call(6, "roadmap_update_tree", json!({"treeId": tree, "folder": folder})).await;

        let stepped = call(7, "roadmap_create_node", json!({"treeId": tree, "id": "big-task", "label": "Big task"})).await;
        let branched = call(
            8,
            "roadmap_create_subtree",
            json!({"treeId": tree, "nodeId": "big-task", "requestId": "req-subtree"}),
        )
        .await;
        let subtree = branched["subtree"]["id"].as_str().unwrap().to_owned();

        let removed = call(9, "roadmap_remove_kind", json!({"treeId": tree, "id": "draw"})).await;
        let listed = call(10, "roadmap_list_trees", json!({"folder": folder})).await;
        let read = call(11, "roadmap_get_tree", json!({"treeId": tree, "fields": ["id", "label"]})).await;

        let deleted = call(12, "roadmap_delete_tree", json!({"treeId": tree})).await;
        let listed_after = call(13, "roadmap_list_trees", json!({})).await;

        assert_eq!(
            [&tree, &folder, &subtree],
            ["t_26169b071c0c23ac", "f_5b478358dc5409b1", "t_773a882435338629"]
        );
        assert_eq!(
            created,
            json!({
                "treeId": "t_26169b071c0c23ac",
                "url": "https://windmill.works/#/app/t_26169b071c0c23ac",
                "kinds": [
                    {"id": "build", "hue": "terracotta", "label": "Build"},
                    {"id": "learn", "hue": "olive", "label": "Learn"},
                    {"id": "milestone", "hue": "gold", "label": "Milestone"},
                ],
            })
        );
        assert_eq!(
            [added, updated],
            [
                json!({"applied": true, "seq": 2, "id": "draw", "diagnosticsClean": true, "introducedDiagnostics": []}),
                json!({
                    "applied": true,
                    "seq": 3,
                    "id": "draw",
                    "diagnosticsClean": true,
                    "introducedDiagnostics": [],
                    "repaintedNodes": 0,
                }),
            ]
        );
        assert_eq!(
            [foldered, filed],
            [
                json!({"applied": true, "rows": [{"op": "create", "folderId": "f_5b478358dc5409b1"}]}),
                json!({"applied": true, "seq": 3}),
            ]
        );
        assert_eq!(
            stepped,
            json!({
                "applied": true,
                "seq": 4,
                "id": "big-task",
                "kind": "build",
                "diagnosticsClean": true,
                "introducedDiagnostics": [],
            })
        );
        assert_eq!(
            branched,
            json!({
                "created": true,
                "subtree": {
                    "id": "t_773a882435338629",
                    "root": "t_26169b071c0c23ac",
                    "parent": {"tree": "t_26169b071c0c23ac", "step": "big-task"},
                    "depth": 1,
                },
                "parentSeq": 5,
            })
        );
        assert_eq!(
            removed,
            json!({"applied": true, "seq": 6, "id": "draw", "diagnosticsClean": true, "introducedDiagnostics": []})
        );

        assert_eq!(
            listed,
            json!({"trees": [{
                "id": "t_26169b071c0c23ac",
                "title": "Big roadmap",
                "url": "https://windmill.works/#/app/t_26169b071c0c23ac",
                "folder": {"id": "f_5b478358dc5409b1", "name": "Big folder"},
                "dominantKind": "terracotta",
                "done": 0,
                "total": 1,
                "createdAt": 1_800_000_000_000_u64,
                "updatedAt": 1_800_000_000_000_u64,
            }]})
        );
        assert_eq!(
            read,
            json!({
                "count": 1,
                "seq": 6,
                "tree": {
                    "depth": 0,
                    "guide": {"text": "", "yours": true},
                    "guides": [],
                    "id": "t_26169b071c0c23ac",
                    "kinds": [
                        {"hue": "terracotta", "id": "build", "label": "Build"},
                        {"hue": "olive", "id": "learn", "label": "Learn"},
                        {"hue": "gold", "id": "milestone", "label": "Milestone"},
                    ],
                    "nodes": [{"id": "big-task", "label": "Big task"}],
                    "parent": null,
                    "path": [],
                    "root": "t_26169b071c0c23ac",
                    "title": "Big roadmap",
                    "url": "https://windmill.works/#/app/t_26169b071c0c23ac",
                },
            })
        );

        assert_eq!(
            deleted,
            json!({
                "deleted": true,
                "id": "t_26169b071c0c23ac",
                "branch": {"subtrees": 1, "steps": 1},
                "removed": [],
            })
        );
        assert_eq!(listed_after, json!({"trees": []}));

        served.stop().await.unwrap();
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_longest_imports_land_and_are_read_a_page_at_a_time_and_one_past_the_description_cap_is_refused()
 {
    with_database("mcp_body_limit", async |database_url| {
        let platform = axum::Router::new()
            .route(
                "/internal/credentials/resolve",
                post(async |Json(body): Json<Value>| match body["token"].as_str() {
                    Some("john-doe-key") => Json(json!({
                        "kind": "mcpKey",
                        "id": "k-john",
                        "account": "john-doe",
                        "name": "Big laptop",
                        "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"],
                    })),
                    Some("john-doe-session") => Json(json!({
                        "kind": "session",
                        "id": "s-john",
                        "account": "john-doe",
                        "expiresAt": 4_102_444_800_000_u64,
                    })),
                    Some(_) | None => Json(json!({"kind": "unknown"})),
                }),
            )
            .route("/internal/sessions/{sid}/replicas/roadmap", put(async || StatusCode::NO_CONTENT));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let served = Served::serve(
            &Served::config_with_platform(database_url, &platform_url),
            Arc::new(WallClock),
        )
        .await;

        let mut intents = roadmap("t_0000000000000001");
        intents.push(json!({"n": 3, "scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
            "f": {"title": ["Big roadmap", "1000:2:r_aaaaaaaaaaaa"]}}]}));
        let pushed = served
            .push(Push {
                token: "john-doe-session",
                account: "john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents,
            })
            .await;
        let pushed: Vec<&Value> = pushed.iter().map(|result| &result["s"]).collect();

        let endpoint = served.public_url("/roadmap/mcp");
        let client = reqwest::Client::new();
        let initialized = client
            .post(&endpoint)
            .bearer_auth("john-doe-key")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
            .send()
            .await
            .unwrap();
        let session = initialized.headers()["mcp-session-id"].to_str().unwrap().to_owned();
        // Each call is sent as the longest body the door takes: spaces fill what its JSON leaves.
        let call = async |id: u64, name: &str, arguments: Value| -> (u16, Value) {
            let body = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            });
            let mut sent = body.to_string();
            sent.extend(iter::repeat_n(' ', 1024 * 1024 - sent.len()));
            let answered = client
                .post(&endpoint)
                .bearer_auth("john-doe-key")
                .header("mcp-session-id", &session)
                .header("mcp-protocol-version", "2025-06-18")
                .body(sent)
                .send()
                .await
                .unwrap();
            let status = answered.status().as_u16();
            let answer: Value = answered.json().await.unwrap();
            (status, answer)
        };
        let import = |tasks: RangeInclusive<usize>, description: &str| -> Value {
            let nodes: Vec<Value> = tasks
                .map(|node| json!({"id": format!("task-{node:03}"), "label": "Big task", "description": description}))
                .collect();
            json!({"treeId": "t_0000000000000001", "nodes": nodes})
        };

        let landed = call(2, "roadmap_import_subgraph", import(1..=49, &"x".repeat(16_000))).await;
        let past_the_cap = call(3, "roadmap_import_subgraph", import(1..=25, &"é".repeat(16_000))).await;
        for part in 1..6 {
            let tasks = 49 * part + 1..=49 * (part + 1);
            let (_, next) = call(5, "roadmap_import_subgraph", import(tasks, &"x".repeat(16_000))).await;
            assert_eq!(next["result"]["structuredContent"]["newNodes"], 49, "{next}");
        }

        let page = json!({"treeId": "t_0000000000000001", "fields": ["id", "description"], "limit": 1000});
        let (read_status, read) = call(4, "roadmap_get_tree", page).await;

        assert_eq!(pushed, ["ok", "ok", "ok"]);

        let imported = json!({
            "diagnosticsClean": true,
            "edges": 0,
            "graphApplied": true,
            "imported": true,
            "introducedDiagnostics": [],
            "keptEdgeCount": 0,
            "keptEdges": [],
            "kindCollisions": [],
            "kinds": 0,
            "newKinds": 0,
            "newNodes": 49,
            "nodeCollisions": [],
            "nodes": 49,
            "prerequisiteMode": "merge",
            "progressApplied": true,
            "seq": 3,
            "tombstoned": {"edges": 0, "nodes": 0},
        });
        assert_eq!(
            landed,
            (
                200,
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "result": {
                        "content": [{"type": "text", "text": imported.to_string()}],
                        "structuredContent": imported,
                        "isError": false,
                    },
                })
            )
        );
        assert_eq!(
            past_the_cap,
            (
                200,
                json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": "roadmap_import_subgraph: nodes carries 800000 bytes of description text, 13568 \
                                     over the 786432-byte cap one call may carry — split the import",
                        }],
                        "isError": true,
                    },
                })
            )
        );

        let page = &read["result"]["structuredContent"];
        let shown = page["tree"]["nodes"].as_array().unwrap().len();
        assert_eq!((read_status, shown, &page["nextCursor"]), (200, 263, &json!("task-262")));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_s_agents_have_four_messages_that_never_end_and_its_pushes_and_every_other_call_still_land()
 {
    with_database("mcp_stalled", async |database_url| {
        let platform = axum::Router::new()
            .route(
                "/internal/credentials/resolve",
                post(async |Json(body): Json<Value>| {
                    let token = body["token"].as_str().unwrap();
                    match token.split_once('-') {
                        Some((name, "key")) => Json(json!({
                            "kind": "mcpKey",
                            "id": format!("k-{name}"),
                            "account": name,
                            "name": "Big laptop",
                            "grants": ["roadmap:read"],
                        })),
                        Some((name, _)) => Json(json!({
                            "kind": "session",
                            "id": format!("s-{name}"),
                            "account": name,
                            "expiresAt": 4_102_444_800_000_u64,
                        })),
                        None => Json(json!({"kind": "unknown"})),
                    }
                }),
            )
            .route("/internal/sessions/{sid}/replicas/roadmap", put(async || StatusCode::NO_CONTENT));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let platform_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, platform).await });
        let served = Served::serve(
            &Served::config_with_platform(database_url, &platform_url),
            Arc::new(WallClock),
        )
        .await;

        let client = reqwest::Client::new();
        let small_call = async |name: &str| {
            let answered = client
                .post(served.public_url("/roadmap/mcp"))
                .bearer_auth(format!("{name}-key"))
                .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
                .send()
                .await
                .unwrap();
            answered.status().as_u16()
        };
        let longest = 1024 * 1024;
        let unfinished = vec![b' '; longest - 1];

        let mut stalled = Vec::new();
        for _ in 0..4 {
            let mut post = TcpStream::connect(served.public_address()).await.unwrap();
            let head = format!(
                "POST /roadmap/mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer ann-key\r\n\
                 Content-Length: {longest}\r\n\r\n"
            );
            post.write_all(head.as_bytes()).await.unwrap();
            post.write_all(&unfinished).await.unwrap();
            stalled.push(post);
        }

        // What is written is not yet read: her next call is asked, slower than the limiter, until it is refused.
        let refusing = async {
            while small_call("ann").await != 503 {
                sleep(Duration::from_millis(250)).await;
            }
        };
        let refused = timeout(Duration::from_secs(60), refusing).await;
        let carl_beside_ann = small_call("carl").await;

        let mut landed = Vec::new();
        for (account, replica, tree) in [
            ("ann", "rp_00000000000000000000000000000001", "t_0000000000000001"),
            ("carl", "rp_00000000000000000000000000000002", "t_0000000000000002"),
        ] {
            let pushed = served
                .push(Push {
                    token: &format!("{account}-session"),
                    account,
                    replica,
                    intents: roadmap(tree),
                })
                .await;
            landed.extend(pushed.into_iter().map(|result| result["s"].clone()));
        }
        let still_refused = small_call("ann").await;

        drop(stalled);
        served.stop().await.unwrap();

        assert_eq!(landed, ["ok", "ok", "ok", "ok"]);
        assert_eq!(refused, Ok(()));
        assert_eq!([carl_beside_ann, still_refused], [200, 503]);
    })
    .await;
}
