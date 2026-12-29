use std::time::Duration;

use domain::mail::ForkDescription;
use domain::owed::ProductService;
use domain::owed_call::{CallKind, DoorAnswer, OwedCall, ProductDoors};
use domain::sign_in::ForkSource;
use reqwest::Method;
use serde_json::{Value, json};

use crate::service_client::{ServiceAddress, ServiceClient};

// The three services' internal doors, over HTTP.
pub struct ProductClient {
    services: Vec<(ProductService, ServiceClient)>,
}

impl ProductClient {
    const DESCRIBE_DEADLINE: Duration = Duration::from_secs(2);
    const LONGEST_CODE: usize = 32;

    pub fn new(addresses: Vec<(ProductService, ServiceAddress)>) -> Result<Self, reqwest::Error> {
        let clients = addresses.into_iter().map(|(service, address)| {
            let client = ServiceClient::new(address)?;
            Ok((service, client))
        });
        Ok(Self {
            services: clients.collect::<Result<_, reqwest::Error>>()?,
        })
    }

    fn service(&self, service: ProductService) -> Option<&ServiceClient> {
        self.services.iter().find(|(named, _)| *named == service).map(|(_, client)| client)
    }

    // A code goes to the log, so it is a short word or it is dropped.
    fn code(answer: &Value) -> Option<String> {
        let code = answer["code"].as_str()?;
        let is_word = (1..=Self::LONGEST_CODE).contains(&code.len())
            && code.bytes().all(|letter| letter.is_ascii_lowercase() || letter == b'-');
        is_word.then(|| code.to_owned())
    }
}

impl ProductDoors for ProductClient {
    async fn call(&self, call: &OwedCall) -> DoorAnswer {
        let target = call.target();
        let (method, path): (Method, &[&str]) = match call.kind() {
            CallKind::PutAccount => (Method::PUT, &["accounts", target]),
            CallKind::PutEchoes => (Method::PUT, &["accounts", target, "echoes"]),
            CallKind::EraseAccount => (Method::DELETE, &["accounts", target]),
            CallKind::RevokeCredential => (Method::POST, &["credentials", target, "revoke"]),
            CallKind::PlantSignupFork => (Method::POST, &["signup-forks"]),
        };
        let Some(service) = self.service(call.service()) else {
            return DoorAnswer::Unanswered("unknown-service");
        };
        let request = match call.body() {
            "" => service.request(method, path),
            body => service.request_with(method, path, body.to_owned()),
        };

        let request = request.timeout(call.kind().deadline());
        match ServiceClient::ask(request, ServiceClient::MOST_BYTES).await {
            Ok((status, answer)) => DoorAnswer::Answered {
                status,
                code: Self::code(&answer),
                tree: answer["tree"].as_str().map(str::to_owned),
            },
            Err(fault) => DoorAnswer::Unanswered(fault),
        }
    }

    async fn describe(&self, source: &ForkSource) -> Option<ForkDescription> {
        let asked = json!({"source": source.as_str()}).to_string();
        let path = ["signup-forks", "describe"];
        let roadmap = self.service(ProductService::Roadmap)?;

        let request = roadmap.request_with(Method::POST, &path, asked);
        let request = request.timeout(Self::DESCRIBE_DEADLINE);
        let (status, answer) = ServiceClient::ask(request, ServiceClient::MOST_BYTES).await.ok()?;
        if status != 200 {
            return None;
        }
        Some(ForkDescription {
            title: answer["title"].as_str()?.to_owned(),
            meta: answer["meta"].as_str()?.to_owned(),
        })
    }
}
