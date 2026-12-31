use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::SinkExt;
use reqwest::Method;
use serde_json::{Value, json};
use server::config::Config;
use service_process::environment::Variables;
use service_shell::clock::WallClock;
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{
    Platform, Push, Served, hear, roadmap, service_keys, wait_for_listings, with_database,
};

// John's roadmap X, forked from Jane's Z and forked into her Y, his note, request and serial beside hers, erased twice.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_erased_twice_has_its_sockets_closed_and_leaves_no_row_of_it() {
    with_database("erase_account", async |database_url| {
        let sessions = BTreeMap::from([("john-phone", "u-john-doe"), ("jane-tablet", "u-jane-doe")]);
        let platform = Platform::serve(&sessions).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url()), Arc::new(WallClock)).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let titled = |tree: &str, title: &str| {
            let step = |id: &str| json!({"t": "node", "id": id, "born": "1000:2:r_aaaaaaaaaaaa",
                "life": ["alive", "1000:2:r_aaaaaaaaaaaa"], "f": {"label": ["Small task", "1000:2:r_aaaaaaaaaaaa"]}});
            let meta = json!({"t": "meta", "id": "meta", "f": {"title": [title, "1000:2:r_aaaaaaaaaaaa"]}});
            json!({"n": 3, "scope": format!("tree/{tree}"), "d": [meta, step("small-task"), step("last-task")]})
        };

        for (account, name) in [("u-john-doe", "John Doe"), ("u-jane-doe", "Jane Doe")] {
            let put = served.internal(Method::PUT, &format!("/internal/accounts/{account}"));
            put.json(&json!({"name": name, "order": 1})).send().await.unwrap();
        }

        let note = |n: u64, text: &str, rev: u64| {
            json!({"n": n, "scope": "self/overlay/t_0000000000000001", "d": [{"t": "stepNote", "id": "big-task",
                "x": {"text": {"text": text, "base": {"rev": rev}}}}]})
        };
        let mut johns = roadmap("t_0000000000000001");
        johns.push(titled("t_0000000000000001", "John's roadmap"));
        johns.push(note(4, "Start here.", 0));
        johns.push(note(5, "Start here, then rest.", 1));

        let mut janes_fork = roadmap("t_0000000000000002");
        janes_fork.push(titled("t_0000000000000002", "Jane's fork"));
        let mut janes_own = roadmap("t_0000000000000003");
        janes_own.push(titled("t_0000000000000003", "Jane's roadmap"));

        let pushes = [
            Push {
                token: "john-phone",
                account: "u-john-doe",
                replica: "rp_00000000000000000000000000000001",
                intents: johns,
            },
            Push {
                token: "jane-tablet",
                account: "u-jane-doe",
                replica: "rp_00000000000000000000000000000002",
                intents: janes_fork,
            },
            Push {
                token: "jane-tablet",
                account: "u-jane-doe",
                replica: "rp_00000000000000000000000000000003",
                intents: janes_own,
            },
        ];
        let mut answered = Vec::new();
        for push in pushes {
            let results = served.push(push).await;
            answered.extend(results.iter().map(|result| result["s"].as_str().unwrap().to_owned()));
        }

        // Forks, requests and agents have doors of their own, and roadmap declares no serial: each is written as one would be.
        let written = [
            "insert into roadmap.forks (fork, source, owner) values
               ('t_0000000000000001', 't_0000000000000003', 'u-john-doe'),
               ('t_0000000000000002', 't_0000000000000001', 'u-jane-doe')",
            "insert into sync.requests (account, request_id, digest, state, started_at, parts, parts_hash)
             select account, 'Big request', sha256('null'), 'running', 1000, '[]', sha256('[]')
             from (values ('u-john-doe'), ('u-jane-doe')) as accounts (account)",
            "insert into sync.row_serials (scope_id, type, id, field, grp, serial)
             select id, 'node', convert_to('\"big-task\"', 'UTF8'), 'probe', sha256('probe'), 1 from sync.scopes
             where key in ('tree:t_0000000000000001', 'tree:t_0000000000000003')",
            "insert into roadmap.agents (owner, id, name, folder, kinds, running_since, lease_ends_at, version)
             select account, 'laptop', 'Big laptop', 'f_0000000000000001', '{Developer}', 1000, 2000, 1
             from (values ('u-john-doe'), ('u-jane-doe')) as accounts (account)",
            "insert into roadmap.assignments (owner, tree, step, agent, taken_at, version) values
               ('u-john-doe', 't_0000000000000001', 'big-task', 'laptop', 1000, 1),
               ('u-jane-doe', 't_0000000000000003', 'big-task', 'laptop', 1000, 2)",
        ];
        for statement in written {
            sqlx::query(statement).execute(&mut tool).await.unwrap();
        }
        wait_for_listings(&mut tool).await;

        let mut phone = served.open_live("john-phone").await;
        let missing = r#"{"op":"sub","scopes":["tree/t_ffffffffffffffff"]}"#;
        phone.send(Message::text(missing)).await.unwrap();
        let heard_open = hear(&mut phone).await;

        let before = service_keys(&mut tool).await;
        let first = served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let heard_erased = hear(&mut phone).await;
        let after_first = service_keys(&mut tool).await;

        let second = served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let after_second = service_keys(&mut tool).await;

        let janes_fork_dies = json!({"n": 4, "scope": "self/roadmap", "d": [{"t": "tree", "id": "t_0000000000000002",
            "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"]}]});
        served
            .push(Push {
                token: "jane-tablet",
                account: "u-jane-doe",
                replica: "rp_00000000000000000000000000000002",
                intents: vec![janes_fork_dies],
            })
            .await;
        wait_for_listings(&mut tool).await;
        let refreshed = service_keys(&mut tool).await;
        served.stop().await.unwrap();

        let johns_keys = ["u-john-doe", "t_0000000000000001", "rp_00000000000000000000000000000001"];
        let tables_of_john: Vec<&str> = before
            .iter()
            .filter(|(_, keys)| keys.iter().any(|key| johns_keys.iter().any(|john| key.contains(john))))
            .map(|(table, _)| table.as_str())
            .collect();

        let mark: String = Sha256::digest(b"u-john-doe").iter().map(|byte| format!("{byte:02x}")).collect();
        let mark = format!("\\x{mark}");
        let mut janes_and_the_mark = BTreeMap::from([
            (
                "roadmap.activity",
                vec!["t_0000000000000002 1", "t_0000000000000002 2", "t_0000000000000003 1", "t_0000000000000003 2"],
            ),
            ("roadmap.agents", vec!["u-jane-doe laptop"]),
            ("roadmap.assignments", vec!["u-jane-doe t_0000000000000003 big-task"]),
            ("roadmap.forks", vec!["t_0000000000000002"]),
            ("roadmap.listings", vec!["t_0000000000000002", "t_0000000000000003"]),
            ("roadmap.refreshes", vec!["t_0000000000000002", "t_0000000000000003"]),
            ("sync.accounts", vec!["u-jane-doe"]),
            ("sync.erased_accounts", vec![mark.as_str()]),
            ("sync.replicas", vec!["rp_00000000000000000000000000000002", "rp_00000000000000000000000000000003"]),
            ("sync.requests", vec!["u-jane-doe Big request"]),
            (
                "sync.results",
                vec![
                    "rp_00000000000000000000000000000002 1",
                    "rp_00000000000000000000000000000002 2",
                    "rp_00000000000000000000000000000002 3",
                    "rp_00000000000000000000000000000003 1",
                    "rp_00000000000000000000000000000003 2",
                    "rp_00000000000000000000000000000003 3",
                ],
            ),
            ("sync.row_serials", vec![r#"tree:t_0000000000000003 node "big-task" probe"#]),
            (
                "sync.rows",
                vec![
                    r#"acct:u-jane-doe/roadmap tree "t_0000000000000002""#,
                    r#"acct:u-jane-doe/roadmap tree "t_0000000000000003""#,
                    r#"tree:t_0000000000000002 meta "meta""#,
                    r#"tree:t_0000000000000002 node "big-task""#,
                    r#"tree:t_0000000000000002 node "last-task""#,
                    r#"tree:t_0000000000000002 node "small-task""#,
                    r#"tree:t_0000000000000003 meta "meta""#,
                    r#"tree:t_0000000000000003 node "big-task""#,
                    r#"tree:t_0000000000000003 node "last-task""#,
                    r#"tree:t_0000000000000003 node "small-task""#,
                ],
            ),
            ("sync.scopes", vec!["acct:u-jane-doe/roadmap", "tree:t_0000000000000002", "tree:t_0000000000000003"]),
            ("sync.text_revisions", vec![]),
        ]);
        for unchanged in ["sync.meta", "sync.migrations", "roadmap.migrations"] {
            janes_and_the_mark.insert(unchanged, before[unchanged].iter().map(String::as_str).collect());
        }

        let left_by_the_first: BTreeMap<&str, Vec<&str>> = after_first
            .iter()
            .map(|(table, keys)| (table.as_str(), keys.iter().map(String::as_str).collect()))
            .collect();

        assert_eq!(answered, ["ok"; 11]);
        assert_eq!(
            heard_open.as_deref(),
            Some(r#"{"as":"u-john-doe","op":"not-found","scope":"tree/t_ffffffffffffffff"}"#)
        );
        assert_eq!(
            tables_of_john,
            [
                "roadmap.activity",
                "roadmap.agents",
                "roadmap.assignments",
                "roadmap.forks",
                "roadmap.listings",
                "roadmap.refreshes",
                "sync.accounts",
                "sync.replicas",
                "sync.requests",
                "sync.results",
                "sync.row_serials",
                "sync.rows",
                "sync.scopes",
                "sync.text_revisions",
            ]
        );

        assert_eq!([first.status().as_u16(), second.status().as_u16()], [204, 204]);
        assert_eq!(heard_erased.as_deref(), Some("close 1008"));
        assert_eq!(left_by_the_first, janes_and_the_mark);
        assert_eq!(after_second, after_first);

        assert_eq!(refreshed["roadmap.refreshes"], ["t_0000000000000002", "t_0000000000000003"]);
    })
    .await;
}

// John's first erasure held at its mark with its caller gone, his second waiting its turn: Jane's is past the ceiling of 2.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn erasures_hold_their_places_to_their_end_without_their_callers_so_one_past_the_ceiling_is_busy()
 {
    with_database("erase_turns", async |database_url| {
        let web_root = Served::web_root();
        let variables = [
            ("ROADMAP_DATABASE_URL", database_url),
            ("ROADMAP_ENGINE_CONNECTIONS", "8"),
            ("ROADMAP_PUBLIC_ADDRESS", "127.0.0.1:0"),
            ("ROADMAP_INTERNAL_ADDRESS", "127.0.0.1:0"),
            ("WINDMILL_APP_URL", "https://windmill.works"),
            ("WINDMILL_ALLOWED_ORIGINS", "http://localhost:5173"),
            ("ROADMAP_PLATFORM_URL", "http://127.0.0.1:9"),
            ("ROADMAP_PLATFORM_SECRET", "Big secret"),
            ("ROADMAP_INTERNAL_SECRET", "Big internal secret"),
            ("WINDMILL_WEB_ROOT", &web_root),
        ];
        let variables = variables.map(|(name, value)| (name.into(), value.into()));
        let config = Config::new(&Variables::new(BTreeMap::from(variables))).unwrap();
        let served = Served::serve(&config, Arc::new(WallClock)).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();

        for (account, name) in [("u-john-doe", "John Doe"), ("u-jane-doe", "Jane Doe")] {
            let put = served.internal(Method::PUT, &format!("/internal/accounts/{account}"));
            put.json(&json!({"name": name, "order": 1})).send().await.unwrap();
        }

        let mut gate = tool.begin().await.unwrap();
        sqlx::query("lock table sync.erased_accounts in access exclusive mode").execute(&mut *gate).await.unwrap();
        let first = tokio::spawn(served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send());
        let mut held_at_the_mark = 0;
        for _ in 0..1000 {
            held_at_the_mark = sqlx::query_scalar::<_, i64>(
                "select count(*) from pg_locks where relation = 'sync.erased_accounts'::regclass and not granted",
            )
            .fetch_one(&mut *gate)
            .await
            .unwrap();
            if held_at_the_mark > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        first.abort();

        let second = tokio::spawn(served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send());
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Refused at once, well before the store's 2 s lock timeout could answer an erasure let in beside John's.
        let janes = served.internal(Method::DELETE, "/internal/accounts/u-jane-doe").send();
        let janes = tokio::time::timeout(Duration::from_secs(1), janes).await;
        let janes_past_the_ceiling = match janes {
            Ok(answered) => {
                let answered = answered.unwrap();
                Some((answered.status().as_u16(), answered.json::<Value>().await.unwrap()))
            }
            Err(_elapsed) => None,
        };
        let hello = reqwest::Client::new()
            .get(served.public_url("/roadmap/v1/sync/hello"))
            .header("sync-schema", "17")
            .send();
        let hello = tokio::time::timeout(Duration::from_secs(5), hello).await;
        let answered_meanwhile = match hello {
            Ok(answered) => Some(answered.unwrap().status().as_u16()),
            Err(_elapsed) => None,
        };
        gate.commit().await.unwrap();

        let second = second.await.unwrap().unwrap().status().as_u16();
        let janes_again = served.internal(Method::DELETE, "/internal/accounts/u-jane-doe").send().await.unwrap();
        let janes_again = janes_again.status().as_u16();
        let marks: i64 =
            sqlx::query_scalar("select count(*) from sync.erased_accounts").fetch_one(&mut tool).await.unwrap();
        served.stop().await.unwrap();

        assert_eq!(held_at_the_mark, 1);
        assert_eq!(
            janes_past_the_ceiling,
            Some((
                503,
                json!({"code": "busy", "error": "the roadmap service is busy for now: send the request again after a backoff"})
            ))
        );
        assert_eq!(answered_meanwhile, Some(200));
        assert_eq!([second, janes_again], [204, 204]);
        assert_eq!(marks, 2);
    })
    .await;
}
