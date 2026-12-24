use std::time::Duration;

use axum::http::StatusCode;
use axum::http::header::{ALLOW, COOKIE, WWW_AUTHENTICATE};
use axum::response::{IntoResponse, Response};
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{ProductService, ServedGateway, garden};

#[tokio::test]
async fn whoever_is_not_signed_in_is_sent_to_the_one_document_that_says_where() {
    fn unknown(_message: &Value) -> Response {
        let error = json!({"code": -32001, "message": "the bearer is unknown, expired or revoked"});
        let body = json!({"error": error, "id": null, "jsonrpc": "2.0"});
        (StatusCode::UNAUTHORIZED, body.to_string()).into_response()
    }
    let garden = ProductService::start(garden).await;
    let orchard = ProductService::start(unknown).await;
    let reach = Duration::from_secs(5);
    let gateway = ServedGateway::start(garden.address(), orchard.address(), reach).await;

    let list = json!({"id": 1, "method": "tools/list"});
    let call = json!({"id": 2, "method": "tools/call", "params": {"name": "orchard_pick"}});
    let anonymous = gateway.request(Method::POST, "/mcp").body(list.to_string());
    let page = gateway.request(Method::POST, "/mcp").header(COOKIE, "session=john-web");
    let sent = [
        anonymous,
        page,
        gateway.message(&list),
        gateway.message(&call),
    ];
    let mut refused = Vec::new();
    for request in sent {
        let answer = request.send().await.unwrap();
        let status = answer.status().as_u16();
        let challenge = answer.headers()[WWW_AUTHENTICATE].to_str().unwrap().to_owned();
        let body: Value = answer.json().await.unwrap();
        let message = body["error"]["message"].as_str().unwrap().to_owned();
        refused.push((status, challenge, message));
    }

    let document = gateway.request(Method::GET, "/.well-known/oauth-protected-resource/mcp");
    let document: Value = document.send().await.unwrap().json().await.unwrap();
    let stream = gateway.request(Method::GET, "/mcp").send().await.unwrap();
    let end = gateway.request(Method::DELETE, "/mcp").send().await.unwrap();

    let expected = [
        "authorization required: send a personal MCP key or an OAuth token as an Authorization bearer",
        "MCP reads no cookie: send a personal MCP key or an OAuth token as an Authorization bearer",
        "the bearer is unknown, expired or revoked",
        "the bearer is unknown, expired or revoked",
    ]
    .map(|message| {
        let challenge = "Bearer resource_metadata=\"https://windmill.example/.well-known/oauth-protected-resource/mcp\"";
        (401, challenge.to_owned(), message.to_owned())
    });
    assert_eq!(refused, expected);
    assert_eq!(
        document,
        json!({
            "resource": "https://windmill.example/mcp",
            "authorization_servers": ["https://windmill.example"],
            "bearer_methods_supported": ["header"],
        })
    );
    let not_allowed =
        [stream, end].map(|answer| (answer.status(), answer.headers()[ALLOW].clone()));
    assert_eq!(
        not_allowed
            .map(|(status, allowed)| (status.as_u16(), allowed.to_str().unwrap().to_owned())),
        [(405, "POST".to_owned()), (405, "POST".to_owned())]
    );
}
