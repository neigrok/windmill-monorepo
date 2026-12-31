// Who brought a message, and what it is about: each part of the proof is wrong by itself once, and nothing but the
// whole of it lets a message in.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use domain::StoreTransactionId;
use play_store::developer_api::Hosts;
use play_store::purchase::PurchaseToken;
use play_store::push::{
    Message, PushIdentity, PushVerifier, Refusal, Subject, Unproven, UnsupportedSubject,
};
use play_store_test_google::{
    self as google, AUDIENCE, Google, PUSH_ACCOUNT, PUSH_SUBSCRIPTION, changed, claims, envelope,
    given_back, message,
};
use reqwest::Url;
use serde_json::json;

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(now_seconds())
}

fn now_seconds() -> u64 {
    1_794_614_400
}

fn verifier(google: &Google) -> PushVerifier {
    let identity = PushIdentity {
        audience: AUDIENCE.to_owned(),
        service_account: PUSH_ACCOUNT.to_owned(),
        subscription: PUSH_SUBSCRIPTION.to_owned(),
    };
    let address = Url::parse(google.address()).unwrap();
    PushVerifier::new(identity, Hosts::at(&address).keys)
}

fn token(text: &str) -> PurchaseToken {
    PurchaseToken::new(text).unwrap()
}

#[tokio::test]
async fn reads_what_google_brings_as_our_own_service_account() {
    let google = Google::start().await;
    let verifier = verifier(&google);
    let bearer = google.identity_token(&claims(now_seconds()));
    let mut read = Vec::new();

    for notification in [
        changed("purchase-1"),
        given_back("purchase-1", "GPA.1..0"),
        json!({ "testNotification": { "version": "1.0" } }),
        json!({ "oneTimeProductNotification": { "sku": "coins" } }),
        json!({ "voidedPurchaseNotification": {
            "purchaseToken": "coins-1", "orderId": "GPA.2", "productType": 2,
        } }),
        json!({ "somethingNew": {} }),
    ] {
        let body = message("1000", notification);
        read.push(
            verifier
                .verify(Some(&bearer), &body, now())
                .await
                .unwrap()
                .subject,
        );
    }

    assert_eq!(
        read,
        [
            Subject::Purchase {
                token: token("purchase-1")
            },
            Subject::GivenBack {
                token: token("purchase-1"),
                order: StoreTransactionId::new("GPA.1..0"),
            },
            Subject::Test,
            Subject::Unsupported(UnsupportedSubject::OneTimeProduct),
            Subject::Unsupported(UnsupportedSubject::OneTimeProduct),
            Subject::Unsupported(UnsupportedSubject::Unknown),
        ]
    );
    // One reading of Google's keys serves them all.
    assert_eq!(google.asked(), ["/oauth2/v3/certs"]);
}

#[tokio::test]
async fn refuses_a_message_when_any_one_part_of_its_proof_is_wrong() {
    let google = Google::start().await;
    let verifier = verifier(&google);
    let right = claims(now_seconds());
    let but = |field: &str, value| {
        let mut claims = right.clone();
        claims[field] = value;
        google.identity_token(&claims)
    };
    let signed = google.identity_token(&right);
    let (signing_input, signature) = signed.rsplit_once('.').unwrap();
    let (header, _) = signing_input.split_once('.').unwrap();
    let other_claims = but("exp", json!(now_seconds() + 7200));
    let other_claims = other_claims.split('.').nth(1).unwrap();
    let body = message("1000", changed("purchase-1"));
    let mut refusals = Vec::new();

    for (case, bearer) in [
        ("no token", None),
        ("no JWT", Some("opaque".to_owned())),
        ("a fourth part", Some(format!("{signed}.more"))),
        ("no signature", Some(format!("{signing_input}."))),
        (
            "claims the signature is not of",
            Some(format!("{header}.{other_claims}.{signature}")),
        ),
        ("another's signature", Some(google.forged_token(&right))),
        (
            "no algorithm",
            Some(google.token_with_header(&json!({ "alg": "none", "kid": "key-1" }), &right)),
        ),
        (
            "another algorithm",
            Some(google.token_with_header(&json!({ "alg": "RS512", "kid": "key-1" }), &right)),
        ),
        (
            "a key Google does not name",
            Some(google.token_with_header(&json!({ "alg": "RS256", "kid": "key-9" }), &right)),
        ),
        (
            "another issuer",
            Some(but("iss", json!("https://issuer.example"))),
        ),
        (
            "another audience",
            Some(but("aud", json!("https://other.example"))),
        ),
        (
            "another service account",
            Some(but("email", json!("other@project.example"))),
        ),
        (
            "an account not verified",
            Some(but("email_verified", json!(false))),
        ),
        (
            "a token that is over",
            Some(but("exp", json!(now_seconds()))),
        ),
    ] {
        let refused = verifier.verify(bearer.as_deref(), &body, now()).await;
        refusals.push((case, refused));
    }

    let refused = |refusal| Err(Unproven::Refused(refusal));
    assert_eq!(
        refusals,
        [
            ("no token", refused(Refusal::Token)),
            ("no JWT", refused(Refusal::Token)),
            ("a fourth part", refused(Refusal::Token)),
            ("no signature", refused(Refusal::Signature)),
            (
                "claims the signature is not of",
                refused(Refusal::Signature)
            ),
            ("another's signature", refused(Refusal::Signature)),
            ("no algorithm", refused(Refusal::Algorithm)),
            ("another algorithm", refused(Refusal::Algorithm)),
            ("a key Google does not name", refused(Refusal::UnknownKey)),
            ("another issuer", refused(Refusal::Issuer)),
            ("another audience", refused(Refusal::Audience)),
            ("another service account", refused(Refusal::ServiceAccount)),
            ("an account not verified", refused(Refusal::ServiceAccount)),
            ("a token that is over", refused(Refusal::Expired)),
        ]
    );
}

#[tokio::test]
async fn refuses_a_proven_message_that_is_not_our_subscriptions_or_not_our_apps() {
    let google = Google::start().await;
    let verifier = verifier(&google);
    let bearer = google.identity_token(&claims(now_seconds()));
    let mut refusals = Vec::new();

    let ours = message("1000", changed("purchase-1"));
    let of_another_app = envelope(
        "1000",
        &json!({ "packageName": "app.example", "subscriptionNotification": { "purchaseToken": "a" } }),
    );
    for body in [
        "no JSON".to_owned(),
        message("", changed("purchase-1")),
        message(&"1".repeat(129), changed("purchase-1")),
        message("1000", changed("a token with spaces")),
        ours.replace("subscriptions/play-store", "subscriptions/other"),
        of_another_app,
    ] {
        refusals.push(
            verifier
                .verify(Some(&bearer), &body, now())
                .await
                .unwrap_err(),
        );
    }

    assert_eq!(
        refusals,
        [
            Refusal::Body,
            Refusal::Body,
            Refusal::Body,
            Refusal::Body,
            Refusal::Subscription,
            Refusal::Package,
        ]
        .map(Unproven::Refused)
    );
}

#[tokio::test]
async fn takes_a_new_key_of_googles_and_asks_for_keys_no_oftener_than_every_ten_seconds() {
    let google = Google::start().await;
    let verifier = verifier(&google);
    let body = message("1000", changed("purchase-1"));
    let before = google.identity_token(&claims(now_seconds()));
    verifier.verify(Some(&before), &body, now()).await.unwrap();

    google.change_keys("key-2");
    let after = google.identity_token(&claims(now_seconds()));
    let at_once = verifier.verify(Some(&after), &body, now()).await;
    let later = now() + Duration::from_secs(10);
    let ten_seconds_later = verifier.verify(Some(&after), &body, later).await;
    let with_the_older_key = verifier.verify(Some(&before), &body, later).await;

    assert_eq!(at_once, Err(Unproven::Refused(Refusal::UnknownKey)));
    assert!(ten_seconds_later.is_ok());
    assert!(with_the_older_key.is_ok());
    assert_eq!(google.asked(), ["/oauth2/v3/certs", "/oauth2/v3/certs"]);
}

#[tokio::test]
async fn asks_for_a_message_again_while_google_does_not_say_its_keys() {
    let google = Google::start().await;
    let verifier = verifier(&google);
    let body = message("1000", changed("purchase-1"));
    let bearer = google.identity_token(&claims(now_seconds()));
    google.refuses("/oauth2/v3/certs", StatusCode::BAD_GATEWAY);

    let refused = verifier.verify(Some(&bearer), &body, now()).await;
    google.refuses_nothing();
    let too_soon = verifier.verify(Some(&bearer), &body, now()).await;
    let later = now() + Duration::from_secs(10);
    let read = verifier.verify(Some(&bearer), &body, later).await;
    // The keys hold for the hour Google gave them, and are read again after it.
    google.refuses("/oauth2/v3/certs", StatusCode::BAD_GATEWAY);
    let aged = later + Duration::from_secs(3600);
    let fresh_token = google.identity_token(&claims(now_seconds() + 3600));
    let with_aged_keys = verifier.verify(Some(&fresh_token), &body, aged).await;

    assert_eq!(refused, Err(Unproven::KeysUnreachable));
    assert_eq!(too_soon, Err(Unproven::KeysUnreachable));
    assert!(read.is_ok());
    assert_eq!(with_aged_keys, Err(Unproven::KeysUnreachable));
}

#[test]
fn reads_a_kept_message_again_without_its_token_and_names_no_purchase_in_debug() {
    let body = google::message("1000", given_back("purchase-1", "GPA.1..0"));

    let kept = Message::kept(&body).unwrap();

    assert_eq!(
        format!("{kept:?}"),
        "Message { id: \"1000\", subject: GivenBack { token: PurchaseToken(redacted), \
         order: StoreTransactionId(redacted) } }"
    );
}
