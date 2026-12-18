use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;

use crate::support::{Platform, Push, Served, sailing, wait_for_listings, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_pages_public_roadmaps_by_forks_and_tells_a_signed_in_reader_what_he_forked() {
    with_database("rest_gallery", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), clock).await;
        let stamp = |counter: u32| format!("2000:{counter}:r_aaaaaaaaaaaa");
        let step = |id: &str, label: &str, counter: u32| {
            json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
                "f": {"label": [label, stamp(counter)]}})
        };
        let mut intents = sailing();
        intents.push(json!({"n": 4, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
            "born": stamp(0), "life": ["alive", stamp(0)]}]}));
        intents.push(json!({"n": 5, "scope": "tree/t_0000000000000002", "d": [
            {"t": "meta", "id": "meta", "f": {"title": ["Learn to cook", stamp(1)], "visibility": ["public", stamp(1)]}},
            step("boil-water", "Boil water", 2),
            step("cut-onions", "Cut onions", 3),
            step("serve", "Serve", 4),
        ]}));
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents,
            })
            .await;
        let client = reqwest::Client::new();
        let forked = client
            .post(served.public_url("/v1/trees/t_0000000000000002/fork"))
            .bearer_auth("s-bob")
            .header("idempotency-key", "fork-cooking-1")
            .json(&json!({"id": "t_00000000000000b1"}))
            .send()
            .await
            .unwrap()
            .status()
            .as_u16();
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        wait_for_listings(&mut tool).await;
        let gallery = async |query: &str, token: Option<&str>| {
            let request = client.get(served.public_url(&format!("/v1/gallery{query}")));
            let request = match token {
                None => request,
                Some(token) => request.header("cookie", format!("wm_session={token}")),
            };
            request.send().await.unwrap().json::<Value>().await.unwrap()
        };

        let first_page = gallery("?limit=1", None).await;
        let second_page = gallery("?limit=1&cursor=1.1800000000000.t_0000000000000002", None).await;
        let forged = gallery("?limit=1&cursor=t_0000000000000002", None).await;
        let bobs = gallery("", Some("s-bob")).await;

        served.stop().await.unwrap();

        let sailing = json!({"id": "t_0000000000000001", "title": "Learn to sail", "total": 3, "done": 1,
            "updatedAt": 1_800_000_000_000_u64, "dominantKind": "sky", "forks": 0, "mine": false, "forked": false});
        let cooking = |forked: bool| {
            json!({"id": "t_0000000000000002", "title": "Learn to cook", "total": 3, "done": 0,
                "updatedAt": 1_800_000_000_000_u64, "dominantKind": "terracotta", "forks": 1, "mine": false,
                "forked": forked})
        };
        assert_eq!(forked, 201);
        assert_eq!(
            first_page,
            json!({"entries": [cooking(false)], "count": 2, "nextCursor": "1.1800000000000.t_0000000000000002"})
        );
        assert_eq!(second_page, json!({"entries": [sailing.clone()], "count": 2}));
        assert_eq!(bobs, json!({"entries": [cooking(true), sailing], "count": 2}));
        assert_eq!(
            forged,
            json!({"code": "bad-cursor",
                "error": "cursor must be a gallery page's nextCursor, sent back as it came; got t_0000000000000002"})
        );
    })
    .await;
}
