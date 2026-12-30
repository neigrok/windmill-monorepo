use std::sync::Arc;

use futures_util::SinkExt;
use reqwest::Method;
use serde_json::{Value, json};
use service_process::telemetry::CapturedLines;
use sqlx::{Connection, PgConnection};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Platform, Push, Served, hear, sailing, wait_for_listings, with_database};

// Ann's "Learn to sail", which her public "Learn to travel" opens and Bob copied, is closed, shared again and opened.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_closed_roadmap_is_its_owners_alone_whatever_she_shares_until_it_is_opened_as_far_as_she_shares_it()
 {
    with_database("closed_roadmaps", async |database_url| {
        let captured = CapturedLines::default();
        let _capturing = captured.install();
        let people = [("ann", "ann"), ("bob", "bob"), ("key-bob", "bob")];
        let platform = Platform::serve(&people.into()).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, clock).await;
        let client = reqwest::Client::new();

        let push = async |person: &str, intents: Vec<Value>| {
            let replica = match person {
                "ann" => "rp_00000000000000000000000000000001",
                _ => "rp_00000000000000000000000000000002",
            };
            let results = served.push(Push { token: person, account: person, replica, intents }).await;
            results.iter().map(|result| result["s"].clone()).collect::<Vec<Value>>()
        };
        let meta = |n: u64, tree: &str, written: Value| {
            json!({"n": n, "scope": format!("tree/{tree}"), "d": [{"t": "meta", "id": "meta", "f": written}]})
        };
        let step = |id: &str, label: &str| {
            json!({"t": "node", "id": id, "born": "1000:6:r_aaaaaaaaaaaa", "life": ["alive", "1000:6:r_aaaaaaaaaaaa"],
                "f": {"label": [label, "1000:6:r_aaaaaaaaaaaa"]}})
        };
        let door = async |method: Method, tree: &str| {
            let answer = served.internal(method, &format!("/internal/closed-roadmaps/{tree}"));
            let answer = answer.send().await.unwrap();
            let status = answer.status().as_u16();
            let text = answer.text().await.unwrap();
            (status, serde_json::from_str::<Value>(&text).unwrap_or(Value::Null))
        };
        let fork = async |copy: &str| {
            let url = served.public_url("/v1/trees/t_0000000000000001/fork");
            let sent = json!({"requestId": format!("fork-{copy}"), "id": copy, "title": "Bob sails"});
            client.post(url).bearer_auth("bob").json(&sent).send().await.unwrap().status().as_u16()
        };
        let pull = async |person: &str, tree: &str| {
            let sent = json!({"scopes": [{"scope": format!("tree/{tree}"), "cursor": null}]});
            let url = served.public_url("/roadmap/v1/sync/pull");
            let pulled = client.post(url).bearer_auth(person).header("sync-schema", "17").json(&sent);
            let pulled: Value = pulled.send().await.unwrap().json().await.unwrap();
            pulled["pages"][0].clone()
        };
        // What Bob is told of a roadmap: by a pull, on its share page, by its progress and by his agent's read of it.
        let told = async |tree: &str| {
            let pulled = pull("bob", tree).await;

            let page = client.get(served.public_url(&format!("/t/{tree}"))).send().await.unwrap();
            let page = page.text().await.unwrap();
            let title = page.split("<title>").nth(1).unwrap().split("</title>").next().unwrap();

            let progress = client.get(served.public_url(&format!("/v1/trees/{tree}/progress")));
            let progress = progress.bearer_auth("bob").send().await.unwrap().status().as_u16();

            let get_tree = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "roadmap_get_tree", "arguments": {"treeId": tree}}});
            let agent = client.post(served.internal_url("/mcp")).bearer_auth("key-bob").body(get_tree.to_string());
            let agent: Value = agent.send().await.unwrap().json().await.unwrap();

            json!([pulled["kind"], title, progress, agent["result"]["isError"]])
        };
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let mut listed = async || {
            wait_for_listings(&mut tool).await;
            let gallery = client.get(served.public_url("/v1/gallery")).send().await.unwrap();
            let gallery: Value = gallery.json().await.unwrap();
            let entries = gallery["entries"].as_array().unwrap().iter();
            let mut titles: Vec<String> =
                entries.map(|entry| entry["title"].as_str().unwrap().to_owned()).collect();
            titles.sort();
            titles
        };

        let mut anns = sailing();
        anns.push(json!({"n": 4, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
            "born": "1000:6:r_aaaaaaaaaaaa", "life": ["alive", "1000:6:r_aaaaaaaaaaaa"]}]}));
        anns.push(json!({"n": 5, "scope": "tree/t_0000000000000002", "d": [
            {"t": "meta", "id": "meta", "f": {"title": ["Learn to travel", "1000:6:r_aaaaaaaaaaaa"],
                "visibility": ["public", "1000:6:r_aaaaaaaaaaaa"]}},
            step("go-sailing", "Go sailing"), step("take-a-train", "Take a train"), step("rest", "Rest")]}));
        anns.push(json!({"n": 6, "scope": "self/overlay/t_0000000000000002", "d": [{"t": "pointer",
            "id": "go-sailing", "life": ["alive", "1000:6:r_aaaaaaaaaaaa"], "f": {"opens": ["t_0000000000000001", "1000:6:r_aaaaaaaaaaaa"]}}]}));
        let anns_first = push("ann", anns).await;

        let copied = fork("t_00000000000000b1").await;
        let shared = json!({"visibility": ["public", "2000:0:r_bbbbbbbbbbbb"]});
        push("bob", vec![meta(1, "t_00000000000000b1", shared)]).await;
        let before = [told("t_0000000000000001").await, told("t_0000000000000002").await];
        let listed_before = listed().await;

        let mut bobs = served.open_live("bob").await;
        let both = json!({"op": "sub", "scopes": ["tree/t_0000000000000001", "tree/t_0000000000000002"]});
        bobs.send(Message::text(both.to_string())).await.unwrap();

        let closed = door(Method::PUT, "t_0000000000000001").await;
        let bob_hears_of_the_closing: Value = serde_json::from_str(&hear(&mut bobs).await.unwrap()).unwrap();

        let shared_again =
            json!({"visibility": ["public", "3000:0:r_aaaaaaaaaaaa"], "title": ["Learn to sail well", "3000:0:r_aaaaaaaaaaaa"]});
        let subtree = json!({"tree": "t_0000000000000001", "root": "t_0000000000000001", "step": "dock",
            "subtree": "t_0000000000000003"});
        let anns_answer = push("ann", vec![
            meta(7, "t_0000000000000001", shared_again),
            json!({"n": 8, "scope": "self/roadmap", "cmd": {"name": "roadmap.createSubtree", "args": subtree}}),
            json!({"n": 9, "scope": "tree/t_0000000000000003", "d": [step("moor", "Moor the boat")]}),
            meta(10, "t_0000000000000002", json!({"title": ["Travel far", "3000:0:r_aaaaaaaaaaaa"]})),
        ])
        .await;
        let bob_hears_then: Value = serde_json::from_str(&hear(&mut bobs).await.unwrap()).unwrap();

        let while_closed = [
            told("t_0000000000000001").await,
            told("t_0000000000000003").await,
            told("t_0000000000000002").await,
        ];
        let listed_while_closed = listed().await;
        let anns_own = pull("ann", "t_0000000000000001").await;
        let anns_own = anns_own["rows"].as_array().unwrap().iter().find(|row| row["t"] == "meta");
        let anns_own = anns_own.map(|meta| [meta["f"]["visibility"][0].clone(), meta["f"]["reach"][0].clone()]);
        let copied_while_closed = fork("t_00000000000000b2").await;

        let closed_again = door(Method::PUT, "t_0000000000000003").await;
        let reported = door(Method::GET, "t_0000000000000003").await;
        let copy_closed = door(Method::PUT, "t_00000000000000b1").await;
        let copy_while_closed = told("t_00000000000000b1").await;

        let kept_private = json!({"visibility": ["private", "4000:0:r_bbbbbbbbbbbb"]});
        push("bob", vec![meta(2, "t_00000000000000b1", kept_private)]).await;
        let opened = [
            door(Method::DELETE, "t_0000000000000001").await,
            door(Method::DELETE, "t_00000000000000b1").await,
            door(Method::DELETE, "t_0000000000000001").await,
        ];
        let after = [
            told("t_0000000000000001").await,
            told("t_0000000000000003").await,
            told("t_00000000000000b1").await,
        ];
        let reported_after = door(Method::GET, "t_0000000000000001").await;
        served.stop().await.unwrap();

        assert_eq!(anns_first, ["ok"; 6]);
        assert_eq!(anns_answer, ["ok"; 4]);
        assert_eq!([copied, copied_while_closed], [201, 404]);
        assert_eq!(
            [closed, closed_again, copy_closed].map(|(status, _)| status),
            [204, 204, 204]
        );

        assert_eq!(
            before,
            [
                json!(["rows", "Learn to sail — Windmill", 200, false]),
                json!(["rows", "Learn to travel — Windmill", 200, false]),
            ]
        );
        assert_eq!(
            while_closed,
            [
                json!(["not-found", "Windmill", 404, true]),
                json!(["not-found", "Windmill", 404, true]),
                json!(["rows", "Travel far — Windmill", 200, false]),
            ]
        );
        assert_eq!(anns_own, Some([json!("public"), json!("private")]));
        assert_eq!(
            [&bob_hears_of_the_closing, &bob_hears_then].map(|heard| [&heard["op"], &heard["scope"]]),
            [["not-found", "tree/t_0000000000000001"], ["change", "tree/t_0000000000000002"]]
        );

        assert_eq!(listed_before, ["Bob sails", "Learn to sail", "Learn to travel"]);
        assert_eq!(listed_while_closed, ["Bob sails", "Travel far"]);
        assert_eq!(copy_while_closed, json!(["rows", "Windmill", 200, false]));
        assert_eq!(
            reported,
            (
                200,
                json!({
                    "tree": "t_0000000000000001",
                    "owner": "ann",
                    "public": false,
                    "closedAt": 1_800_000_000_000_u64,
                    "copies": [{"tree": "t_00000000000000b1", "owner": "bob", "copiedAt": 1_800_000_000_000_u64}],
                    "count": 1,
                })
            )
        );

        assert_eq!(opened.map(|(status, _)| status), [204, 204, 204]);
        assert_eq!(
            after,
            [
                json!(["rows", "Learn to sail well — Windmill", 200, false]),
                json!(["rows", "Dock — Windmill", 200, false]),
                json!(["rows", "Windmill", 200, false]),
            ]
        );
        assert_eq!(
            reported_after,
            (
                200,
                json!({
                    "tree": "t_0000000000000001",
                    "owner": "ann",
                    "public": true,
                    "closedAt": null,
                    "copies": [],
                    "count": 0,
                })
            )
        );

        let lines = captured.lines();
        let doors: Vec<Value> = lines
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"].as_str().is_some_and(|operation| operation.contains("_roadmap")))
            .map(|line| json!([line["level"], line["operation"], line["outcome"], line["status"]]))
            .collect();
        let close = json!(["INFO", "roadmap.internal.close_roadmap", "ok", 204]);
        let reopen = json!(["INFO", "roadmap.internal.reopen_roadmap", "ok", 204]);
        let read = json!(["INFO", "roadmap.internal.reported_roadmap", "ok", 200]);
        assert_eq!(
            doors,
            [
                close.clone(),
                close.clone(),
                read.clone(),
                close,
                reopen.clone(),
                reopen.clone(),
                reopen,
                read,
            ]
        );
    })
    .await;
}
