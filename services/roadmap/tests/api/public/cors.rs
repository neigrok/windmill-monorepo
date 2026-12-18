use reqwest::Method;
use reqwest::header::HeaderMap;

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn every_public_answer_tells_a_listed_origin_alone_what_it_may_read() {
    with_database("cors", async |database_url| {
        let served = Served::new(database_url).await;
        let client = reqwest::Client::new();
        let cors_lines = |headers: &HeaderMap| -> Vec<(String, String)> {
            let lines = headers.iter().filter(|(name, _)| {
                name.as_str().starts_with("access-control-") || name.as_str() == "vary"
            });
            lines
                .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
                .collect()
        };
        let lines = |expected: &[(&str, &str)]| -> Vec<(String, String)> {
            expected.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
        };

        let preflight = client
            .request(Method::OPTIONS, served.public_url("/roadmap/v1/sync/push"))
            .header("origin", "http://localhost:5173")
            .header("access-control-request-method", "POST")
            .send()
            .await
            .unwrap();
        let listed = client
            .get(served.public_url("/roadmap/v1/sync/hello"))
            .header("origin", "https://windmill.works")
            .header("sync-schema", "17")
            .send()
            .await
            .unwrap();
        let unlisted = client
            .get(served.public_url("/roadmap/v1/sync/hello"))
            .header("origin", "https://john-doe.example")
            .header("sync-schema", "17")
            .send()
            .await
            .unwrap();
        served.stop().await.unwrap();

        assert_eq!(preflight.status().as_u16(), 204);
        assert_eq!(
            cors_lines(preflight.headers()),
            lines(&[
                (
                    "access-control-allow-methods",
                    "GET, PUT, PATCH, POST, DELETE, OPTIONS"
                ),
                (
                    "access-control-allow-headers",
                    "content-type, authorization, sync-schema, x-windmill-installation"
                ),
                ("access-control-max-age", "600"),
                ("vary", "Origin"),
                ("access-control-allow-origin", "http://localhost:5173"),
                ("access-control-allow-credentials", "true"),
            ])
        );
        assert_eq!(listed.status().as_u16(), 200);
        assert_eq!(
            cors_lines(listed.headers()),
            lines(&[
                ("vary", "Origin"),
                ("access-control-allow-origin", "https://windmill.works"),
                ("access-control-allow-credentials", "true"),
            ])
        );
        assert_eq!(unlisted.status().as_u16(), 200);
        assert_eq!(cors_lines(unlisted.headers()), lines(&[("vary", "Origin")]));
    })
    .await;
}
