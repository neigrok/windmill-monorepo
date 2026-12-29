use std::time::Duration;

use domain::mail::ForkDescription;
use domain::owed::ProductService;
use domain::owed_call::{CallKind, DoorAnswer, OwedCall, ProductDoors};
use domain::sign_in::ForkSource;
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use url::Url;

// Where a product service listens for us, and the secret it knows us by.
pub struct ProductAddress {
    pub service: ProductService,
    pub base_url: Url,
    pub secret: String,
}

// The three services' internal doors, over HTTP.
pub struct ProductClient {
    client: Client,
    addresses: Vec<ProductAddress>,
}

impl ProductClient {
    const CONNECT_DEADLINE: Duration = Duration::from_secs(1);
    const DESCRIBE_DEADLINE: Duration = Duration::from_secs(2);
    // Past this it is no answer of a door.
    const MOST_BYTES: usize = 64 * 1024;
    const LONGEST_CODE: usize = 32;

    pub fn new(addresses: Vec<ProductAddress>) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .connect_timeout(Self::CONNECT_DEADLINE)
            .redirect(Policy::none())
            .build()?;
        Ok(Self { client, addresses })
    }

    // None where no such service is known. An id is one segment whatever is in it.
    fn request(
        &self,
        service: ProductService,
        method: Method,
        path: &[&str],
        body: String,
    ) -> Option<RequestBuilder> {
        let address = self.addresses.iter().find(|address| address.service == service)?;
        let mut url = address.base_url.clone();
        url.path_segments_mut().ok()?.clear().push("internal").extend(path);

        let request = self.client.request(method, url).bearer_auth(&address.secret);
        if body.is_empty() {
            return Some(request);
        }
        Some(request.header(CONTENT_TYPE, "application/json").body(body))
    }

    async fn ask(request: RequestBuilder) -> Result<(u16, Value), &'static str> {
        let fault = |error: reqwest::Error| match error {
            error if error.is_connect() => "unreachable",
            error if error.is_timeout() => "timeout",
            error if error.is_body() || error.is_decode() => "cut",
            _ => "network",
        };

        let mut answer = request.send().await.map_err(fault)?;
        let status = answer.status().as_u16();
        let mut body = Vec::new();
        while let Some(part) = answer.chunk().await.map_err(fault)? {
            if body.len() + part.len() > Self::MOST_BYTES {
                return Err("too-large");
            }
            body.extend_from_slice(&part);
        }

        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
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
        let request = self.request(call.service(), method, path, call.body().to_owned());
        let Some(request) = request else {
            return DoorAnswer::Unanswered("unknown-service");
        };

        match Self::ask(request.timeout(call.kind().deadline())).await {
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
        let request = self.request(ProductService::Roadmap, Method::POST, &path, asked)?;

        let (status, answer) = Self::ask(request.timeout(Self::DESCRIBE_DEADLINE)).await.ok()?;
        if status != 200 {
            return None;
        }
        Some(ForkDescription {
            title: answer["title"].as_str()?.to_owned(),
            meta: answer["meta"].as_str()?.to_owned(),
        })
    }
}
