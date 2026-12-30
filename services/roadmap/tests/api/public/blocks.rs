use std::collections::BTreeMap;
use std::sync::Arc;

use futures_util::SinkExt;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use sync_core::clock::EpochMs;
use sync_memory::clock::MemoryClock;
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Platform, Push, Served, hear, sailing, wait_for_listings, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_doors_answer_the_contract_s_session_of_blocks_word_for_word() {
    with_database("rest_blocks", async |database_url| {
        let contract = include_str!("../../../../../packages/api-contract/roadmap/blocks/doors.json");
        let contract: Value = serde_json::from_str(contract).unwrap();
        let world = &contract["world"];

        let people = ["jane", "john", "bob", "jill"];
        let platform = Platform::serve(&people.map(|person| (person, person)).into()).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(world["now"].as_u64().unwrap()).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, Arc::clone(&clock) as _).await;

        let mut numbers: BTreeMap<String, u64> = BTreeMap::new();
        let mut push_next = async |owner: &str, scope: &str, delta: Value| {
            let number = numbers.entry(owner.to_owned()).or_default();
            *number += 1;
            let place = people.iter().position(|person| *person == owner).unwrap();
            let intent = json!({"n": *number, "scope": scope, "d": delta});
            let results = served
                .push(Push {
                    token: owner,
                    account: owner,
                    replica: &format!("rp_{place:032x}"),
                    intents: vec![intent],
                })
                .await;
            assert_eq!(results[0]["s"], "ok", "{results:?}");
        };

        let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
        for roadmap in world["roadmaps"].as_array().unwrap() {
            let tree = roadmap["id"].as_str().unwrap();
            let owner = roadmap["owner"].as_str().unwrap();
            owners.insert(tree, owner);

            let stamp = "1000:0:r_aaaaaaaaaaaa";
            let alive = json!(["alive", stamp]);
            let record = json!([{"t": "tree", "id": tree, "born": stamp, "life": alive}]);
            let content = json!([
                {"t": "meta", "id": "meta",
                    "f": {"title": [roadmap["title"], stamp], "visibility": [roadmap["visibility"], stamp]}},
                {"t": "node", "id": "big-task", "born": stamp, "life": alive, "f": {"label": ["Big task", stamp]}},
            ]);
            push_next(owner, "self/roadmap", record).await;
            push_next(owner, &format!("tree/{tree}"), content).await;
        }
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        for (person, count) in world["blocksHeld"].as_object().unwrap() {
            sqlx::query(
                "insert into roadmap.blocks (reader, owner, tree, at)
                 select $1, 'stranger-' || n, 't_' || lpad(to_hex(4096 + n), 16, '0'), n from generate_series(1, $2) n",
            )
            .bind(person)
            .bind(count.as_i64().unwrap())
            .execute(&mut tool)
            .await
            .unwrap();
        }

        let client = reqwest::Client::new();
        let mut answered = Vec::new();
        let mut expected = Vec::new();
        for case in contract["session"].as_array().unwrap() {
            for (tree, visibility) in case["turned"].as_object().into_iter().flatten() {
                let turned = json!([{"t": "meta", "id": "meta", "f": {"visibility": [visibility, "2000:0:r_aaaaaaaaaaaa"]}}]);
                push_next(owners[tree.as_str()], &format!("tree/{tree}"), turned).await;
            }

            for asked in case["requests"].as_array().unwrap() {
                if let Some(at) = asked["at"].as_u64() {
                    clock.set(EpochMs::new(at).unwrap());
                }
                let method: Method = asked["method"].as_str().unwrap().parse().unwrap();
                let path = asked["path"].as_str().unwrap();
                let mut request = client.request(method.clone(), served.public_url(path));
                if let Some(caller) = case["caller"].as_str() {
                    request = request.bearer_auth(caller);
                }
                if let Some(sent) = asked.get("send") {
                    request = request.json(sent);
                }

                let answer = request.send().await.unwrap();
                let status = answer.status().as_u16();
                let text = answer.text().await.unwrap();
                let body = (!text.is_empty()).then(|| serde_json::from_str::<Value>(&text).unwrap());

                let line = format!("{}: {method} {path}", case["name"].as_str().unwrap());
                answered.push((line.clone(), json!(status), body));
                expected.push((line, asked["status"].clone(), asked.get("body").cloned()));
            }
        }
        served.stop().await.unwrap();

        assert_eq!(answered, expected);
    })
    .await;
}

// Bob follows Ann's "Learn to sail" as he blocks its owner by it, and takes it back; Jane follows it all along.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_blocked_owners_roadmap_leaves_the_readers_sockets_pulls_gallery_and_agents_until_he_takes_the_block_back()
 {
    with_database("rest_blocks_hide", async |database_url| {
        let people = ["ann", "bob", "jane"];
        let sessions = people.map(|person| (person, person));
        let keys = [("key-ann", "ann"), ("key-bob", "bob"), ("key-jane", "jane")];
        let platform = Platform::serve(&sessions.into_iter().chain(keys).collect()).await;
        let clock = Arc::new(MemoryClock::new(EpochMs::new(1_800_000_000_000).unwrap()));
        let config = Served::config_with_platform(database_url, platform.url());
        let served = Served::serve(&config, clock).await;
        let push = async |intents: Vec<Value>| {
            let replica = "rp_00000000000000000000000000000001";
            served.push(Push { token: "ann", account: "ann", replica, intents }).await;
        };
        push(sailing()).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        wait_for_listings(&mut tool).await;

        let client = reqwest::Client::new();
        let block = async |method: Method| {
            let url = served.public_url("/v1/trees/t_0000000000000001/block");
            client.request(method, url).bearer_auth("bob").send().await.unwrap().status().as_u16()
        };
        // A socket asked to follow the roadmap, then one nobody holds, with the scopes it is told are not there.
        let follow = async |person: &str| {
            let mut socket = served.open_live(person).await;
            for tree in ["t_0000000000000001", "t_00000000000000ff"] {
                let sub = json!({"op": "sub", "scopes": [format!("tree/{tree}")]});
                socket.send(Message::text(sub.to_string())).await.unwrap();
            }

            let mut absent = Vec::new();
            while absent.last() != Some(&json!("tree/t_00000000000000ff")) {
                let heard: Value = serde_json::from_str(&hear(&mut socket).await.unwrap()).unwrap();
                absent.push(heard["scope"].clone());
            }
            (socket, absent)
        };
        // What a person is told of the roadmap: by a pull, in the gallery and by his agent's read of it.
        let told = async |person: &str| {
            let pull = json!({"scopes": [{"scope": "tree/t_0000000000000001", "cursor": null}]});
            let pulled = client
                .post(served.public_url("/roadmap/v1/sync/pull"))
                .bearer_auth(person)
                .header("sync-schema", "17")
                .json(&pull);
            let pulled: Value = pulled.send().await.unwrap().json().await.unwrap();

            let gallery = client.get(served.public_url("/v1/gallery")).bearer_auth(person);
            let gallery: Value = gallery.send().await.unwrap().json().await.unwrap();
            let listed = gallery["entries"].as_array().unwrap().len();

            let get_tree = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "roadmap_get_tree", "arguments": {"treeId": "t_0000000000000001"}}});
            let agent = client
                .post(served.internal_url("/mcp"))
                .bearer_auth(format!("key-{person}"))
                .body(get_tree.to_string());
            let agent: Value = agent.send().await.unwrap().json().await.unwrap();

            json!({
                "rows": pulled["pages"][0]["rows"].as_array().map(Vec::len),
                "pull": pulled["pages"][0]["kind"],
                "gallery": [listed, gallery["count"]],
                "agentRefused": agent["result"]["isError"],
            })
        };

        let (mut bobs, bob_misses) = follow("bob").await;
        let (mut janes, jane_misses) = follow("jane").await;
        let before = told("bob").await;

        let blocked = block(Method::PUT).await;
        let bob_hears = hear(&mut bobs).await;
        let (mut bobs, bob_misses_blocked) = follow("bob").await;
        let while_blocked = told("bob").await;
        let to_jane = told("jane").await;
        let to_ann = told("ann").await;

        let unblocked = block(Method::DELETE).await;
        let bob_hears_again = hear(&mut bobs).await;
        let (mut bobs, bob_misses_again) = follow("bob").await;
        let after = told("bob").await;

        push(vec![json!({"n": 4, "scope": "tree/t_0000000000000001", "d": [
            {"t": "meta", "id": "meta", "f": {"title": ["Learn to sail well", "2000:0:r_aaaaaaaaaaaa"]}}]})])
        .await;
        let changed: Vec<Value> = [hear(&mut janes).await, hear(&mut bobs).await]
            .map(|heard| serde_json::from_str::<Value>(&heard.unwrap()).unwrap()["scope"].clone())
            .into();
        served.stop().await.unwrap();

        let absent = json!("tree/t_00000000000000ff");
        let sailing = json!("tree/t_0000000000000001");
        assert_eq!([bob_misses, jane_misses, bob_misses_again], [(); 3].map(|()| vec![absent.clone()]));
        assert_eq!(bob_misses_blocked, [sailing.clone(), absent]);
        assert_eq!([blocked, unblocked], [204, 204]);
        assert_eq!([bob_hears, bob_hears_again], [(); 2].map(|()| Some("close 1001".to_owned())));
        assert_eq!(changed, [sailing.clone(), sailing]);

        let shown = json!({"rows": 4, "pull": "rows", "gallery": [1, 1], "agentRefused": false});
        let hidden = json!({"rows": null, "pull": "not-found", "gallery": [0, 0], "agentRefused": true});
        assert_eq!([&before, &to_jane, &to_ann, &after], [&shown; 4]);
        assert_eq!(while_blocked, hidden);
    })
    .await;
}
