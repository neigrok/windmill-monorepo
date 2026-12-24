use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use service_process::telemetry::CapturedLines;
use sqlx::{Connection, PgConnection};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;

use crate::support::{Platform, Push, Served, wait_for_listings, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_share_page_tells_a_public_roadmap_and_its_lineage_shows_a_closed_one_as_one_nobody_holds_and_opens_on_a_failed_read_while_the_gallery_asks_again()
 {
    with_database("page_share", async |database_url| {
        let captured = CapturedLines::default();
        let _capturing = captured.install();

        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, clock).await;

        let stamp = |counter: u32| format!("1000:{counter}:r_aaaaaaaaaaaa");
        let step = |id: &str, label: &str, counter: u32| {
            json!({"t": "node", "id": id, "born": stamp(counter), "life": ["alive", stamp(counter)],
                "f": {"label": [label, stamp(counter)]}})
        };
        let anns = vec![
            json!({"n": 1, "scope": "self/roadmap", "d": [
                {"t": "tree", "id": "t_0000000000000001", "born": stamp(0), "life": ["alive", stamp(0)]},
                {"t": "tree", "id": "t_0000000000000002", "born": stamp(0), "life": ["alive", stamp(0)]}]}),
            json!({"n": 2, "scope": "tree/t_0000000000000001", "d": [
                {"t": "meta", "id": "meta",
                    "f": {"title": ["Jane Roe's <sail> & \"dock\"", stamp(1)], "visibility": ["public", stamp(1)]}},
                step("rig-the-boat", "Rig the boat", 2),
                step("dock", "Dock", 3),
                step("set-sail", "Set sail", 4),
            ]}),
            json!({"n": 3, "scope": "tree/t_0000000000000002", "d": [
                {"t": "meta", "id": "meta", "f": {"title": ["Jane Roe's diary", stamp(5)]}}]}),
        ];
        let ann = Push {
            token: "s-ann",
            account: "A",
            replica: "rp_00000000000000000000000000000001",
            intents: anns,
        };
        served.push(ann).await;

        let client = reqwest::Client::new();
        let forked = client
            .post(served.public_url("/v1/trees/t_0000000000000001/fork"))
            .bearer_auth("s-bob")
            .header("idempotency-key", "fork-sailing-1")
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
        let publishing = served.push(bob).await;

        let ask = async |path: &str| {
            let page = client.get(served.public_url(path)).send().await.unwrap();
            let headers = page.headers();
            let answered = (
                page.status().as_u16(),
                headers["content-type"].to_str().unwrap().to_owned(),
                headers["cache-control"].to_str().unwrap().to_owned(),
                headers.get("retry-after").map(|retry| retry.to_str().unwrap().to_owned()),
            );
            (answered, page.text().await.unwrap())
        };

        let mut pages = Vec::new();
        for id in ["t_0000000000000001", "t_00000000000000b1", "t_0000000000000002", "t_0000000000000009", "sail"] {
            pages.push(ask(&format!("/t/{id}")).await);
        }

        let mut connection = PgConnection::connect(database_url).await.unwrap();
        wait_for_listings(&mut connection).await;
        let (walled, wall) = ask("/gallery").await;

        sqlx::query("alter table roadmap.forks rename to forks_gone").execute(&mut connection).await.unwrap();
        sqlx::query("alter table roadmap.listings rename to listings_gone").execute(&mut connection).await.unwrap();
        let fallen = [ask("/t/t_0000000000000001").await, ask("/gallery").await];

        served.stop().await.unwrap();

        assert_eq!(forked.status().as_u16(), 201);
        assert_eq!(publishing, [json!({"n": 1, "s": "ok", "seq": 3})]);

        let shell = std::fs::read_to_string(format!("{}/index.html", Served::web_root())).unwrap();
        let original = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <!-- meta:unfurl:start -->
    <title>Jane Roe's &lt;sail&gt; &amp; "dock" — Windmill</title>
    <meta name="description" content="A Windmill skill tree — 3 steps. Forked 1 time." />

    <link rel="canonical" href="https://windmill.works/t/t_0000000000000001" />
    <meta name="robots" content="index, follow, max-image-preview:large" />

    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Windmill" />
    <meta property="og:title" content="Jane Roe&#39;s &lt;sail&gt; &amp; &quot;dock&quot;" />
    <meta property="og:description" content="A Windmill skill tree — 3 steps. Forked 1 time." />
    <meta property="og:url" content="https://windmill.works/t/t_0000000000000001" />
    <meta property="og:image" content="https://windmill.works/og-image.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:locale" content="en_US" />

    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:title" content="Jane Roe&#39;s &lt;sail&gt; &amp; &quot;dock&quot;" />
    <meta name="twitter:description" content="A Windmill skill tree — 3 steps. Forked 1 time." />
    <meta name="twitter:image" content="https://windmill.works/og-image.png" />
    <!-- meta:unfurl:end -->
    <script type="module" src="/assets/index-fixture.js"></script>
  </head>
  <body>
    <div id="root"></div>
  </body>
</html>
"#;
        let fork = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <!-- meta:unfurl:start -->
    <title>Bob's copy — Windmill</title>
    <meta name="description" content="A fork of “Jane Roe&#39;s &lt;sail&gt; &amp; &quot;dock&quot;” — 3 steps." />

    <link rel="canonical" href="https://windmill.works/t/t_00000000000000b1" />
    <meta name="robots" content="index, follow, max-image-preview:large" />

    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Windmill" />
    <meta property="og:title" content="Bob&#39;s copy" />
    <meta property="og:description" content="A fork of “Jane Roe&#39;s &lt;sail&gt; &amp; &quot;dock&quot;” — 3 steps." />
    <meta property="og:url" content="https://windmill.works/t/t_00000000000000b1" />
    <meta property="og:image" content="https://windmill.works/og-image.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:locale" content="en_US" />

    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:title" content="Bob&#39;s copy" />
    <meta name="twitter:description" content="A fork of “Jane Roe&#39;s &lt;sail&gt; &amp; &quot;dock&quot;” — 3 steps." />
    <meta name="twitter:image" content="https://windmill.works/og-image.png" />
    <!-- meta:unfurl:end -->
    <script type="module" src="/assets/index-fixture.js"></script>
  </head>
  <body>
    <div id="root"></div>
  </body>
</html>
"#;
        let html = || (200, "text/html; charset=utf-8".to_owned(), "no-cache".to_owned(), None);
        assert_eq!(
            pages,
            [
                (html(), original.to_owned()),
                (html(), fork.to_owned()),
                (html(), shell.clone()),
                (html(), shell.clone()),
                (html(), shell.clone()),
            ]
        );

        let titles: Vec<&str> = wall
            .split("<span class=\"ct\">")
            .skip(1)
            .map(|card| card.split("</span>").next().unwrap())
            .collect();
        assert_eq!(walled, html());
        assert_eq!(titles, ["Jane Roe's &lt;sail&gt; &amp; \"dock\"", "Bob's copy"]);

        let unkept = (200, "text/html; charset=utf-8".to_owned(), "no-store".to_owned(), None);
        let unavailable = (503, "text/html; charset=utf-8".to_owned(), "no-store".to_owned(), Some("60".to_owned()));
        let unloaded = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <title>Gallery — Windmill</title>
  </head>
  <body>
    <main class="wall">
      <!-- wall:cards:start -->
        <div class="empty">
          <h2>The wall didn't load</h2>
          <p>Something went wrong on our side. Try again in a minute.</p>
          <a class="btn btn--pri btn--lg" href="/gallery">Try again</a>
        </div>
      <!-- wall:cards:end -->
    </main>
  </body>
</html>
"#;
        assert_eq!(fallen, [(unkept, shell), (unavailable, unloaded.to_owned())]);

        let lines = captured.lines();
        let lines: Vec<Value> =
            lines.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let told: Vec<Value> = lines
            .iter()
            .filter(|line| line["operation"].as_str().is_some_and(|operation| operation.starts_with("roadmap.page.")))
            .map(|line| json!([line["level"], line["operation"], line["outcome"], line["status"], line["error"]]))
            .collect();
        let identifying: Vec<String> = lines
            .iter()
            .map(|line| line.to_string())
            .filter(|line| line.contains("Jane Roe") || line.contains("Bob's copy"))
            .collect();
        let shared = json!(["INFO", "roadmap.page.share", "ok", 200, null]);
        assert_eq!(
            told,
            [
                shared.clone(),
                shared.clone(),
                shared.clone(),
                shared.clone(),
                shared,
                json!(["INFO", "roadmap.page.gallery", "ok", 200, null]),
                json!(["ERROR", "roadmap.page.share", "fault", 200,
                    "the shared roadmap was not read: fault: postgres: 42P01 relation \"roadmap.forks\" \
                     does not exist, so index.html went out as read"]),
                json!(["ERROR", "roadmap.page.gallery", "fault", 503,
                    "the gallery was not read: fault: postgres: 42P01 relation \"roadmap.listings\" \
                     does not exist, so gallery.html went out saying it didn't load"]),
            ]
        );
        assert_eq!(identifying, Vec::<String>::new());
    })
    .await;
}
