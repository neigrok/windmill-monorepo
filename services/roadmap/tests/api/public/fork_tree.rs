use std::collections::BTreeMap;
use std::iter;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use service_shell::clock::WallClock;
use sqlx::{Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;

use crate::support::{Platform, Push, Served, sailing, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_is_planted_once_its_resend_from_the_other_app_answers_the_same_copy_and_another_copy_conflicts()
 {
    with_database("rest_fork", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), Arc::new(WallClock)).await;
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
        let another_copy = client
            .post(&url)
            .bearer_auth("s-bob")
            .json(&json!({"requestId": "fork-sailing-1", "id": "t_00000000000000b2", "title": "Bob sails"}))
            .send()
            .await
            .unwrap();
        let another_copy = answer(another_copy).await;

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
        assert_eq!(
            another_copy,
            (
                409,
                json!({"code": "request-conflict",
                    "error": "the request id was sent before with other arguments: send this call under a new one"})
            )
        );
        assert_eq!(trees, ["tree:t_0000000000000001", "tree:t_00000000000000b1"]);
        assert_eq!(
            forks,
            [("t_00000000000000b1".to_owned(), "t_0000000000000001".to_owned(), "B".to_owned())]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_fork_s_body_is_read_once_its_caller_is_known_and_counted_among_his_requests() {
    with_database("rest_fork_bodies", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B")])).await;
        let served = Served::serve(&Served::config_with_platform(database_url, platform.url()), Arc::new(WallClock)).await;
        served
            .push(Push {
                token: "s-ann",
                account: "A",
                replica: "rp_00000000000000000000000000000001",
                intents: sailing(),
            })
            .await;

        let client = reqwest::Client::new();
        let longest = 2 * 1024 * 1024;
        let fork = async |token: &str, length: usize| -> (u16, Value) {
            let mut sent = json!({"requestId": "fork-sailing-1", "id": "t_00000000000000b1"}).to_string();
            sent.extend(iter::repeat_n(' ', length - sent.len()));
            let response = client
                .post(served.public_url("/v1/trees/t_0000000000000001/fork"))
                .bearer_auth(token)
                .header("content-type", "application/json")
                .body(sent)
                .send()
                .await
                .unwrap();
            (response.status().as_u16(), response.json().await.unwrap())
        };
        let too_long = [fork("no-ones", longest + 1).await, fork("s-bob", longest + 1).await];

        let unfinished = async |token: &str| {
            let mut post = TcpStream::connect(served.public_address()).await.unwrap();
            let head = format!(
                "POST /v1/trees/t_0000000000000001/fork HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 Authorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {longest}\r\n\r\n{{"
            );
            post.write_all(head.as_bytes()).await.unwrap();
            post
        };

        let mut refused = unfinished("no-ones").await;
        let before_its_end = tokio::time::timeout(Duration::from_millis(500), refused.readable()).await;
        refused.write_all(" ".repeat(longest - 1).as_bytes()).await.unwrap();
        let mut answer = String::new();
        refused.read_to_string(&mut answer).await.unwrap();

        let mut stalled = Vec::new();
        let filling = async {
            loop {
                let answer = fork("s-bob", longest + 1).await;
                if answer.0 != 413 {
                    break answer;
                }
                stalled.push(unfinished("s-bob").await);
            }
        };
        let crowded = tokio::time::timeout(Duration::from_secs(60), filling).await.unwrap();
        let anns = fork("s-ann", longest).await;

        drop(stalled);
        served.stop().await.unwrap();

        assert_eq!(
            too_long,
            [
                (401, json!({"code": "unauthenticated", "error": "sign in to fork"})),
                (413, json!({"code": "bad-body", "error": "the body is longer than 2097152 bytes"})),
            ]
        );
        assert!(before_its_end.is_err(), "a refusal was sent while its client still sent the body");
        assert_eq!(answer.lines().next(), Some("HTTP/1.1 401 Unauthorized"));
        assert_eq!(
            crowded,
            (
                503,
                json!({"code": "busy", "error": "the roadmap service is busy for now: send the request again shortly"})
            )
        );
        assert_eq!(anns, (201, json!({"data": {"id": "t_00000000000000b1"}})));
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_long_fork_holds_the_one_fork_place_and_its_callers_turn_while_other_accounts_push_on() {
    with_database("rest_fork_turns", async |database_url| {
        let platform = Platform::serve(&BTreeMap::from([("s-ann", "A"), ("s-bob", "B"), ("s-carl", "C")])).await;
        let config = Served::config_on_engine(database_url, platform.url(), "2");
        let served = Served::serve(&config, Arc::new(WallClock)).await;

        let stamp = |ms: u64| format!("{ms}:0:r_aaaaaaaaaaaa");
        let small_task = |tree: &str, n: u64| {
            let at = stamp(2000 + n);
            vec![json!({"n": n, "scope": format!("tree/{tree}"), "d": [{"t": "node", "id": format!("small-{n}"),
                "born": at, "life": ["alive", at], "f": {"label": [format!("Small task {n}"), at]}}]})]
        };

        let ann = |intents: Vec<Value>| Push {
            token: "s-ann",
            account: "A",
            replica: "rp_00000000000000000000000000000001",
            intents,
        };
        let bob = |intents: Vec<Value>| Push {
            token: "s-bob",
            account: "B",
            replica: "rp_00000000000000000000000000000002",
            intents,
        };

        let description = "d".repeat(15_000);
        let mut planting = vec![
            json!({"n": 1, "scope": "self/roadmap", "d": [
                {"t": "tree", "id": "t_0000000000000001", "born": stamp(1000), "life": ["alive", stamp(1000)]},
                {"t": "tree", "id": "t_0000000000000003", "born": stamp(1000), "life": ["alive", stamp(1000)]}]}),
            json!({"n": 2, "scope": "tree/t_0000000000000001", "d": [{"t": "meta", "id": "meta",
                "f": {"title": ["Big plan", stamp(1000)], "visibility": ["public", stamp(1000)]}}]}),
        ];
        for batch in 0..8_u64 {
            let steps: Vec<Value> = (0..120_u64)
                .map(|step| {
                    json!({"t": "node", "id": format!("s{batch}-{step}"), "born": stamp(1000), "life": ["alive", stamp(1000)],
                        "f": {"label": [format!("Task {batch}-{step}"), stamp(1000)], "description": [description, stamp(1000)]}})
                })
                .collect();
            planting.push(json!({"n": 3 + batch, "scope": "tree/t_0000000000000001", "d": steps}));
        }
        let mut planted = Vec::new();
        for intent in planting {
            planted.extend(served.push(ann(vec![intent])).await);
        }

        let bobs_tree = json!({"n": 1, "scope": "self/roadmap", "d": [
            {"t": "tree", "id": "t_0000000000000004", "born": stamp(1000), "life": ["alive", stamp(1000)]}]});
        planted.extend(served.push(bob(vec![bobs_tree])).await);

        let alone = Instant::now();
        planted.extend(served.push(ann(small_task("t_0000000000000003", 11))).await);
        let alone = alone.elapsed();

        let client = reqwest::Client::new();
        let url = served.public_url("/v1/trees/t_0000000000000001/fork");
        let fork = async |token: &str, request: &str| {
            let began = Instant::now();
            let sent = json!({"requestId": request});
            let response = client.post(&url).bearer_auth(token).json(&sent).send().await.unwrap();
            let status = response.status().as_u16();
            let body: Value = response.json().await.unwrap();
            (status, body["code"].clone(), began.elapsed())
        };

        let forking = AtomicBool::new(true);
        let anns_stall = Notify::new();
        let bobs_stall = Notify::new();
        let forks = async {
            let bobs = fork("s-bob", "fork-big-1");
            // Carl asks once a push of Bob's stalls, as it does while the fork's call holds Bob's one turn.
            let carls = async {
                let _stalled = tokio::time::timeout(Duration::from_secs(60), bobs_stall.notified()).await;
                fork("s-carl", "fork-big-2").await
            };
            let forked = tokio::join!(bobs, carls);
            forking.store(false, Ordering::SeqCst);
            forked
        };

        let keep_pushing = async |pusher: &dyn Fn(Vec<Value>) -> Push<'static>, tree: &str, first: u64, stall: &Notify| {
            let mut pushed = Vec::new();
            let mut n = first;
            while forking.load(Ordering::SeqCst) {
                let asked = Instant::now();
                let mut pushing = pin!(served.push(pusher(small_task(tree, n))));
                let results = match tokio::time::timeout(Duration::from_millis(500), pushing.as_mut()).await {
                    Ok(results) => results,
                    Err(_stalled) => {
                        stall.notify_one();
                        pushing.await
                    }
                };
                pushed.push((results, asked.elapsed()));
                n += 1;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            pushed
        };

        let ((bobs_fork, carls_fork), anns_pushes, bobs_pushes) = tokio::join!(
            forks,
            keep_pushing(&ann, "t_0000000000000003", 12, &anns_stall),
            keep_pushing(&bob, "t_0000000000000004", 2, &bobs_stall)
        );

        served.stop().await.unwrap();

        let longest = |pushes: &[(Vec<Value>, Duration)]| pushes.iter().map(|(_, waited)| *waited).max().unwrap_or_default();
        let anns_longest = longest(&anns_pushes);
        let bobs_longest = longest(&bobs_pushes);
        println!(
            "FORK TURNS: Ann's push alone {alone:?}; Bob's fork {bobs_fork:?}; Carl's fork {carls_fork:?}; \
             Ann's longest of {} pushes {anns_longest:?}; Bob's longest of {} pushes {bobs_longest:?}",
            anns_pushes.len(),
            bobs_pushes.len()
        );

        let outcomes: Vec<&str> = planted
            .iter()
            .chain(anns_pushes.iter().chain(&bobs_pushes).flat_map(|(results, _)| results))
            .map(|result| result["s"].as_str().unwrap())
            .filter(|outcome| *outcome != "ok")
            .collect();
        assert_eq!(outcomes, Vec::<&str>::new());
        assert_eq!((bobs_fork.0, bobs_fork.1), (201, Value::Null));
        assert_eq!((carls_fork.0, carls_fork.1), (503, json!("busy")));
        assert!(anns_longest < bobs_fork.2 / 4, "Ann waited {anns_longest:?}");
        assert!(bobs_longest > bobs_fork.2 / 4, "Bob waited {bobs_longest:?}");
    })
    .await;
}
