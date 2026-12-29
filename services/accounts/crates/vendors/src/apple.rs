use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, RSA_PKCS1_2048_8192_SHA256,
    RsaPublicKeyComponents,
};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use domain::clock::EpochMillis;
use domain::door::{Identity, Provider, Subject};
use domain::secrets::Digest;
use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use url::Url;
use url::form_urlencoded::Serializer;

use crate::oidc::{IdToken, ProviderError};
use crate::seal::Seal;

pub struct AppleConfig {
    pub base_url: Url,
    pub client_id: String,
    // Without it no code is redeemed, and the app's own identity token is the only way in.
    pub key: Option<AppleKey>,
    // Without it Apple's refresh tokens are not kept, so a door that goes ends nothing at Apple.
    pub seal: Option<Seal>,
}

// The key Apple knows the service by, which signs the secret of each call.
pub struct AppleKey {
    team_id: String,
    key_id: String,
    pair: EcdsaKeyPair,
}

impl AppleKey {
    const HEADER: &str = "-----BEGIN PRIVATE KEY-----";
    const FOOTER: &str = "-----END PRIVATE KEY-----";

    // A team and a key are each ten capital letters and digits.
    pub fn is_identifier(text: &str) -> bool {
        text.len() == 10
            && text.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    }

    // The .p8 as Apple gives it, or on one line as an environment file has it. None unless it is a P-256 key.
    pub fn new(team_id: &str, key_id: &str, pem: &str) -> Option<Self> {
        let body = pem.trim().strip_prefix(Self::HEADER)?.strip_suffix(Self::FOOTER)?;
        let encoded: String = body.split_ascii_whitespace().collect();
        let der = BASE64_STANDARD.decode(encoded).ok()?;

        Some(Self {
            team_id: team_id.to_owned(),
            key_id: key_id.to_owned(),
            pair: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der).ok()?,
        })
    }
}

// Sign in with Apple, by a code Apple redeems or by the token an app was given.
pub struct Apple {
    client: Client,
    config: AppleConfig,
}

impl Apple {
    // An app gives a sign-in up after 8 s, and the longest of them asks Apple twice.
    pub const DEADLINE: Duration = Duration::from_secs(3);
    pub const LONGEST_TOKEN: usize = 16_384;
    pub const LONGEST_NONCE: usize = 256;
    const ISSUER: &str = "https://appleid.apple.com";
    const SECRET_SECONDS: i64 = 3600;
    const CLOCK_SLACK_SECONDS: i64 = 60;

    pub fn new(config: AppleConfig) -> Result<Self, reqwest::Error> {
        let client = Client::builder().timeout(Self::DEADLINE).redirect(Policy::none()).build()?;
        Ok(Self { client, config })
    }

    pub fn redeems_codes(&self) -> bool {
        self.config.key.is_some()
    }

    pub fn keeps_tokens(&self) -> bool {
        self.redeems_codes() && self.config.seal.is_some()
    }

    // Whom a code was given for, with Apple's refresh token sealed.
    pub async fn redeem(&self, code: &str, now: EpochMillis) -> Result<Identity, ProviderError> {
        let Some(key) = &self.config.key else {
            return Err(ProviderError::Unproven("client key"));
        };

        let form = Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("client_id", &self.config.client_id)
            .append_pair("client_secret", &self.client_secret(key, now)?)
            .finish();
        let request = self
            .client
            .post(self.address("/auth/token"))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let granted = ProviderError::answered(request).await?;

        let token = granted["id_token"].as_str().and_then(IdToken::parse);
        let identity = self.identity(&token.ok_or(ProviderError::Unread)?)?;
        let refresh_token = granted["refresh_token"].as_str().filter(|token| !token.is_empty());
        Ok(Identity {
            refresh_token: self
                .config
                .seal
                .as_ref()
                .zip(refresh_token)
                .map(|(seal, token)| seal.seal(token)),
            ..identity
        })
    }

    // Whom a token an app sends is of. It proves nothing until Apple's own keys have signed it, for this app and this nonce.
    pub async fn verify(
        &self,
        token: &str,
        nonce: &str,
        now: EpochMillis,
    ) -> Result<Identity, ProviderError> {
        let token = IdToken::parse(token).ok_or(ProviderError::Unproven("shape"))?;
        let keys = ProviderError::answered(self.client.get(self.address("/auth/keys"))).await?;

        Self::check_signature(&token, &keys)?;
        Self::check_times(&token, now)?;
        if token.text("nonce") != Some(Digest::new(nonce).as_str()) {
            return Err(ProviderError::Unproven("nonce"));
        }

        self.identity(&token)
    }

    fn address(&self, path: &str) -> Url {
        let mut address = self.config.base_url.clone();
        address.set_path(path);
        address
    }

    fn client_secret(&self, key: &AppleKey, now: EpochMillis) -> Result<String, ProviderError> {
        let issued = now.get() / 1000;
        let header = json!({"alg": "ES256", "kid": key.key_id});
        let claims = json!({
            "iss": key.team_id,
            "iat": issued,
            "exp": issued + Self::SECRET_SECONDS,
            "aud": Self::ISSUER,
            "sub": self.config.client_id,
        });
        let encoded = |part: &Value| BASE64_URL_SAFE_NO_PAD.encode(part.to_string());
        let signed = format!("{}.{}", encoded(&header), encoded(&claims));

        let signature = key.pair.sign(&SystemRandom::new(), signed.as_bytes());
        let signature = signature.map_err(|_| ProviderError::Unproven("client key"))?;
        Ok(format!(
            "{signed}.{}",
            BASE64_URL_SAFE_NO_PAD.encode(signature)
        ))
    }

    // One of Apple's keys has the token's id, and it alone is asked.
    fn check_signature(token: &IdToken<'_>, keys: &Value) -> Result<(), ProviderError> {
        let unproven = ProviderError::Unproven("signature");
        let is_rs256 = token.header["alg"] == "RS256" && token.header.get("crit").is_none();
        let Some(key_id) = token.header["kid"].as_str().filter(|_| is_rs256) else {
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
                token.signed.as_bytes(),
                &token.signature,
            )
            .map_err(|_| unproven)
    }

    fn check_times(token: &IdToken<'_>, now: EpochMillis) -> Result<(), ProviderError> {
        let now = now.get() / 1000;
        let (Some(issued), Some(expires)) = (token.seconds("iat"), token.seconds("exp")) else {
            return Err(ProviderError::Unproven("time"));
        };

        let is_begun = !token.has("nbf") || token.seconds("nbf").is_some_and(|start| start <= now);
        let is_current =
            issued <= now + Self::CLOCK_SLACK_SECONDS && issued < expires && now < expires;
        if !is_begun || !is_current {
            return Err(ProviderError::Unproven("time"));
        }
        Ok(())
    }

    fn identity(&self, token: &IdToken<'_>) -> Result<Identity, ProviderError> {
        if token.text("aud") != Some(&self.config.client_id) {
            return Err(ProviderError::Unproven("audience"));
        }
        if token.text("iss") != Some(Self::ISSUER) {
            return Err(ProviderError::Unproven("issuer"));
        }

        let subject = token.text("sub").and_then(Subject::parse);
        Ok(Identity {
            provider: Provider::Apple,
            subject: subject.ok_or(ProviderError::Unproven("subject"))?,
            address: token.address()?,
            name: None,
            refresh_token: None,
        })
    }
}
