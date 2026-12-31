// The Google Play Developer API client against a Google of the test's own: what it asks, as whom, and what it makes of
// each answer.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use domain::AccountId;
use play_store::developer_api::{ApiFailure, DeveloperApi, Hosts, PlayStoreApi, ServiceAccountKey};
use play_store::purchase::PurchaseToken;
use play_store_test_google::{Google, order, purchase};
use reqwest::Url;
use serde_json::json;

fn api(google: &Google, clock: impl Fn() -> SystemTime + Send + Sync + 'static) -> DeveloperApi {
    let address = Url::parse(google.address()).unwrap();
    let key: ServiceAccountKey = google.key_file().parse().unwrap();
    DeveloperApi::new(key, Hosts::at(&address), clock)
}

fn token(text: &str) -> PurchaseToken {
    PurchaseToken::new(text).unwrap()
}

#[tokio::test]
async fn signs_in_once_and_reads_a_purchase_and_its_order() {
    let google = Google::start().await;
    google.holds(
        "purchase-1",
        purchase("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "GPA.1"),
    );
    google.holds_order(order(
        "GPA.1",
        "purchase-1",
        "2026-11-01T00:00:00Z",
        "2026-12-01T00:00:00Z",
    ));
    let api = api(&google, || UNIX_EPOCH);

    let read = api.subscription(&token("purchase-1")).await.unwrap();
    let read_order = api.order("GPA.1").await.unwrap();

    assert_eq!(read.subscription_state, "SUBSCRIPTION_STATE_ACTIVE");
    assert_eq!(read_order.order_id, "GPA.1");
    assert_eq!(
        google.asked(),
        ["/token", "/purchases/purchase-1", "/orders/GPA.1"]
    );
}

#[tokio::test]
async fn acknowledges_a_purchase_and_names_the_account_of_one_bought_again_in_google_play() {
    let google = Google::start().await;
    for bought in ["purchase-1", "purchase-2"] {
        google.holds(
            bought,
            purchase("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "GPA.1"),
        );
    }
    let api = api(&google, || UNIX_EPOCH);
    let account = AccountId::new("0b7e1a52-6c1f-4b7e-9d43-0f2f6c0a1111");

    api.acknowledge(&token("purchase-1"), None).await.unwrap();
    api.acknowledge(&token("purchase-2"), Some(&account))
        .await
        .unwrap();

    assert_eq!(
        google.acknowledged(),
        [
            json!({ "token": "purchase-1", "named": {} }),
            json!({ "token": "purchase-2", "named": {
                "externalAccountIds": {
                    "obfuscatedAccountId": "0b7e1a52-6c1f-4b7e-9d43-0f2f6c0a1111"
                }
            } }),
        ]
    );
}

#[tokio::test]
async fn signs_in_again_before_its_access_ends_and_when_google_takes_it_no_longer() {
    let google = Google::start().await;
    google.holds(
        "purchase-1",
        purchase("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "GPA.1"),
    );
    let now = Arc::new(Mutex::new(UNIX_EPOCH));
    let clock = now.clone();
    let api = api(&google, move || *clock.lock().unwrap());
    let purchase = token("purchase-1");

    api.subscription(&purchase).await.ok().unwrap();
    *now.lock().unwrap() += Duration::from_secs(3538);
    api.subscription(&purchase).await.ok().unwrap();
    *now.lock().unwrap() += Duration::from_secs(1);
    api.subscription(&purchase).await.ok().unwrap();
    google.refuses("/purchases", StatusCode::UNAUTHORIZED);
    let refused = api.subscription(&purchase).await.err();
    google.refuses_nothing();
    api.subscription(&purchase).await.ok().unwrap();

    assert_eq!(refused, Some(ApiFailure::Unauthorized));
    let signed_in_or_read: Vec<bool> = google.asked().iter().map(|path| path == "/token").collect();
    assert_eq!(
        signed_in_or_read,
        [true, false, false, true, false, false, true, false]
    );
}

#[tokio::test]
async fn tells_a_failure_of_the_api_from_one_of_the_purchase() {
    let mut failures = Vec::new();

    for (path, status) in [
        ("/purchases", StatusCode::UNAUTHORIZED),
        ("/purchases", StatusCode::FORBIDDEN),
        ("/purchases", StatusCode::TOO_MANY_REQUESTS),
        ("/purchases", StatusCode::BAD_GATEWAY),
        ("/purchases", StatusCode::NOT_FOUND),
        ("/purchases", StatusCode::GONE),
        ("/purchases", StatusCode::BAD_REQUEST),
        ("/token", StatusCode::BAD_REQUEST),
        ("/token", StatusCode::BAD_GATEWAY),
    ] {
        let google = Google::start().await;
        google.refuses(path, status);
        let failure = api(&google, || UNIX_EPOCH)
            .subscription(&token("purchase-1"))
            .await
            .err()
            .unwrap();
        failures.push((failure.code(), failure.of_the_api()));
    }
    let google = Google::start().await;
    google.holds("purchase-1", json!({ "lineItems": "none" }));
    let malformed = api(&google, || UNIX_EPOCH)
        .subscription(&token("purchase-1"))
        .await
        .err();

    assert_eq!(
        failures,
        [
            ("play_api_unauthorized", true),
            ("play_api_forbidden", true),
            ("play_api_rate_limited", true),
            ("play_api_server_error", true),
            ("play_api_not_found", false),
            ("play_api_gone", false),
            ("play_api_bad_request", false),
            ("play_api_unauthorized", true),
            ("play_api_server_error", true),
        ]
    );
    assert_eq!(malformed, Some(ApiFailure::Malformed));
}

#[tokio::test]
async fn takes_only_a_service_accounts_key_file_and_never_shows_it() {
    let google = Google::start().await;

    let key: ServiceAccountKey = google.key_file().parse().unwrap();

    assert_eq!(format!("{key:?}"), "ServiceAccountKey(redacted)");
    assert_eq!(key, google.key_file().parse().unwrap());
    for wrong in ["", "{}", &google.key_file().replace("PRIVATE", "PUBLIC")] {
        assert!(wrong.parse::<ServiceAccountKey>().is_err());
    }
}
