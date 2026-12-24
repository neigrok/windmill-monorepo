use axum::Router;
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::ports::{CallId, Embedder, Pass, PassSigner, Segmenter};
use echoes::versions::EmbedVersion;
use models::ai_service::AiServiceClient;
use models::embedder::EmbedderClient;
use models::platform::PlatformClient;
use serde_json::json;
use tokio::net::TcpListener;

use crate::played::Played;

#[tokio::test]
async fn a_service_that_points_elsewhere_has_nothing_sent_there() {
    let (elsewhere, other_address) = Played::serve(vec![(200, "{}".to_owned())]).await;
    let mut ends = Vec::new();
    // The last two have a client send the body again.
    for status in [302, 307, 308] {
        let status = StatusCode::from_u16(status).unwrap();
        let location = other_address.to_string();
        let pointing =
            Router::new().fallback(async move || (status, [(LOCATION, location.clone())]));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: reqwest::Url =
            format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(async move { axum::serve(listener, pointing).await });

        let platform = PlatformClient::new(address.clone(), "platform secret").unwrap();
        let ai_service = AiServiceClient::new(address.clone()).unwrap();
        let embedder = EmbedderClient::new(address).unwrap();
        let pass = Pass::new("signed").unwrap();
        let call = CallId::new([7; 16]);
        ends.push([
            platform.sign(&AccountId::new("John")).await.unwrap_err(),
            ai_service.find_starts(&pass, &call, "1. Big task\n").await.unwrap_err(),
            embedder.embed(&EmbedVersion::new("one"), &["Big task"]).await.unwrap_err(),
        ]);
    }

    let refused = [
        Refusal::PassRefused,
        Refusal::NoAnswer,
        Refusal::EmbedderFailed,
    ];
    assert_eq!(ends, [refused; 3]);
    assert_eq!(elsewhere.lines(), [""; 0]);
}

#[tokio::test]
async fn an_answer_larger_than_any_the_service_gives_is_not_held() {
    // Blanks before an answer change nothing of what it says.
    let padded = |blanks: usize| {
        let answer =
            json!({"pass": "signed", "status": "ready", "version": "one", "vectors": [[1.0]]});
        vec![(200, format!("{}{answer}", " ".repeat(blanks)))]
    };

    let (_, address) = Played::serve(padded(PlatformClient::MOST_ANSWER_BYTES)).await;
    let platform = PlatformClient::new(address, "platform secret").unwrap();
    let signed = platform.sign(&AccountId::new("John")).await;

    let (_, address) = Played::serve(padded(EmbedderClient::MOST_ANSWER_BYTES)).await;
    let embedder = EmbedderClient::new(address).unwrap();
    let named = embedder.version().await;
    let placed = embedder.embed(&EmbedVersion::new("one"), &["Big task"]).await;

    assert_eq!(signed, Err(Refusal::ServiceUnavailable));
    assert_eq!(named, Err(Refusal::EmbedderFailed));
    assert_eq!(placed, Err(Refusal::EmbedderFailed));
}
