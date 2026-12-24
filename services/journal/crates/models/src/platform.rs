use std::time::Duration;

use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::ports::{Pass, PassSigner};
use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::service_client::ServiceClient;

// The platform's door for a pass. It reads the person's answer about Echoes there, and signs or says why not.
pub struct PlatformClient {
    service: ServiceClient,
    secret: Box<str>,
}

impl PlatformClient {
    pub const PASS_DOOR: &str = "/internal/ai-passes";
    pub const PASS_DEADLINE: Duration = Duration::from_secs(10);
    pub const MOST_ANSWER_BYTES: usize = 64 * 1024;

    pub fn new(address: Url, secret: &str) -> Result<PlatformClient, reqwest::Error> {
        Ok(PlatformClient {
            service: ServiceClient::new(address)?,
            secret: secret.into(),
        })
    }
}

#[derive(Serialize)]
struct PassRequestOut<'a> {
    account: &'a str,
    feature: &'static str,
}

#[derive(Deserialize)]
struct PassIn {
    pass: String,
}

#[derive(Deserialize)]
struct PassRefusalIn {
    code: String,
}

impl PassSigner for PlatformClient {
    async fn sign(&self, account: &AccountId) -> Result<Pass, Refusal> {
        let request = PassRequestOut {
            account: account.as_str(),
            feature: "echoes",
        };
        let asked = self
            .service
            .request(Method::POST, Self::PASS_DOOR, Self::PASS_DEADLINE)
            .bearer_auth(&self.secret)
            .json(&request);

        let answer = asked.send().await.map_err(|_| Refusal::ServiceUnavailable)?;
        let status = answer.status();
        let body = ServiceClient::read_body(answer, Self::MOST_ANSWER_BYTES).await;
        let body = body.ok_or(Refusal::ServiceUnavailable)?;

        if status == StatusCode::OK {
            let signed: PassIn = serde_json::from_slice(&body).map_err(|_| Refusal::PassRefused)?;
            return Pass::new(&signed.pass);
        }

        let code = serde_json::from_slice::<PassRefusalIn>(&body).ok().map(|refused| refused.code);
        let refusal = match (status, code.as_deref()) {
            (StatusCode::CONFLICT, Some("feature_unasked" | "feature_off")) => Refusal::EchoesOff,
            (StatusCode::NOT_FOUND, _) => Refusal::AccountGone,
            (status, _) if status.is_server_error() => Refusal::ServiceUnavailable,
            _ => Refusal::PassRefused,
        };
        tracing::warn!(
            status = status.as_u16(),
            "the platform signed no pass for Echoes"
        );
        Err(refusal)
    }
}
