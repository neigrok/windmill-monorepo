use std::fmt;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use domain::AccountId;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::sync::Mutex;

use crate::purchase::{
    Order, PurchaseToken, SubscriptionPurchase, WINDMILL_ONE_MONTHLY, WINDMILL_PACKAGE,
};

const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";

// How long the token we sign in with holds: Google takes an hour at most.
const ASSERTION_LIFETIME: Duration = Duration::from_secs(5 * 60);

// An access token this near its end is asked for anew, so none ends on its way.
const ACCESS_TOKEN_MARGIN: Duration = Duration::from_secs(60);

// One request, connecting included, ends within this.
const REQUEST_BOUND: Duration = Duration::from_secs(3);

pub type ApiFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiFailure>> + Send + 'a>>;

// What the service asks of the Google Play Developer API (§8a): `DeveloperApi` talks to Google over HTTPS, and tests hand
// doors a Google of their own behind `Arc<dyn PlayStoreApi>`.
pub trait PlayStoreApi: Send + Sync {
    fn subscription<'a>(&'a self, token: &'a PurchaseToken) -> ApiFuture<'a, SubscriptionPurchase>;

    fn order<'a>(&'a self, order_id: &'a str) -> ApiFuture<'a, Order>;

    // `bought_again_by` names the account of a plan bought again in Google Play itself, where the app could name none;
    // Google takes a name for no other purchase.
    fn acknowledge<'a>(
        &'a self,
        token: &'a PurchaseToken,
        bought_again_by: Option<&'a AccountId>,
    ) -> ApiFuture<'a, ()>;
}

// The Google Play Developer API, called as a service account of ours, which the app's developer account lets in.
pub struct DeveloperApi {
    key: ServiceAccountKey,
    hosts: Hosts,
    client: Client,
    clock: Box<dyn Fn() -> SystemTime + Send + Sync>,
    access: Mutex<Option<AccessToken>>,
}

struct AccessToken {
    text: String,
    holds_until: SystemTime,
}

// The key file Google Cloud hands out for a service account, as the JSON it is. Neither Debug nor any error repeats it.
#[derive(Clone)]
pub struct ServiceAccountKey {
    client_email: String,
    key_id: String,
    private_key: Arc<RsaKeyPair>,
}

// Where Google answers: its own three hosts, or one address a test's own Google serves all of them at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosts {
    pub publisher: Url,
    pub sign_in: Url,
    pub keys: Url,
}

// How a call failed, as a code a log line may carry: Google's own words are never read, since they may repeat the token
// they are about. Every code of this crate begins with `play_`, so that no Issue gathers it with one of the App Store's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiFailure {
    // No answer within REQUEST_BOUND: nothing listened, the connection broke or Google stalled.
    Unreachable,
    // Google does not take our key, or the access it gave for it.
    Unauthorized,
    // 403: the app's developer account does not let our service account in, as after the app moved to another one.
    Forbidden,
    // 429.
    RateLimited,
    // A 5xx.
    ServerError,
    // 404: the app has no such purchase or order.
    NotFound,
    // 410: the purchase ended more than 60 days ago, and Google tells no more of it.
    Gone,
    // Any other answer that is not a success: Google took the request as invalid.
    BadRequest,
    // A success whose body is not the shape Google documents.
    Malformed,
}

impl ApiFailure {
    pub fn code(self) -> &'static str {
        match self {
            ApiFailure::Unreachable => "play_api_unreachable",
            ApiFailure::Unauthorized => "play_api_unauthorized",
            ApiFailure::Forbidden => "play_api_forbidden",
            ApiFailure::RateLimited => "play_api_rate_limited",
            ApiFailure::ServerError => "play_api_server_error",
            ApiFailure::NotFound => "play_api_not_found",
            ApiFailure::Gone => "play_api_gone",
            ApiFailure::BadRequest => "play_api_bad_request",
            ApiFailure::Malformed => "play_api_malformed",
        }
    }

    // Whether any request would fail the same way now, whatever it asks: the API or our way into it is at fault, not
    // the purchase.
    pub fn of_the_api(self) -> bool {
        match self {
            ApiFailure::Unreachable
            | ApiFailure::Unauthorized
            | ApiFailure::Forbidden
            | ApiFailure::RateLimited
            | ApiFailure::ServerError => true,
            ApiFailure::NotFound
            | ApiFailure::Gone
            | ApiFailure::BadRequest
            | ApiFailure::Malformed => false,
        }
    }
}

impl fmt::Display for ApiFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ApiFailure {}

impl DeveloperApi {
    pub fn new(
        key: ServiceAccountKey,
        hosts: Hosts,
        clock: impl Fn() -> SystemTime + Send + Sync + 'static,
    ) -> DeveloperApi {
        let client = Client::builder()
            .timeout(REQUEST_BOUND)
            .redirect(Policy::none())
            .build()
            .expect("the HTTP client for Google starts with the TLS the image carries");
        DeveloperApi {
            key,
            hosts,
            client,
            clock: Box::new(clock),
            access: Mutex::new(None),
        }
    }

    fn url(&self, resource: &[&str]) -> Url {
        let mut url = self.hosts.publisher.clone();
        url.path_segments_mut()
            .expect("an http or https URL takes path segments")
            .pop_if_empty()
            .extend(["androidpublisher", "v3", "applications", WINDMILL_PACKAGE])
            .extend(resource);
        url
    }

    async fn read<T: DeserializeOwned>(&self, resource: &[&str]) -> Result<T, ApiFailure> {
        let body = self.send(self.client.get(self.url(resource))).await?;
        serde_json::from_slice(&body).map_err(|_| ApiFailure::Malformed)
    }

    // One request with the access Google gave our key. An access Google takes no longer is forgotten, so the next request
    // signs in again.
    async fn send(&self, request: RequestBuilder) -> Result<Vec<u8>, ApiFailure> {
        let access_token = self.access_token().await?;
        let answered = answer(request.bearer_auth(access_token)).await;
        if answered == Err(ApiFailure::Unauthorized) {
            *self.access.lock().await = None;
        }
        answered
    }

    // The access token in hand, or a new one for a token signed with our key, as Google's "Using OAuth 2.0 for Server to
    // Server Applications" describes it. Requests that need a new one at once wait for one sign-in.
    async fn access_token(&self) -> Result<String, ApiFailure> {
        let now = (self.clock)();
        let mut access = self.access.lock().await;
        if let Some(held) = access.as_ref()
            && now < held.holds_until
        {
            return Ok(held.text.clone());
        }

        let form = format!(
            "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}",
            self.assertion(now)
        );
        let request = self
            .client
            .post(self.hosts.sign_in.clone())
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let body = answer(request).await.map_err(|failure| match failure {
            // Google answers 400 for a key it no longer holds or a service account that is gone.
            ApiFailure::BadRequest | ApiFailure::NotFound | ApiFailure::Gone => {
                ApiFailure::Unauthorized
            }
            ApiFailure::Unreachable
            | ApiFailure::Unauthorized
            | ApiFailure::Forbidden
            | ApiFailure::RateLimited
            | ApiFailure::ServerError
            | ApiFailure::Malformed => failure,
        })?;
        let SignInResponse {
            access_token,
            expires_in,
        } = serde_json::from_slice(&body).map_err(|_| ApiFailure::ServerError)?;
        *access = Some(AccessToken {
            text: access_token.clone(),
            holds_until: now + Duration::from_secs(expires_in).saturating_sub(ACCESS_TOKEN_MARGIN),
        });
        Ok(access_token)
    }

    fn assertion(&self, now: SystemTime) -> String {
        let issued_at = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let header = json!({ "alg": "RS256", "kid": self.key.key_id, "typ": "JWT" });
        let claims = json!({
            "iss": self.key.client_email,
            "scope": SCOPE,
            "aud": Hosts::google().sign_in.as_str(),
            "iat": issued_at,
            "exp": issued_at + ASSERTION_LIFETIME.as_secs(),
        });
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut signature = vec![0; self.key.private_key.public().modulus_len()];
        self.key
            .private_key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signing_input.as_bytes(),
                &mut signature,
            )
            .expect("an RSA key signs any message into its own length");
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }
}

async fn answer(request: RequestBuilder) -> Result<Vec<u8>, ApiFailure> {
    let response = request.send().await.map_err(|_| ApiFailure::Unreachable)?;
    let status = response.status();
    let body = response
        .bytes()
        .await
        .map_err(|_| ApiFailure::Unreachable)?;
    match status {
        _ if status.is_success() => Ok(body.to_vec()),
        StatusCode::UNAUTHORIZED => Err(ApiFailure::Unauthorized),
        StatusCode::FORBIDDEN => Err(ApiFailure::Forbidden),
        StatusCode::NOT_FOUND => Err(ApiFailure::NotFound),
        StatusCode::GONE => Err(ApiFailure::Gone),
        StatusCode::TOO_MANY_REQUESTS => Err(ApiFailure::RateLimited),
        _ if status.is_server_error() => Err(ApiFailure::ServerError),
        _ => Err(ApiFailure::BadRequest),
    }
}

impl PlayStoreApi for DeveloperApi {
    fn subscription<'a>(&'a self, token: &'a PurchaseToken) -> ApiFuture<'a, SubscriptionPurchase> {
        Box::pin(async move {
            self.read(&["purchases", "subscriptionsv2", "tokens", token.expose()])
                .await
        })
    }

    fn order<'a>(&'a self, order_id: &'a str) -> ApiFuture<'a, Order> {
        Box::pin(async move { self.read(&["orders", order_id]).await })
    }

    fn acknowledge<'a>(
        &'a self,
        token: &'a PurchaseToken,
        bought_again_by: Option<&'a AccountId>,
    ) -> ApiFuture<'a, ()> {
        Box::pin(async move {
            let resource = format!("{}:acknowledge", token.expose());
            let url = self.url(&[
                "purchases",
                "subscriptions",
                WINDMILL_ONE_MONTHLY,
                "tokens",
                &resource,
            ]);
            let body = match bought_again_by {
                Some(account_id) => json!({
                    "externalAccountIds": { "obfuscatedAccountId": account_id.as_str() }
                }),
                None => json!({}),
            };
            let request = self
                .client
                .post(url)
                .header(CONTENT_TYPE, "application/json")
                .body(body.to_string());
            self.send(request).await.map(|_| ())
        })
    }
}

impl Hosts {
    pub fn google() -> Hosts {
        let url = |text| Url::parse(text).expect("Google's own addresses are URLs");
        Hosts {
            publisher: url("https://androidpublisher.googleapis.com"),
            sign_in: url("https://oauth2.googleapis.com/token"),
            keys: url("https://www.googleapis.com/oauth2/v3/certs"),
        }
    }

    // A test's own Google, which serves each at its path under one address.
    pub fn at(address: &Url) -> Hosts {
        let path = |segments: &[&str]| {
            let mut url = address.clone();
            url.path_segments_mut()
                .expect("an http or https URL takes path segments")
                .pop_if_empty()
                .extend(segments);
            url
        };
        Hosts {
            publisher: address.clone(),
            sign_in: path(&["token"]),
            keys: path(&["oauth2", "v3", "certs"]),
        }
    }
}

impl FromStr for ServiceAccountKey {
    type Err = InvalidKey;

    fn from_str(json: &str) -> Result<ServiceAccountKey, InvalidKey> {
        let KeyFile {
            client_email,
            private_key_id,
            private_key,
        } = serde_json::from_str(json).map_err(|_| InvalidKey)?;
        let body = private_key
            .trim()
            .strip_prefix("-----BEGIN PRIVATE KEY-----")
            .and_then(|rest| rest.strip_suffix("-----END PRIVATE KEY-----"))
            .ok_or(InvalidKey)?;
        let encoded: String = body
            .chars()
            .filter(|character| !character.is_ascii_whitespace())
            .collect();
        let pkcs8 = STANDARD.decode(encoded).map_err(|_| InvalidKey)?;
        let private_key = RsaKeyPair::from_pkcs8(&pkcs8).map_err(|_| InvalidKey)?;
        Ok(ServiceAccountKey {
            client_email,
            key_id: private_key_id,
            private_key: Arc::new(private_key),
        })
    }
}

// Two keys are one when their public halves are.
impl PartialEq for ServiceAccountKey {
    fn eq(&self, other: &ServiceAccountKey) -> bool {
        self.client_email == other.client_email
            && self.key_id == other.key_id
            && self.private_key.public().as_ref() == other.private_key.public().as_ref()
    }
}

impl fmt::Debug for ServiceAccountKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ServiceAccountKey(redacted)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidKey;

impl fmt::Display for InvalidKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the key is no key file of a Google service account")
    }
}

impl std::error::Error for InvalidKey {}

#[derive(Deserialize)]
struct KeyFile {
    client_email: String,
    private_key_id: String,
    private_key: String,
}

#[derive(Deserialize)]
struct SignInResponse {
    access_token: String,
    expires_in: u64,
}
