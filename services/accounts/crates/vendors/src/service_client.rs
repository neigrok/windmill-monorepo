use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder};
use serde_json::Value;
use url::Url;

// Where a service of ours listens for us, and the secret it knows us by.
pub struct ServiceAddress {
    pub base_url: Url,
    pub secret: String,
}

// One service's internal doors, over HTTP. A door that gives no whole answer in time is named by a word for what kept it.
pub struct ServiceClient {
    client: Client,
    address: ServiceAddress,
}

impl ServiceClient {
    const CONNECT_DEADLINE: Duration = Duration::from_secs(1);
    // Past this it is no answer of a door.
    pub const MOST_BYTES: usize = 64 * 1024;

    pub fn new(address: ServiceAddress) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .connect_timeout(Self::CONNECT_DEADLINE)
            .redirect(Policy::none())
            .build()?;
        Ok(Self { client, address })
    }

    // Each part of the path is one segment, whatever is in it.
    pub fn request(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let mut url = self.address.base_url.clone();
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.clear().push("internal").extend(path);
        }
        self.client.request(method, url).bearer_auth(&self.address.secret)
    }

    pub fn request_with(&self, method: Method, path: &[&str], body: String) -> RequestBuilder {
        self.request(method, path).header(CONTENT_TYPE, "application/json").body(body)
    }

    // The status with what the body says in JSON, and nothing where it says none.
    pub async fn ask(
        request: RequestBuilder,
        most_bytes: usize,
    ) -> Result<(u16, Value), &'static str> {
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
            if body.len() + part.len() > most_bytes {
                return Err("too-large");
            }
            body.extend_from_slice(&part);
        }

        Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
    }
}
