use std::collections::BTreeMap;
use std::sync::Arc;

use reqwest::Method;
use serde_json::{Value, json};
use service_shell::clock::WallClock;

use crate::support::{Platform, Push, Served, roadmap, with_database};

// Two links fence John in turn: a late POST or DELETE of the first changes nothing; his push lands after the last release.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fenced_account_is_refused_its_push_until_the_last_links_release_and_then_it_lands() {
    with_database("fence_account", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("john-phone", "u-john-doe")])).await;
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, Arc::new(WallClock)).await;
        let fence = async |method: Method, order: u64| -> (u16, Value) {
            let asked = served.internal(method, "/internal/accounts/u-john-doe/fence");
            let answered = asked.json(&json!({"order": order})).send().await.unwrap();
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

        let fenced = fence(Method::POST, 2).await;
        let late_fence = fence(Method::POST, 1).await;
        let refused = refused_push().await;

        let next_fence = fence(Method::POST, 3).await;
        let late_release = fence(Method::DELETE, 2).await;
        let still_refused = refused_push().await;

        let released = fence(Method::DELETE, 3).await;
        let released_again = fence(Method::DELETE, 3).await;

        let landed = served
            .push(Push {
                token: "john-phone",
                account: "u-john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents: roadmap("t_0000000000000001"),
            })
            .await;
        let landed: Vec<&str> = landed.iter().map(|result| result["s"].as_str().unwrap()).collect();
        let fenced_again = fence(Method::POST, 4).await;
        served.stop().await.unwrap();

        assert_eq!(
            [fenced, next_fence],
            [(200, json!({"holds": false})), (200, json!({"holds": false}))]
        );
        assert_eq!(
            late_fence,
            (
                409,
                json!({
                    "code": "fence-superseded",
                    "error": "the fence of order 1 is not raised: the account's fence was raised or released at order 2 already",
                })
            )
        );
        assert_eq!(
            [refused, still_refused],
            [
                (401, json!({"as": null, "error": "unauthenticated"})),
                (401, json!({"as": null, "error": "unauthenticated"}))
            ]
        );
        assert_eq!(
            [late_release, released, released_again],
            [(204, Value::Null), (204, Value::Null), (204, Value::Null)]
        );
        assert_eq!(landed, ["ok", "ok"]);
        assert_eq!(fenced_again, (200, json!({"holds": true})));
    })
    .await;
}
