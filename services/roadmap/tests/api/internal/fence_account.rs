use std::collections::BTreeMap;
use std::sync::Arc;

use reqwest::Method;
use serde_json::{Value, json};
use server::clock::WallClock;

use crate::support::{Platform, Push, Served, roadmap, with_database};

// The platform links John's empty account away: fenced, his push is refused and kept on his phone; released, it lands.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fenced_account_is_refused_its_push_until_the_fence_is_released_and_then_it_lands() {
    with_database("fence_account", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("john-phone", "u-john-doe")])).await;
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, Arc::new(WallClock)).await;
        let fence = async |method: Method| -> (u16, Value) {
            let asked = served.internal(method, "/internal/accounts/u-john-doe/fence");
            let answered = asked.send().await.unwrap();
            let status = answered.status().as_u16();
            let body = answered.text().await.unwrap();
            (status, serde_json::from_str(&body).unwrap_or(Value::Null))
        };
        let refused_push = async || -> (u16, Value) {
            let sent = json!({
                "replica": "rp_00000000000000000000000000000001",
                "account": "u-john-doe",
                "ackThrough": 0,
                "intents": roadmap("t_0000000000000001"),
            });
            let client = reqwest::Client::new();
            let pushed = client
                .post(served.public_url("/roadmap/v1/sync/push"))
                .bearer_auth("john-phone")
                .header("sync-schema", "17")
                .json(&sent)
                .send()
                .await
                .unwrap();
            let status = pushed.status().as_u16();
            let body: Value = pushed.json().await.unwrap();
            (status, json!({"as": body["as"], "error": body["error"]}))
        };

        let put = served.internal(Method::PUT, "/internal/accounts/u-john-doe");
        put.json(&json!({"name": "John Doe", "order": 1})).send().await.unwrap();

        let fenced = fence(Method::POST).await;
        let refused = refused_push().await;
        let released = fence(Method::DELETE).await;
        let released_again = fence(Method::DELETE).await;

        let landed = served
            .push(Push {
                token: "john-phone",
                account: "u-john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents: roadmap("t_0000000000000001"),
            })
            .await;
        let landed: Vec<&str> = landed.iter().map(|result| result["s"].as_str().unwrap()).collect();
        let fenced_again = fence(Method::POST).await;
        served.stop().await.unwrap();

        assert_eq!(fenced, (200, json!({"holds": false})));
        assert_eq!(
            refused,
            (401, json!({"as": null, "error": "unauthenticated"}))
        );
        assert_eq!(
            [released, released_again],
            [(204, Value::Null), (204, Value::Null)]
        );
        assert_eq!(landed, ["ok", "ok"]);
        assert_eq!(fenced_again, (200, json!({"holds": true})));
    })
    .await;
}
