use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use domain::apple_revoke::{AppleRevoker, RevokeAnswer};
use domain::clock::EpochMillis;
use domain::door::{AppleClient, AppleToken, Identity, Provider, Subject};
use domain::secrets::{Digest, Token};
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use url::Url;
use url::form_urlencoded::Serializer;

use crate::oidc::{IdToken, ProviderError};
use crate::seal::Seal;

pub struct AppleConfig {
    pub base_url: Url,
    // The iPhone app's identifier.
    pub client_id: String,
    // Without it nobody is sent to Apple's page in a browser.
    pub browser: Option<AppleBrowser>,
    // Without it no code is redeemed, and the app's own identity token is the only way in.
    pub key: Option<AppleKey>,
    // Without it Apple's refresh tokens are not kept, so a door that goes ends nothing at Apple.
    pub seal: Option<Seal>,
}

// What Apple's page in a browser goes by, as Apple's portal has it.
pub struct AppleBrowser {
    pub client_id: String,
    // Where Apple's page posts its answer.
    pub redirect_uri: String,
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
    // A revoke is asked by a sweep, where no person waits.
    const REVOKE_DEADLINE: Duration = Duration::from_secs(10);
    pub const LONGEST_NONCE: usize = 256;
    const ISSUER: &str = "https://appleid.apple.com";
    const SECRET_SECONDS: i64 = 3600;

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

    // What Apple's page answers is a code alone, so without a key it would prove nobody.
    pub fn serves_browsers(&self) -> bool {
        self.redeems_codes() && self.config.browser.is_some()
    }

    // Apple's page for one walk. A name and an address are asked for, so Apple posts its answer as a form.
    pub fn page_address(&self, state: &Token, nonce: &Token) -> Option<String> {
        let browser = self.config.browser.as_ref()?;
        let mut page = self.address("/auth/authorize");
        page.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("response_mode", "form_post")
            .append_pair("client_id", &browser.client_id)
            .append_pair("redirect_uri", &browser.redirect_uri)
            .append_pair("scope", "name email")
            .append_pair("state", state.as_str())
            .append_pair("nonce", nonce.as_str());
        Some(page.into())
    }

    // Whom a code of the iPhone's own sheet was given for.
    pub async fn redeem(&self, code: &str, now: EpochMillis) -> Result<Identity, ProviderError> {
        let granted = self.redeem_as(AppleClient::App, code, now).await?;
        let token = granted["id_token"].as_str().and_then(IdToken::parse);
        let token = token.ok_or(ProviderError::Unread)?;

        Ok(Identity {
            refresh_token: self.sealed_token(AppleClient::App, &granted),
            ..self.identity(AppleClient::App, &token)?
        })
    }

    // Whom a code that Apple's page posted was given for, in the walk that this nonce is of.
    pub async fn redeem_answer(
        &self,
        code: &str,
        nonce: &Digest,
        now: EpochMillis,
    ) -> Result<Identity, ProviderError> {
        let granted = self.redeem_as(AppleClient::Browser, code, now).await?;
        let token = granted["id_token"].as_str().and_then(IdToken::parse);
        let token = token.ok_or(ProviderError::Unread)?;

        token.check_times(now)?;
        if token.text("nonce").map(Digest::new).as_ref() != Some(nonce) {
            return Err(ProviderError::Unproven("nonce"));
        }

        Ok(Identity {
            refresh_token: self.sealed_token(AppleClient::Browser, &granted),
            ..self.identity(AppleClient::Browser, &token)?
        })
    }

    async fn redeem_as(
        &self,
        client: AppleClient,
        code: &str,
        now: EpochMillis,
    ) -> Result<Value, ProviderError> {
        let unproven = ProviderError::Unproven("client key");
        let key = self.config.key.as_ref().ok_or(unproven)?;
        let client_id = self.client_id(client).ok_or(unproven)?;
        let client_secret = self.client_secret(key, client_id, now)?;

        let answered_to = match client {
            AppleClient::App => None,
            AppleClient::Browser => self.config.browser.as_ref(),
        };
        let form = Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("client_id", client_id)
            .append_pair("client_secret", &client_secret)
            .extend_pairs(answered_to.map(|browser| ("redirect_uri", &browser.redirect_uri)))
            .finish();
        let request = self
            .client
            .post(self.address("/auth/token"))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        ProviderError::answered(request).await
    }

    fn sealed_token(&self, client: AppleClient, granted: &Value) -> Option<AppleToken> {
        let token = granted["refresh_token"].as_str().filter(|token| !token.is_empty())?;
        let seal = self.config.seal.as_ref()?;
        Some(AppleToken {
            client,
            sealed: seal.seal(token),
        })
    }

    fn client_id(&self, client: AppleClient) -> Option<&str> {
        match client {
            AppleClient::App => Some(&self.config.client_id),
            AppleClient::Browser => {
                self.config.browser.as_ref().map(|browser| browser.client_id.as_str())
            }
        }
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

        token.check_signature(&keys)?;
        token.check_times(now)?;
        if token.text("nonce") != Some(Digest::new(nonce).as_str()) {
            return Err(ProviderError::Unproven("nonce"));
        }

        self.identity(AppleClient::App, &token)
    }

    fn address(&self, path: &str) -> Url {
        let mut address = self.config.base_url.clone();
        address.set_path(path);
        address
    }

    fn client_secret(
        &self,
        key: &AppleKey,
        client_id: &str,
        now: EpochMillis,
    ) -> Result<String, ProviderError> {
        let issued = now.get() / 1000;
        let header = json!({"alg": "ES256", "kid": key.key_id});
        let claims = json!({
            "iss": key.team_id,
            "iat": issued,
            "exp": issued + Self::SECRET_SECONDS,
            "aud": Self::ISSUER,
            "sub": client_id,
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

    fn identity(
        &self,
        client: AppleClient,
        token: &IdToken<'_>,
    ) -> Result<Identity, ProviderError> {
        let audience = token.text("aud");
        if audience.is_none() || audience != self.client_id(client) {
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

impl AppleRevoker for Apple {
    async fn revoke(&self, token: &AppleToken, now: EpochMillis) -> RevokeAnswer {
        let (Some(key), Some(seal)) = (&self.config.key, &self.config.seal) else {
            return RevokeAnswer::Refused("unconfigured");
        };
        let Some(client_id) = self.client_id(token.client) else {
            return RevokeAnswer::Refused("unconfigured");
        };
        let Some(token) = seal.open(&token.sealed) else {
            return RevokeAnswer::Unsealable;
        };
        let Ok(client_secret) = self.client_secret(key, client_id, now) else {
            return RevokeAnswer::Refused("unsigned");
        };

        let form = Serializer::new(String::new())
            .append_pair("client_id", client_id)
            .append_pair("client_secret", &client_secret)
            .append_pair("token", &token)
            .append_pair("token_type_hint", "refresh_token")
            .finish();
        let asked = self
            .client
            .post(self.address("/auth/revoke"))
            .timeout(Self::REVOKE_DEADLINE)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await;

        let Ok(answer) = asked else {
            return RevokeAnswer::Refused("unanswered");
        };
        if answer.status() == StatusCode::OK {
            return RevokeAnswer::Settled;
        }
        match ProviderError::word(answer).await {
            "invalid_grant" => RevokeAnswer::Settled,
            word => RevokeAnswer::Refused(word),
        }
    }
}
