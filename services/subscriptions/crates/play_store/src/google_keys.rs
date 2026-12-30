use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::header::CACHE_CONTROL;
use reqwest::redirect::Policy;
use reqwest::{Client, Url};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde::Deserialize;
use tokio::sync::Mutex;

// Google answers its keys in milliseconds; a message that waits longer is sent again.
const REQUEST_BOUND: Duration = Duration::from_secs(3);

// Anybody can name a key Google does not hold, so what a message names asks Google at most this often.
const ASKED_AT_MOST_EVERY: Duration = Duration::from_secs(10);

// How long an answer that states no age is kept. Google states one, of some hours.
const KEPT_UNSTATED: Duration = Duration::from_secs(60 * 60);
const KEPT_AT_MOST: Duration = Duration::from_secs(24 * 60 * 60);

// The public keys Google signs its identity tokens with, kept for as long as Google says they hold.
pub struct GoogleKeys {
    url: Url,
    client: Client,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    keys: HashMap<String, PublicKey>,
    fresh_until: Option<SystemTime>,
    asked_at: Option<SystemTime>,
}

struct PublicKey {
    modulus: Vec<u8>,
    exponent: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFailure {
    // Google holds no key of this name.
    Unknown,
    // The key's signature of the message is another.
    Signature,
    // Google did not say which keys it holds: whether the message is Google's is not known.
    Unreachable,
}

impl GoogleKeys {
    pub fn new(url: Url) -> GoogleKeys {
        let client = Client::builder()
            .timeout(REQUEST_BOUND)
            .redirect(Policy::none())
            .build()
            .expect("the HTTP client for Google starts with the TLS the image carries");
        GoogleKeys {
            url,
            client,
            held: Mutex::new(Held::default()),
        }
    }

    // Whether the key of this name signed the message, by RS256. Google is asked when what is held has aged or does not
    // name the key, since Google brings in a new key before it signs with it.
    pub async fn verify(
        &self,
        key_id: &str,
        message: &[u8],
        signature: &[u8],
        now: SystemTime,
    ) -> Result<(), KeyFailure> {
        let mut held = self.held.lock().await;
        let fresh = held.fresh_until.is_some_and(|until| now < until);
        if !fresh || !held.keys.contains_key(key_id) {
            let asked_lately = held.asked_at.is_some_and(|asked_at| {
                now.duration_since(asked_at)
                    .is_ok_and(|since| since < ASKED_AT_MOST_EVERY)
            });
            match (asked_lately, fresh) {
                (true, true) => return Err(KeyFailure::Unknown),
                (true, false) => return Err(KeyFailure::Unreachable),
                (false, _) => {}
            }
            held.asked_at = Some(now);
            let (keys, kept_for) = self.ask().await.ok_or(KeyFailure::Unreachable)?;
            held.keys = keys;
            held.fresh_until = Some(now + kept_for);
        }

        let key = held.keys.get(key_id).ok_or(KeyFailure::Unknown)?;
        RsaPublicKeyComponents {
            n: &key.modulus,
            e: &key.exponent,
        }
        .verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
        .map_err(|_| KeyFailure::Signature)
    }

    async fn ask(&self) -> Option<(HashMap<String, PublicKey>, Duration)> {
        let response = self.client.get(self.url.clone()).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let kept_for = response
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|header| header.to_str().ok())
            .and_then(|header| {
                header
                    .split(',')
                    .find_map(|directive| directive.trim().strip_prefix("max-age="))
            })
            .and_then(|seconds| seconds.parse().ok())
            .map_or(KEPT_UNSTATED, Duration::from_secs)
            .min(KEPT_AT_MOST);
        let body = response.bytes().await.ok()?;
        let KeySet { keys } = serde_json::from_slice(&body).ok()?;
        let keys = keys
            .into_iter()
            .filter_map(|key| {
                let modulus = URL_SAFE_NO_PAD.decode(key.n?).ok()?;
                let exponent = URL_SAFE_NO_PAD.decode(key.e?).ok()?;
                Some((key.kid, PublicKey { modulus, exponent }))
            })
            .collect();
        Some((keys, kept_for))
    }
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<JsonWebKey>,
}

#[derive(Deserialize)]
struct JsonWebKey {
    kid: String,
    n: Option<String>,
    e: Option<String>,
}
