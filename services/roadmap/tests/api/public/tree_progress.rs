use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn progress_answers_the_owner_and_a_reader_the_marks_the_apps_parse() {
    with_database("rest_progress", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), clock).await;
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

        served.stop().await.unwrap();

        let shown = json!({
            "marks": [{"node": "rig-the-boat", "status": "complete", "at": "1000:5:r_aaaaaaaaaaaa", "markedAt": 1_800_000_000_000_u64}],
            "subtrees": [],
        });
        let results: Vec<&str> = pushed.iter().map(|result| result["s"].as_str().unwrap()).collect();
        assert_eq!(results, ["ok", "ok", "ok"]);
        assert_eq!(owners, shown);
        assert_eq!(readers, shown);
    })
    .await;
}
