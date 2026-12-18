use std::collections::BTreeMap;

use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn progress_answers_the_owner_and_a_reader_the_marks_the_apps_parse() {
    with_database("rest_progress", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A")])).await;
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url())).await;
        let pushed = served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents: sailing(),
            })
            .await;
        let client = reqwest::Client::new();
        let url = served.public_url("/v1/trees/t_0000000000000001/progress");

        let owners: Value =
            client.get(&url).header("cookie", "wm_session=s-ann").send().await.unwrap().json().await.unwrap();
        let readers: Value = client.get(&url).send().await.unwrap().json().await.unwrap();

        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let marked_at: i64 = sqlx::query_scalar(
            "select r.ru from sync.rows r join sync.scopes s on s.id = r.scope_id
             where s.key = 'acct:A/overlay/t_0000000000000001' and r.type = 'progress'",
        )
        .fetch_one(&mut tool)
        .await
        .unwrap();
        served.stop().await.unwrap();

        let shown = json!({
            "marks": [{"node": "rig-the-boat", "status": "complete", "at": "1000:5:r_aaaaaaaaaaaa", "markedAt": marked_at}],
            "subtrees": [],
        });
        let results: Vec<&str> = pushed.iter().map(|result| result["s"].as_str().unwrap()).collect();
        assert_eq!(results, ["ok", "ok", "ok"]);
        assert_eq!(owners, shown);
        assert_eq!(readers, shown);
    })
    .await;
}
