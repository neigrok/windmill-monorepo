use std::error::Error;
use std::fmt;

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use domain::account::Email;
use domain::clock::EpochMillis;
use domain::door::ProviderAddress;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde_json::Value;

// What a provider says of a person: three segments of base64url, the claims in the middle one.
pub struct IdToken<'t> {
    pub header: Value,
    pub signature: Vec<u8>,
    // What the signature is over.
    pub signed: &'t str,
    claims: Value,
}

impl<'t> IdToken<'t> {
    pub const MOST_BYTES: usize = 16_384;
    const CLOCK_SLACK_SECONDS: i64 = 60;

    pub fn parse(token: &'t str) -> Option<Self> {
        let (signed, signature) = token.rsplit_once('.')?;
        let (header, claims) = signed.split_once('.')?;

        Some(Self {
            header: Self::parsed_segment(header)?,
            signature: BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?,
            signed,
            claims: Self::parsed_segment(claims)?,
        })
    }

    fn parsed_segment(segment: &str) -> Option<Value> {
        let bytes = BASE64_URL_SAFE_NO_PAD.decode(segment).ok()?;
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        value.is_object().then_some(value)
    }

    pub fn has(&self, claim: &str) -> bool {
        self.claims.get(claim).is_some()
    }

    pub fn text(&self, claim: &str) -> Option<&str> {
        self.claims.get(claim)?.as_str()
    }

    pub fn seconds(&self, claim: &str) -> Option<i64> {
        self.claims.get(claim)?.as_i64()
    }

    // A provider writes true as itself or as a word.
    pub fn is_true(&self, claim: &str) -> bool {
        match self.claims.get(claim) {
            Some(Value::Bool(value)) => *value,
            Some(Value::String(word)) => word == "true",
            Some(Value::Null | Value::Number(_) | Value::Array(_) | Value::Object(_)) | None => {
                false
            }
        }
    }

    // One of the provider's published keys has the token's id, and it alone is asked.
    pub fn check_signature(&self, keys: &Value) -> Result<(), ProviderError> {
        let unproven = ProviderError::Unproven("signature");
        let is_rs256 = self.header["alg"] == "RS256" && self.header.get("crit").is_none();
        let Some(key_id) = self.header["kid"].as_str().filter(|_| is_rs256) else {
            return Err(unproven);
        };

        let listed = keys["keys"].as_array().ok_or(ProviderError::Unread)?;
        let mut named = listed.iter().filter(|key| key["kid"] == key_id);
        let (Some(key), None) = (named.next(), named.next()) else {
            return Err(unproven);
        };
        if key["kty"] != "RSA" || key["alg"] != "RS256" || key["use"] != "sig" {
            return Err(unproven);
        }

        let part = |name: &str| {
            let encoded = key[name].as_str()?;
            BASE64_URL_SAFE_NO_PAD.decode(encoded).ok()
        };
        let (Some(n), Some(e)) = (part("n"), part("e")) else {
            return Err(ProviderError::Unread);
        };
        RsaPublicKeyComponents { n, e }
            .verify(
                &RSA_PKCS1_2048_8192_SHA256,
                self.signed.as_bytes(),
                &self.signature,
            )
            .map_err(|_| unproven)
    }

    pub fn check_times(&self, now: EpochMillis) -> Result<(), ProviderError> {
        let now = now.get() / 1000;
        let (Some(issued), Some(expires)) = (self.seconds("iat"), self.seconds("exp")) else {
            return Err(ProviderError::Unproven("time"));
        };

        let is_begun = !self.has("nbf") || self.seconds("nbf").is_some_and(|start| start <= now);
        let is_current =
            issued <= now + Self::CLOCK_SLACK_SECONDS && issued < expires && now < expires;
        if !is_begun || !is_current {
            return Err(ProviderError::Unproven("time"));
        }
        Ok(())
    }

    // None where no address is named. One the provider has not verified refuses the token.
    pub fn address(&self) -> Result<Option<ProviderAddress>, ProviderError> {
        if !self.has("email") {
            return Ok(None);
        }

        let email = self.text("email").and_then(Email::parse);
        let email = email.filter(|_| self.is_true("email_verified"));
        let email = email.ok_or(ProviderError::Unproven("address"))?;
        Ok(Some(ProviderAddress::new(
            email,
            self.is_true("is_private_email"),
        )))
    }
}

// Why a provider's answer proves nobody. None of what was sent or answered is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderError {
    Unanswered,
    Refused { status: u16, word: &'static str },
    Unread,
    // The token is not what the provider signs for this app and this sign-in, by the first thing that is wrong.
    Unproven(&'static str),
}

impl ProviderError {
    // The words OAuth has for a refusal. Any other is not repeated.
    const WORDS: [&str; 6] = [
        "invalid_request",
        "invalid_client",
        "invalid_grant",
        "unauthorized_client",
        "unsupported_grant_type",
        "invalid_scope",
    ];

    pub async fn answered(request: RequestBuilder) -> Result<Value, Self> {
        let answer = request.send().await.map_err(|_| Self::Unanswered)?;
        let status = answer.status();
        if status == StatusCode::OK {
            return answer.json().await.map_err(|_| Self::Unread);
        }

        Err(Self::Refused {
            status: status.as_u16(),
            word: Self::word(answer).await,
        })
    }

    pub async fn word(answer: Response) -> &'static str {
        let body: Value = answer.json().await.unwrap_or_default();
        let named = body.get("error").and_then(Value::as_str);
        let word = Self::WORDS.into_iter().find(|word| named == Some(*word));
        word.unwrap_or("no word")
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unanswered => formatter.write_str("the provider did not answer"),
            Self::Refused { status, word } => {
                write!(formatter, "the provider answered {status}, {word}")
            }
            Self::Unread => formatter.write_str("the provider's answer is not one"),
            Self::Unproven(part) => write!(formatter, "the identity token's {part} does not hold"),
        }
    }
}

impl Error for ProviderError {}
