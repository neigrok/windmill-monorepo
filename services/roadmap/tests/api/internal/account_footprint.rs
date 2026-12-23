use std::collections::BTreeMap;
use std::sync::Arc;

use reqwest::Method;
use serde_json::{Value, json};
use service_shell::clock::WallClock;
use sqlx::{Connection, PgConnection};

use crate::support::{Platform, Push, Served, roadmap, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_holds_roadmap_data_from_its_first_roadmap_or_request_until_its_erasure() {
    with_database("account_footprint", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("john-phone", "u-john-doe")])).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url()), Arc::new(WallClock)).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let footprint = async |account: &str| -> Value {
            let path = format!("/internal/accounts/{account}/footprint");
            let asked = served.internal(Method::GET, &path);
            asked.send().await.unwrap().json().await.unwrap()
        };

        let unknown = footprint("u-john-doe").await;

        let put = served.internal(Method::PUT, "/internal/accounts/u-john-doe");
        put.json(&json!({"name": "John Doe", "order": 1})).send().await.unwrap();
        let named = footprint("u-john-doe").await;

        served
            .push(Push {
                token: "john-phone",
                account: "u-john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents: roadmap("t_0000000000000001"),
            })
            .await;
        let with_a_roadmap = footprint("u-john-doe").await;

        served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let erased = footprint("u-john-doe").await;

        let put = served.internal(Method::PUT, "/internal/accounts/u-jane-doe");
        put.json(&json!({"name": "Jane Doe", "order": 2})).send().await.unwrap();
        sqlx::query(
            "insert into sync.requests (account, request_id, digest, state, started_at, parts, parts_hash)
             values ('u-jane-doe', 'Big request', sha256('null'), 'running', 1000, '[]', sha256('[]'))",
        )
        .execute(&mut tool)
        .await
        .unwrap();
        let with_a_request = footprint("u-jane-doe").await;
        served.stop().await.unwrap();

        assert_eq!(
            [unknown, named, with_a_roadmap, erased, with_a_request],
            [
                json!({"holds": false}),
                json!({"holds": false}),
                json!({"holds": true}),
                json!({"holds": false}),
                json!({"holds": true}),
            ]
        );
    })
    .await;
}
