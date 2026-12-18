use std::sync::Arc;

use axum::Json;
use axum::routing::post;
use serde_json::{Value, json};
use server::clock::WallClock;
use tokio::net::TcpListener;

use crate::support::{Served, with_database};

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
                    "content": [{"type": "text", "text": "get_tree: no such tree \"t_0000000000000001\""}],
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
