use std::time::Duration;

use domain::account::AccountId;
use domain::period_grant::{GrantAnswer, GrantStep, GrantsDoor, PeriodGrant};
use reqwest::Method;
use serde_json::json;

use crate::service_client::{ServiceAddress, ServiceClient};

// The AI service's door for grants. A grant goes by its period's id, so no store's id reaches that service.
pub struct AiGrants {
    client: ServiceClient,
}

impl AiGrants {
    const DEADLINE: Duration = Duration::from_secs(10);
    // What a paid period funds, by the name of its tier there.
    const PLAN: &str = "one";

    pub fn new(address: ServiceAddress) -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: ServiceClient::new(address)?,
        })
    }
}

impl GrantsDoor for AiGrants {
    async fn bring(&self, step: GrantStep, grant: &PeriodGrant) -> GrantAnswer {
        let period = grant.period().to_string();
        let path = ["v1", "grants", &period];
        let request = match step {
            GrantStep::Fund => {
                let body = json!({
                    "accountId": grant.account().map(AccountId::uuid),
                    "plan": Self::PLAN,
                    "period": {"start": grant.start().get(), "end": grant.end().get()},
                });
                self.client.request_with(Method::PUT, &path, body.to_string())
            }
            GrantStep::Reopen => {
                let path = [path.as_slice(), &["reopen"]].concat();
                self.client.request_with(Method::POST, &path, String::new())
            }
            GrantStep::Close { at } => {
                let path = [path.as_slice(), &["close"]].concat();
                let body = json!({"closedAt": at.get()});
                self.client.request_with(Method::POST, &path, body.to_string())
            }
        };

        let request = request.timeout(Self::DEADLINE);
        let (status, answer) = match ServiceClient::ask(request, ServiceClient::MOST_BYTES).await {
            Ok(answered) => answered,
            Err(fault) => return GrantAnswer::Unanswered(fault.to_owned()),
        };
        match (status, answer["outcome"].as_str()) {
            (200, Some("ok")) => GrantAnswer::Done,
            (200, Some("replay")) => GrantAnswer::Replayed,
            (200, Some("conflict")) => GrantAnswer::Conflict,
            (200, Some("not_found")) => GrantAnswer::NotFound,
            (200, _) => GrantAnswer::Unanswered("malformed".to_owned()),
            (400, _) => GrantAnswer::Refused,
            (status, _) => GrantAnswer::Unanswered(status.to_string()),
        }
    }
}
