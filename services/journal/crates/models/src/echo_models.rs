use std::time::Duration;

use reqwest::{Client, Url};

// The services Echoes asks, behind the ports of `echoes`: the platform for a pass, the AI service for both of its answers, the embedder for vectors.
pub struct EchoModels {
    pub(crate) client: Client,
    pub(crate) platform: Url,
    pub(crate) platform_secret: Box<str>,
    pub(crate) ai_service: Url,
    pub(crate) embedder: Url,
}

impl EchoModels {
    pub const CONNECT: Duration = Duration::from_secs(5);

    pub fn new(
        platform: Url,
        platform_secret: &str,
        ai_service: Url,
        embedder: Url,
    ) -> Result<EchoModels, reqwest::Error> {
        let client = Client::builder().connect_timeout(EchoModels::CONNECT).build()?;

        Ok(EchoModels {
            client,
            platform,
            platform_secret: platform_secret.into(),
            ai_service,
            embedder,
        })
    }

    // A path under a service's own address, whether that ends in a slash or not.
    pub(crate) fn url(base: &Url, path: &str) -> Url {
        let mut url = base.clone();
        url.set_path(&format!("{}{path}", base.path().trim_end_matches('/')));

        url
    }
}
