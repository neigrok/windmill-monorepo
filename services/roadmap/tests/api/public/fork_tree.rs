use std::collections::BTreeMap;

use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_is_planted_once_and_its_resend_from_the_other_app_answers_the_same_copy() {
    with_database("rest_fork", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url())).await;
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents: sailing(),
            })
            .await;
        let client = reqwest::Client::new();
        let url = served.public_url("/v1/trees/t_0000000000000001/fork");
        let answer = async |response: reqwest::Response| {
            let status = response.status().as_u16();
            (status, response.json::<Value>().await.unwrap())
        };

        let from_the_web = client
            .post(&url)
            .header("cookie", "wm_session=s-bob")
            .json(&json!({"requestId": "fork-sailing-1", "id": "t_00000000000000b1", "title": "Bob sails"}))
            .send()
            .await
            .unwrap();
        let from_the_web = answer(from_the_web).await;
        let resent_from_the_iphone = client
            .post(&url)
            .bearer_auth("s-bob")
            .header("idempotency-key", "fork-sailing-1")
            .json(&json!({"id": "t_00000000000000b1", "title": "Bob sails"}))
            .send()
            .await
            .unwrap();
        let resent_from_the_iphone = answer(resent_from_the_iphone).await;

        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let trees: Vec<String> = sqlx::query_scalar("select key from sync.scopes where key like 'tree:%' order by key")
            .fetch_all(&mut tool)
            .await
            .unwrap();
        let forks: Vec<(String, String, String)> = sqlx::query_as("select fork, source, owner from roadmap.forks")
            .fetch_all(&mut tool)
            .await
            .unwrap();
        served.stop().await.unwrap();

        assert_eq!(from_the_web, (201, json!({"data": {"id": "t_00000000000000b1"}})));
        assert_eq!(resent_from_the_iphone, from_the_web);
        assert_eq!(trees, ["tree:t_0000000000000001", "tree:t_00000000000000b1"]);
        assert_eq!(
            forks,
            [("t_00000000000000b1".to_owned(), "t_0000000000000001".to_owned(), "B".to_owned())]
        );
    })
    .await;
}
