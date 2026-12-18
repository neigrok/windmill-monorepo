use serde_json::{Value, json};

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_address_past_its_burst_is_refused_while_others_are_served() {
    with_database("rate_limit", async |database_url| {
        let served = Served::new(database_url).await;
        let client = reqwest::Client::new();
        let hello = served.public_url("/roadmap/v1/sync/hello");
        let ask = async |address: Option<&str>| {
            let request = client
                .get(&hello)
                .header("origin", "https://windmill.works")
                .header("sync-schema", "17");
            let request = match address {
                Some(address) => request.header("cf-connecting-ip", address),
                None => request,
            };
            request.send().await.unwrap()
        };

        let mut burst = Vec::new();
        for _ in 0..50 {
            burst.push(ask(Some("192.0.2.1")).await.status().as_u16());
        }
        let mut refused = None;
        for _ in 0..50 {
            let response = ask(Some("192.0.2.1")).await;
            if response.status().as_u16() == 429 {
                refused = Some(response);
                break;
            }
        }
        let refused = refused.expect("the address is refused once its burst is spent");
        let refused_origin =
            refused.headers()["access-control-allow-origin"].to_str().unwrap().to_string();
        let refused_body: Value = refused.json().await.unwrap();
        let others = [
            ask(Some("192.0.2.2")).await.status().as_u16(),
            ask(None).await.status().as_u16(),
        ];
        served.stop().await.unwrap();

        assert_eq!(burst, [200; 50]);
        assert_eq!(refused_origin, "https://windmill.works");
        assert_eq!(
            refused_body,
            json!({"code": "rate_limited", "error": "rate limited"})
        );
        assert_eq!(others, [200, 200]);
    })
    .await;
}
