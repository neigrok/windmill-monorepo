// A Google of the tests' own, served on a local port: it signs in a service account, tells which keys it signs its
// identity tokens with, answers for the purchases and orders a test gives it, and takes acknowledgements. Its keys are
// made anew for each test, so the repository holds none. Never linked into the service.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::rsa::PublicKeyComponents;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub const AUDIENCE: &str = "https://windmill.example/v1/stores/play-store/notifications";
pub const PUSH_ACCOUNT: &str = "push@project.example";
pub const PUSH_SUBSCRIPTION: &str = "projects/project-example/subscriptions/play-store";
pub const SERVICE_ACCOUNT: &str = "reader@project.example";

const PACKAGE: &str = "works.windmill.app";
const MONTHLY: &str = "works.windmill.app.one.monthly";

#[derive(Clone)]
pub struct Google {
    address: String,
    held: Arc<Mutex<Held>>,
}

struct Held {
    signing_key: SigningKey,
    // Keys Google no longer signs with and still names.
    older_keys: Vec<SigningKey>,
    service_account: SigningKey,
    purchases: HashMap<String, Value>,
    orders: HashMap<String, Value>,
    asked: Vec<String>,
    acknowledged: Vec<Value>,
    // What it answers in place of everything the test gave it, by the start of the path asked for.
    refusals: Vec<(String, StatusCode)>,
    // The clock of the test, and what it says once a purchase is answered for.
    answers_at: Option<(Arc<AtomicI64>, i64)>,
}

// ring signs and makes no RSA keys, so another library makes them.
#[derive(Clone)]
struct SigningKey {
    id: String,
    pkcs8: Vec<u8>,
    pair: Arc<RsaKeyPair>,
}

impl SigningKey {
    fn new(id: &str) -> SigningKey {
        let made = KeyPair::generate(KeySize::Rsa2048).expect("an RSA key is made");
        let pkcs8: Pkcs8V1Der = made.as_der().expect("the key has a PKCS#8 form");
        let pair = RsaKeyPair::from_pkcs8(pkcs8.as_ref()).expect("ring reads the key");
        SigningKey {
            id: id.to_owned(),
            pkcs8: pkcs8.as_ref().to_vec(),
            pair: Arc::new(pair),
        }
    }

    // The key file Google Cloud hands out for a service account.
    fn key_file(&self) -> String {
        json!({
            "type": "service_account",
            "client_email": SERVICE_ACCOUNT,
            "private_key_id": self.id,
            "private_key": format!(
                "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
                STANDARD.encode(&self.pkcs8)
            ),
        })
        .to_string()
    }

    fn sign(&self, message: &str) -> Vec<u8> {
        let mut signature = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                message.as_bytes(),
                &mut signature,
            )
            .expect("an RSA key signs a message");
        signature
    }

    fn published(&self) -> Value {
        let public = PublicKeyComponents::<Vec<u8>>::from(self.pair.public());
        json!({
            "kid": self.id,
            "kty": "RSA",
            "alg": "RS256",
            "use": "sig",
            "n": URL_SAFE_NO_PAD.encode(public.n),
            "e": URL_SAFE_NO_PAD.encode(public.e),
        })
    }
}

impl Google {
    pub async fn start() -> Google {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a local port is free");
        let address = listener.local_addr().expect("the port has an address");
        let google = Google {
            address: format!("http://{address}"),
            held: Arc::new(Mutex::new(Held {
                signing_key: SigningKey::new("key-1"),
                older_keys: Vec::new(),
                service_account: SigningKey::new("account-key"),
                purchases: HashMap::new(),
                orders: HashMap::new(),
                asked: Vec::new(),
                acknowledged: Vec::new(),
                refusals: Vec::new(),
                answers_at: None,
            })),
        };
        let router = Router::new()
            .route("/token", post(sign_in))
            .route("/oauth2/v3/certs", get(certs))
            .route(
                "/androidpublisher/v3/applications/{package}/purchases/subscriptionsv2/tokens/{token}",
                get(purchase_read),
            )
            .route(
                "/androidpublisher/v3/applications/{package}/orders/{order}",
                get(order_read),
            )
            .route(
                "/androidpublisher/v3/applications/{package}/purchases/subscriptions/{product}/tokens/{token}",
                post(acknowledged),
            )
            .with_state(google.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        google
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn key_file(&self) -> String {
        self.held().service_account.key_file()
    }

    // Google signs with a new key from now on and names both.
    pub fn change_keys(&self, id: &str) {
        let mut held = self.held();
        let older = std::mem::replace(&mut held.signing_key, SigningKey::new(id));
        held.older_keys.push(older);
    }

    pub fn holds(&self, token: &str, purchase: Value) {
        self.held().purchases.insert(token.to_owned(), purchase);
    }

    pub fn holds_order(&self, order: Value) {
        let id = order["orderId"].as_str().expect("an order has an id");
        self.held().orders.insert(id.to_owned(), order.clone());
    }

    // Whoever asks for a purchase waits for the answer until then.
    pub fn answers_at(&self, clock: &Arc<AtomicI64>, millis: i64) {
        self.held().answers_at = Some((clock.clone(), millis));
    }

    pub fn refuses(&self, path: &str, status: StatusCode) {
        self.held().refusals.push((path.to_owned(), status));
    }

    pub fn refuses_nothing(&self) {
        self.held().refusals.clear();
    }

    // The paths asked for since the last time, in order.
    pub fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.held().asked)
    }

    // Each acknowledgement taken: its token, and what it named.
    pub fn acknowledged(&self) -> Vec<Value> {
        self.held().acknowledged.clone()
    }

    // An identity token as Google brings one with each message, its claims those a test gives.
    pub fn identity_token(&self, claims: &Value) -> String {
        let key = self.held().signing_key.clone();
        self.signed(
            &json!({ "alg": "RS256", "kid": key.id, "typ": "JWT" }),
            claims,
            &key,
        )
    }

    // A token that names a key of Google's and is signed with another.
    pub fn forged_token(&self, claims: &Value) -> String {
        let header = json!({ "alg": "RS256", "kid": self.held().signing_key.id, "typ": "JWT" });
        self.signed(&header, claims, &SigningKey::new("forged"))
    }

    pub fn token_with_header(&self, header: &Value, claims: &Value) -> String {
        let key = self.held().signing_key.clone();
        self.signed(header, claims, &key)
    }

    fn signed(&self, header: &Value, claims: &Value, key: &SigningKey) -> String {
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature = key.sign(&signing_input);
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().expect("no test panics with the lock held")
    }

    fn refusal(&self, path: &str) -> Option<Response> {
        let mut held = self.held();
        held.asked.push(path.to_owned());
        held.refusals
            .iter()
            .find(|(refused, _)| path.starts_with(refused))
            .map(|(_, status)| (*status, "{}").into_response())
    }
}

// A key file of a service account no Google knows.
pub fn key_file() -> String {
    SigningKey::new("account-key").key_file()
}

// The claims of a token Google brings a message of our subscription with, good for an hour.
pub fn claims(now_seconds: u64) -> Value {
    json!({
        "iss": "https://accounts.google.com",
        "aud": AUDIENCE,
        "email": PUSH_ACCOUNT,
        "email_verified": true,
        "iat": now_seconds,
        "exp": now_seconds + 3600,
    })
}

// What Pub/Sub posts, with Google Play's notification inside it.
pub fn message(id: &str, mut notification: Value) -> String {
    notification["version"] = json!("1.0");
    notification["packageName"] = json!(PACKAGE);
    notification["eventTimeMillis"] = json!("1794614400000");
    envelope(id, &notification)
}

pub fn envelope(id: &str, notification: &Value) -> String {
    json!({
        "message": {
            "data": STANDARD.encode(notification.to_string()),
            "messageId": id,
            "publishTime": "2026-11-14T00:00:00Z",
        },
        "subscription": PUSH_SUBSCRIPTION,
    })
    .to_string()
}

pub fn changed(token: &str) -> Value {
    json!({ "subscriptionNotification": { "version": "1.0", "notificationType": 2, "purchaseToken": token } })
}

pub fn given_back(token: &str, order_id: &str) -> Value {
    json!({
        "voidedPurchaseNotification": {
            "purchaseToken": token,
            "orderId": order_id,
            "productType": 1,
            "refundType": 1,
        }
    })
}

// Google's answer for a month of Windmill One that renews: bought at `started`, paid for until `expires` by `order_id`.
pub fn purchase(started: &str, expires: &str, order_id: &str) -> Value {
    json!({
        "kind": "androidpublisher#subscriptionPurchaseV2",
        "startTime": started,
        "regionCode": "US",
        "subscriptionState": "SUBSCRIPTION_STATE_ACTIVE",
        "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
        "latestOrderId": order_id,
        "lineItems": [{
            "productId": MONTHLY,
            "expiryTime": expires,
            "latestSuccessfulOrderId": order_id,
            "autoRenewingPlan": {
                "autoRenewEnabled": true,
                "recurringPrice": { "currencyCode": "USD", "units": "12" },
            },
            "offerDetails": { "basePlanId": "monthly" },
        }],
    })
}

pub fn order(id: &str, token: &str, start: &str, end: &str) -> Value {
    json!({
        "orderId": id,
        "purchaseToken": token,
        "state": "PROCESSED",
        "createTime": start,
        "lastEventTime": start,
        "orderHistory": { "processedEvent": { "eventTime": start } },
        "total": { "currencyCode": "USD", "units": "12" },
        "lineItems": [{
            "productId": MONTHLY,
            "total": { "currencyCode": "USD", "units": "12" },
            "subscriptionDetails": {
                "basePlanId": "monthly",
                "offerPhaseDetails": { "baseDetails": {} },
                "servicePeriodStartTime": start,
                "servicePeriodEndTime": end,
            },
        }],
    })
}

async fn sign_in(State(google): State<Google>) -> Response {
    if let Some(refusal) = google.refusal("/token") {
        return refusal;
    }
    axum::Json(json!({ "access_token": "access", "expires_in": 3599, "token_type": "Bearer" }))
        .into_response()
}

async fn certs(State(google): State<Google>) -> Response {
    if let Some(refusal) = google.refusal("/oauth2/v3/certs") {
        return refusal;
    }
    let held = google.held();
    let keys: Vec<Value> = held
        .older_keys
        .iter()
        .chain([&held.signing_key])
        .map(SigningKey::published)
        .collect();
    (
        [(CACHE_CONTROL, "public, max-age=3600, must-revalidate")],
        axum::Json(json!({ "keys": keys })),
    )
        .into_response()
}

async fn purchase_read(
    State(google): State<Google>,
    Path((_, token)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Some(refusal) = google.refusal(&format!("/purchases/{token}")) {
        return refusal;
    }
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let held = google.held();
    if let Some((clock, millis)) = &held.answers_at {
        clock.store(*millis, Ordering::SeqCst);
    }
    match held.purchases.get(&token) {
        Some(purchase) => axum::Json(purchase.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn order_read(
    State(google): State<Google>,
    Path((_, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Some(refusal) = google.refusal(&format!("/orders/{id}")) {
        return refusal;
    }
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match google.held().orders.get(&id) {
        Some(order) => axum::Json(order.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// As Google does, an acknowledged purchase says so from then on, and no longer says after which one it was bought again.
async fn acknowledged(
    State(google): State<Google>,
    Path((_, _, verb)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(refusal) = google.refusal(&format!("/acknowledge/{verb}")) {
        return refusal;
    }
    if !signed_in(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(token) = verb.strip_suffix(":acknowledge") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut held = google.held();
    let Some(purchase) = held.purchases.get_mut(token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    purchase["acknowledgementState"] = json!("ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED");
    if let Some(fields) = purchase.as_object_mut() {
        fields.remove("outOfAppPurchaseContext");
    }
    let named: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    held.acknowledged
        .push(json!({ "token": token, "named": named }));
    "".into_response()
}

fn signed_in(headers: &HeaderMap) -> bool {
    headers
        .get(AUTHORIZATION)
        .is_some_and(|value| value == "Bearer access")
}
