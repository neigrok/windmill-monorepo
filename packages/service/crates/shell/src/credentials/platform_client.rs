use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder};
use service_web::secret::Secret;
use url::Url;

use crate::settings::PlatformConfig;

// The platform's internal doors, as every part of a service asks them. A request holds the platform's secret and may hold a person's token, so nobody else is sent one: no redirect is followed, and no proxy of the environment is used.
pub struct PlatformClient {
    client: Client,
    address: Url,
    secret: Secret,
}

impl PlatformClient {
    pub const ADAPTER: &str = "platform";

    // A request waits no longer for who it is served as: each door reads or writes one row.
    pub const DEADLINE: Duration = Duration::from_secs(2);

    pub fn new(config: &PlatformConfig) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .timeout(Self::DEADLINE)
            .redirect(Policy::none())
            .no_proxy()
            .build()?;

        Ok(Self {
            client,
            address: config.url().clone(),
            secret: config.secret().clone(),
        })
    }

    // The door at this path, each part of it written as one part whatever it holds.
    pub fn request(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let mut url = self.address.clone();
        let Ok(mut parts) = url.path_segments_mut() else {
            unreachable!("a service's url is read as http or https, so it has a path");
        };
        parts.clear().extend(path);
        drop(parts);

        self.client.request(method, url).bearer_auth(self.secret.expose())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use axum::http::Uri;
    use axum::http::header::LOCATION;
    use service_process::environment::Variables;
    use sync_core::id::ReplicaId;
    use sync_server::ports::principal::{SessionId, SessionToken};
    use tokio::net::TcpListener;

    use super::*;
    use crate::credentials::credential::Audience;
    use crate::credentials::platform::PlatformCredentials;
    use crate::credentials::session_replicas::PlatformSessionReplicas;
    use crate::product::Product;

    // CI runs it beside a proxy where nobody listens too, and there no door may be out of reach.
    #[tokio::test]
    async fn a_platform_that_points_elsewhere_has_nothing_sent_there() {
        let sent_elsewhere = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&sent_elsewhere);
        let elsewhere = Router::new().fallback(async move |method: Method, uri: Uri| {
            kept.lock().unwrap().push(format!("{method} {uri}"));
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let location = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, elsewhere).await });

        let garden = Product::new("garden", 9000, 9001);
        let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let mut refusals = Vec::new();
        // The last two have a client send the body again.
        for status in [302, 307, 308] {
            let status = StatusCode::from_u16(status).unwrap();
            let location = location.clone();
            let pointing =
                Router::new().fallback(async move || (status, [(LOCATION, location.clone())]));
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, pointing).await });

            let variables = BTreeMap::from([
                ("GARDEN_PLATFORM_URL".into(), url.into()),
                ("GARDEN_PLATFORM_SECRET".into(), "Big secret".into()),
            ]);
            let config = PlatformConfig::new(garden, &Variables::new(variables)).unwrap();
            let platform = Arc::new(PlatformClient::new(&config).unwrap());
            let credentials = PlatformCredentials::new(Arc::clone(&platform));
            let replicas = PlatformSessionReplicas::new(garden, platform);

            let token = SessionToken::new("john-web");
            let resolved = credentials.resolve_token(&token, Audience::App).await;
            refusals.push(resolved.unwrap_err().to_string());
            let recorded = replicas.record(&SessionId::new("s-john/web"), &replica).await;
            refusals.push(recorded.unwrap_err().to_string());
        }

        assert_eq!(
            refusals,
            [
                "POST /internal/credentials/resolve answered 302",
                "the session did not keep its replica (platform: PUT /internal/sessions/{sid}/replicas/garden answered 302)",
                "POST /internal/credentials/resolve answered 307",
                "the session did not keep its replica (platform: PUT /internal/sessions/{sid}/replicas/garden answered 307)",
                "POST /internal/credentials/resolve answered 308",
                "the session did not keep its replica (platform: PUT /internal/sessions/{sid}/replicas/garden answered 308)",
            ]
        );
        assert_eq!(*sent_elsewhere.lock().unwrap(), [""; 0]);
    }
}
