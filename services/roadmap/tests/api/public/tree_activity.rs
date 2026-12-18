use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn activity_answers_the_events_after_since_as_the_web_parses_them() {
    with_database("rest_activity", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), clock).await;
        let mut intents = sailing();
        intents.push(json!({"n": 4, "scope": "tree/t_0000000000000001", "d": [{"t": "node", "id": "drop-anchor",
            "born": "1000:6:r_aaaaaaaaaaaa", "life": ["alive", "1000:6:r_aaaaaaaaaaaa"],
            "f": {"label": ["Drop anchor", "1000:6:r_aaaaaaaaaaaa"]}}]}));
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents,
            })
            .await;
        let client = reqwest::Client::new();
        let activity = async |query: &str| {
            let url = served.public_url(&format!("/v1/trees/t_0000000000000001/activity{query}"));
            client.get(url).send().await.unwrap().json::<Value>().await.unwrap()
        };

        let whole = activity("?since=0&limit=200").await;
        let after_first = activity("?since=1&limit=1").await;

        served.stop().await.unwrap();

        let sailing = json!({"id": "1", "seq": 1, "at": 1_800_000_000_000_u64, "actor": "", "verb": "added",
            "nodeId": "rig-the-boat", "label": "Rig the boat", "kind": "sky", "summary": "added 3 nodes"});
        let anchor = json!({"id": "2", "seq": 2, "at": 1_800_000_000_000_u64, "actor": "", "verb": "added",
            "nodeId": "drop-anchor", "label": "Drop anchor", "kind": "terracotta", "summary": "added Drop anchor"});
        assert_eq!(whole, json!({"events": [sailing, anchor]}));
        assert_eq!(after_first, json!({"events": [anchor]}));
    })
    .await;
}
