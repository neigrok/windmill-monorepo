use std::time::Duration;

use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, ORIGIN,
};
use reqwest::{Method, Response};
use serde_json::{Value, json};

use crate::support::{ProductService, ServedGateway, garden, orchard};

#[tokio::test]
async fn a_page_reads_an_answer_only_from_a_listed_origin() {
    let garden = ProductService::start(garden).await;
    let orchard = ProductService::start(orchard).await;
    let reach = Duration::from_secs(5);
    let gateway = ServedGateway::start(garden.address(), orchard.address(), reach).await;
    let ping = json!({"id": 1, "method": "ping"});

    let asked = [
        gateway.request(Method::OPTIONS, "/mcp").header(ORIGIN, "https://inspector.example"),
        gateway.message(&ping).header(ORIGIN, "https://inspector.example"),
        gateway.message(&ping).header(ORIGIN, "https://field.example"),
        gateway.message(&ping),
    ];
    let mut seen = Vec::new();
    for request in asked {
        let answer = request.send().await.unwrap();
        let header =
            |name| answer.headers().get(name).map(|value| value.to_str().unwrap().to_owned());
        seen.push((
            answer.status().as_u16(),
            header(ACCESS_CONTROL_ALLOW_ORIGIN),
            header(ACCESS_CONTROL_EXPOSE_HEADERS),
            header(ACCESS_CONTROL_ALLOW_METHODS),
            header(ACCESS_CONTROL_ALLOW_HEADERS),
        ));
    }

    let text = |value: &str| Some(value.to_owned());
    assert_eq!(
        seen,
        [
            (
                204,
                text("https://inspector.example"),
                text("WWW-Authenticate"),
                text("GET, POST, OPTIONS"),
                text("content-type, authorization, mcp-protocol-version, mcp-session-id"),
            ),
            (
                200,
                text("https://inspector.example"),
                text("WWW-Authenticate"),
                None,
                None,
            ),
            (403, None, None, None, None),
            (200, None, None, None, None),
        ]
    );
}

#[tokio::test]
async fn an_address_past_its_burst_is_refused_and_the_health_check_never_is() {
    let garden = ProductService::start(garden).await;
    let orchard = ProductService::start(orchard).await;
    let reach = Duration::from_secs(5);
    let gateway = ServedGateway::start(garden.address(), orchard.address(), reach).await;
    let ping = json!({"id": 1, "method": "ping"});

    let pinged =
        (0..100).map(|_| gateway.message(&ping).header("cf-connecting-ip", "192.0.2.10").send());
    let pinged = futures_util::future::join_all(pinged).await;
    let refused = pinged.into_iter().map(Result::unwrap).filter(|answer| answer.status() == 429);
    let mut refused: Vec<Response> = refused.collect();
    let another = gateway.message(&ping).header("cf-connecting-ip", "192.0.2.20").send().await;
    let health = gateway.request(Method::GET, "/health").header("cf-connecting-ip", "192.0.2.10");
    let health: Value = health.send().await.unwrap().json().await.unwrap();

    assert!(
        (1..=50).contains(&refused.len()),
        "{} are refused",
        refused.len()
    );
    let told: Value = refused.remove(0).json().await.unwrap();
    assert_eq!(
        told,
        json!({"code": "rate_limited", "error": "rate limited"})
    );
    assert_eq!(another.unwrap().status(), 200);
    assert_eq!(health, json!({"status": "ready"}));
}
