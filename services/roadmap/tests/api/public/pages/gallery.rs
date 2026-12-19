use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;

use crate::support::{Platform, Push, Served, sailing, wait_for_listings, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_page_walls_the_public_roadmaps_by_forks_each_card_over_the_site_s_card() {
    with_database("page_gallery", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, clock).await;
        let client = reqwest::Client::new();

        let empty = client.get(served.public_url("/gallery")).send().await.unwrap().text().await.unwrap();

        let stamp = |counter: u32| format!("2000:{counter}:r_aaaaaaaaaaaa");
        let step = |id: &str, label: &str, counter: u32| {
            json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
                "f": {"label": [label, stamp(counter)]}})
        };
        let mut anns = sailing();
        anns.push(json!({"n": 4, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
            "born": stamp(0), "life": ["alive", stamp(0)]}]}));
        anns.push(json!({"n": 5, "scope": "tree/t_0000000000000002", "d": [
            {"t": "meta", "id": "meta",
                "f": {"title": ["Big <plan> & \"John's\" steps", stamp(1)], "visibility": ["public", stamp(1)]}},
            step("boil-water", "Boil water", 2),
            step("cut-onions", "Cut onions", 3),
            step("serve", "Serve", 4),
        ]}));
        let ann = Push {
            token: "s-ann",
            account: "A",
            replica: "rp_00000000000000000000000000000001",
            intents: anns,
        };
        served.push(ann).await;

        let forked = client
            .post(served.public_url("/v1/trees/t_0000000000000002/fork"))
            .bearer_auth("s-bob")
            .header("idempotency-key", "fork-plan-1")
            .json(&json!({"id": "t_00000000000000b1", "title": "Bob's copy"}))
            .send()
            .await
            .unwrap();
        let published = json!({"n": 1, "scope": "tree/t_00000000000000b1", "d": [{"t": "meta", "id": "meta",
            "f": {"visibility": ["public", "1800000000001:0:r_bbbbbbbbbbbb"]}}]});
        let bob = Push {
            token: "s-bob",
            account: "B",
            replica: "rp_00000000000000000000000000000002",
            intents: vec![published],
        };
        served.push(bob).await;

        let mut tool = PgConnection::connect(database_url).await.unwrap();
        wait_for_listings(&mut tool).await;
        let walled = client.get(served.public_url("/gallery")).send().await.unwrap();
        let headers = walled.headers();
        let answered = (
            walled.status().as_u16(),
            headers["content-type"].to_str().unwrap().to_owned(),
            headers["cache-control"].to_str().unwrap().to_owned(),
        );
        let walled = walled.text().await.unwrap();

        served.stop().await.unwrap();

        let shell = std::fs::read_to_string(format!("{}/gallery.html", Served::web_root())).unwrap();
        assert_eq!(forked.status().as_u16(), 201);
        assert_eq!(empty, shell);
        assert_eq!(answered, (200, "text/html; charset=utf-8".to_owned(), "no-cache".to_owned()));
        assert_eq!(
            walled,
            r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <title>Gallery — Windmill</title>
  </head>
  <body>
    <main class="wall">
      <!-- wall:cards:start -->
        <a class="card" href="https://windmill.works/t/t_0000000000000002">
          <span class="shot"><img src="https://windmill.works/og-image.png" alt="" loading="lazy" width="1200" height="630" /><i class="hue" style="background:#BC6C42"></i></span>
          <span class="body">
            <span class="ct">Big &lt;plan&gt; &amp; "John's" steps</span>
            <span class="bar"><i style="width:0%"></i></span>
            <span class="meta"><span class="done">0/3 done</span><i class="sep"></i><span class="forks">forked 1 time</span></span>
          </span>
        </a>
        <a class="card" href="https://windmill.works/t/t_0000000000000001">
          <span class="shot"><img src="https://windmill.works/og-image.png" alt="" loading="lazy" width="1200" height="630" /><i class="hue" style="background:#5F8494"></i></span>
          <span class="body">
            <span class="ct">Learn to sail</span>
            <span class="bar"><i style="width:33%"></i></span>
            <span class="meta"><span class="done">1/3 done</span></span>
          </span>
        </a>
        <a class="card" href="https://windmill.works/t/t_00000000000000b1">
          <span class="shot"><img src="https://windmill.works/og-image.png" alt="" loading="lazy" width="1200" height="630" /><i class="hue" style="background:#BC6C42"></i></span>
          <span class="body">
            <span class="ct">Bob's copy</span>
            <span class="bar"><i style="width:0%"></i></span>
            <span class="meta"><span class="done">0/3 done</span><i class="sep"></i><span class="from">A fork of “Big &lt;plan&gt; &amp; "John's" steps”</span></span>
          </span>
        </a>
      <!-- wall:cards:end -->
    </main>
  </body>
</html>
"#
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_gallery_page_walls_the_first_60_public_roadmaps_and_no_more() {
    with_database("page_gallery_first_page", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, clock).await;

        let stamp = |counter: u32| format!("3000:{counter}:r_aaaaaaaaaaaa");
        let step = |id: &str, label: &str, counter: u32| {
            json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
                "f": {"label": [label, stamp(counter)]}})
        };
        let trees: Vec<String> = (1..=61).map(|number| format!("t_{number:016}")).collect();
        let planted: Vec<Value> = trees
            .iter()
            .map(|tree| json!({"t": "tree", "id": tree, "born": stamp(0), "life": ["alive", stamp(0)]}))
            .collect();
        let mut anns = vec![json!({"n": 1, "scope": "self/roadmap", "d": planted})];
        for (number, tree) in (1..).zip(&trees) {
            anns.push(json!({"n": number + 1, "scope": format!("tree/{tree}"), "d": [
                {"t": "meta", "id": "meta",
                    "f": {"title": [format!("Plan {number:02}"), stamp(1)], "visibility": ["public", stamp(1)]}},
                step("boil-water", "Boil water", 2),
                step("cut-onions", "Cut onions", 3),
                step("serve", "Serve", 4),
            ]}));
        }
        let ann = Push {
            token: "s-ann",
            account: "A",
            replica: "rp_00000000000000000000000000000001",
            intents: anns,
        };
        let pushed = served.push(ann).await;

        let mut tool = PgConnection::connect(database_url).await.unwrap();
        wait_for_listings(&mut tool).await;
        let client = reqwest::Client::new();
        let walled = client.get(served.public_url("/gallery")).send().await.unwrap().text().await.unwrap();

        served.stop().await.unwrap();

        let accepted: Vec<&str> = pushed.iter().map(|result| result["s"].as_str().unwrap()).collect();
        assert_eq!(accepted, ["ok"; 62]);

        let titles: Vec<&str> = walled
            .split("<span class=\"ct\">")
            .skip(1)
            .map(|card| card.split("</span>").next().unwrap())
            .collect();
        let first_sixty: Vec<String> = (1..=60).map(|number| format!("Plan {number:02}")).collect();
        assert_eq!(titles, first_sixty);
    })
    .await;
}
