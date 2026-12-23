use std::time::Duration;

use echoes::answers::Refusal;
use echoes::ids::AccountId;
use echoes::ports::{Pass, PassSigner};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::echo_models::EchoModels;

// The platform's door for a pass. It reads the person's answer about Echoes there, and signs or says why not.

impl EchoModels {
    pub const PASS_DOOR: &str = "/internal/ai-passes";
    pub const PASS_DEADLINE: Duration = Duration::from_secs(10);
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

impl PassSigner for EchoModels {
    async fn sign(&self, account: &AccountId) -> Result<Pass, Refusal> {
        let request = PassRequestOut {
            account: account.as_str(),
            feature: "echoes",
        };
        let asked = self
            .client
            .post(EchoModels::url(&self.platform, EchoModels::PASS_DOOR))
            .timeout(EchoModels::PASS_DEADLINE)
            .bearer_auth(&self.platform_secret)
            .json(&request);

        let answer = asked.send().await.map_err(|_| Refusal::ServiceUnavailable)?;
        let status = answer.status();
        let body = answer.bytes().await.map_err(|_| Refusal::ServiceUnavailable)?;

        if status == StatusCode::OK {
            return match serde_json::from_slice::<PassIn>(&body) {
                Ok(signed) => Ok(Pass::new(&signed.pass)),
                Err(_) => Err(Refusal::PassRefused),
            };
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
