use std::collections::BTreeMap;

use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Platform, Push, Served, roadmap, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_holds_roadmap_data_from_its_first_roadmap_until_its_erasure() {
    with_database("account_footprint", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("john-phone", "u-john-doe")])).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url())).await;
        let footprint = async || -> Value {
            let asked = served.internal(Method::GET, "/internal/accounts/u-john-doe/footprint");
            asked.send().await.unwrap().json().await.unwrap()
        };

        let unknown = footprint().await;

        let put = served.internal(Method::PUT, "/internal/accounts/u-john-doe");
        put.json(&json!({"name": "John Doe"})).send().await.unwrap();
        let named = footprint().await;

        served
            .push(Push {
                token: "john-phone",
                account: "u-john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents: roadmap("t_0000000000000001"),
            })
            .await;
        let with_a_roadmap = footprint().await;

        served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let erased = footprint().await;
        served.stop().await.unwrap();

        assert_eq!(
            [unknown, named, with_a_roadmap, erased],
            [
                json!({"holds": false}),
                json!({"holds": false}),
                json!({"holds": true}),
                json!({"holds": false}),
            ]
        );
    })
    .await;
}
