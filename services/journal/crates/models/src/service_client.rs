use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder, Response, Url};

// One service beside this one. What it is asked holds a person's words, so nobody else is sent them: no redirect is followed, and no proxy of the environment is used.
pub struct ServiceClient {
    client: Client,
    address: Url,
}

impl ServiceClient {
    pub const CONNECT: Duration = Duration::from_secs(5);

    pub fn new(address: Url) -> Result<ServiceClient, reqwest::Error> {
        let client = Client::builder()
            .connect_timeout(ServiceClient::CONNECT)
            .redirect(Policy::none())
            .no_proxy()
            .build()?;

        Ok(ServiceClient { client, address })
    }

    // A path under the service's address, whether that ends in a slash or not. The deadline is for the whole answer.
    pub fn request(&self, method: Method, path: &str, deadline: Duration) -> RequestBuilder {
        let mut url = self.address.clone();
        url.set_path(&format!("{}{path}", url.path().trim_end_matches('/')));

        self.client.request(method, url).timeout(deadline)
    }

    // The answer's body, or none where it breaks off or is larger than any this service gives.
    pub async fn read_body(mut answer: Response, most_bytes: usize) -> Option<Vec<u8>> {
        let mut body = Vec::new();
        while let Some(bytes) = answer.chunk().await.ok()? {
            body.extend_from_slice(&bytes);
            if body.len() > most_bytes {
                return None;
            }
        }

        Some(body)
    }
}
