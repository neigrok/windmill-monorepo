use std::time::Duration;

use domain::account::DisplayName;
use domain::clock::EpochMillis;
use domain::door::{Identity, Provider, Subject};
use domain::secrets::Digest;
use reqwest::Client;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use url::Url;
use url::form_urlencoded::Serializer;

use crate::oidc::{IdToken, ProviderError};

pub struct GoogleConfig {
    pub base_url: Url,
    // Where Google publishes the keys it signs statements by.
    pub keys_url: Url,
    pub client_id: String,
    pub client_secret: String,
    // Where Google sends a person back to, as its console has it.
    pub redirect_uri: String,
}

// Whom a statement is of, and the word of ours that Google signed into it.
pub struct VerifiedStatement {
    pub identity: Identity,
    pub nonce: Digest,
}

// Sign in with Google, by the code a browser brings back or by the statement a phone was given.
pub struct Google {
    client: Client,
    config: GoogleConfig,
}

impl Google {
    pub const DEADLINE: Duration = Duration::from_secs(10);
    const CONSENT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
    const ISSUERS: [&str; 2] = ["accounts.google.com", "https://accounts.google.com"];

    pub fn new(config: GoogleConfig) -> Result<Self, reqwest::Error> {
        let client = Client::builder().timeout(Self::DEADLINE).redirect(Policy::none()).build()?;
        Ok(Self { client, config })
    }

    // Google brings `state` back, and it must be the one this browser was given.
    pub fn consent_address(&self, state: &str) -> String {
        let query = Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.config.client_id)
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .append_pair("scope", "openid email profile")
            .append_pair("state", state)
            .append_pair("prompt", "select_account")
            .finish();

        format!("{}?{query}", Self::CONSENT)
    }

    pub async fn redeem(&self, code: &str) -> Result<Identity, ProviderError> {
        let mut address = self.config.base_url.clone();
        address.set_path("/token");
        let form = Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("client_id", &self.config.client_id)
            .append_pair("client_secret", &self.config.client_secret)
            .append_pair("redirect_uri", &self.config.redirect_uri)
            .finish();
        let request = self
            .client
            .post(address)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let granted = ProviderError::answered(request).await?;

        // The signature is not read: the token came from Google itself, over TLS, in answer to this service's secret.
        let token = granted["id_token"].as_str().and_then(IdToken::parse);
        self.identity(&token.ok_or(ProviderError::Unread)?)
    }

    // A phone's statement proves nothing until Google's own keys have signed it. Its nonce is for the caller to take.
    pub async fn verify(
        &self,
        token: &str,
        now: EpochMillis,
    ) -> Result<VerifiedStatement, ProviderError> {
        let token = IdToken::parse(token).ok_or(ProviderError::Unproven("shape"))?;
        let mut address = self.config.keys_url.clone();
        address.set_path("/oauth2/v3/certs");
        let keys = ProviderError::answered(self.client.get(address)).await?;

        token.check_signature(&keys)?;
        token.check_times(now)?;
        let nonce = token.text("nonce").ok_or(ProviderError::Unproven("nonce"))?;

        Ok(VerifiedStatement {
            identity: self.identity(&token)?,
            nonce: Digest::new(nonce),
        })
    }

    fn identity(&self, token: &IdToken<'_>) -> Result<Identity, ProviderError> {
        if token.text("aud") != Some(&self.config.client_id) {
            return Err(ProviderError::Unproven("audience"));
        }
        if !Self::ISSUERS.into_iter().any(|issuer| token.text("iss") == Some(issuer)) {
            return Err(ProviderError::Unproven("issuer"));
        }

        let subject = token.text("sub").and_then(Subject::parse);
        let address = token.address()?.ok_or(ProviderError::Unproven("address"))?;
        Ok(Identity {
            provider: Provider::Google,
            subject: subject.ok_or(ProviderError::Unproven("subject"))?,
            address: Some(address),
            name: token.text("name").and_then(DisplayName::parse),
            refresh_token: None,
        })
    }
}
