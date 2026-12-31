use std::sync::Arc;
use std::time::Duration;

use actions::take_node::{TakeNode, Takes};
use binding::binding::RoadmapBinding;
use domain::agents::agent::{SentAgent, ServedKinds};
use domain::ids::{AccountId, AgentId, FolderId};
use domain::plans::planned::{Caller, Grant};
use domain::values::AgentLabel;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::agents::PgAgents;
use storage::batch::PgBatchWriter;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_postgres::store::PgStore;
use sync_server::actions::erase_account::EraseAccount;
use sync_server::ports::store::{ReadTransaction, Store, WriteTransaction};

use crate::support::{engine, json, with_postgres};

// Ann with folders 1 and 2 and a folder 3 she deleted, and Bob with a folder 4.
fn two_accounts() -> Json {
    let stamp = "1000:0:r_aaaaaaaaaaaa";
    let zeros = "0".repeat(64);
    let folder = |number: usize| {
        format!(
            r#"{{"t": "folder", "id": "f_{number:016}", "life": ["alive", "{stamp}"], "born": "{stamp}",
                "f": {{"name": ["Folder {number}", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}}"#
        )
    };
    let deleted_folder = format!(
        r#"{{"t": "folder", "id": "f_0000000000000003", "life": ["dead", "{stamp}"], "born": "{stamp}", "seq": 1,
            "rc": 100, "ru": 100}}"#
    );
    let scope = |owner: &str| {
        format!(
            r#""acct:{owner}/roadmap": {{"kind": "product", "owner": "{owner}", "state": "alive", "seq": 1,
                "counters": {{}}, "digest": "{zeros}"}}"#
        )
    };

    json(&format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}},
            "accounts": {{"A": {{"name": "Ann"}}, "B": {{"name": "Bob"}}}},
            "scopes": {{{}, {}}},
            "rows": {{"acct:A/roadmap": [{}, {}, {}], "acct:B/roadmap": [{}]}}}}"#,
        scope("A"),
        scope("B"),
        folder(1),
        folder(2),
        deleted_folder,
        folder(4),
    ))
}

// The action as the service holds it, on connections and a clock of its own.
struct Runners {
    store: Arc<PgStore>,
    clock: Arc<MemoryClock>,
    take_node: TakeNode<PgStore, PgAgents, PgBatchWriter>,
}

impl Runners {
    fn new(options: &PgConnectOptions) -> Runners {
        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(6);
        let store = PgStore::new(options.clone(), pool, Arc::clone(binding.registry()));
        let store = Arc::new(store);
        let clock = Arc::new(MemoryClock::new(EpochMs::new(0).unwrap()));

        Runners {
            store: Arc::clone(&store),
            clock: Arc::clone(&clock),
            take_node: TakeNode::new(
                store,
                Arc::clone(binding.codec()),
                PgAgents::new(),
                PgBatchWriter::tables(),
                clock,
            ),
        }
    }

    // The agent's request at `minute`: `ok`, or why it was refused.
    async fn ask(
        &self,
        account: &str,
        id: &str,
        folder: u64,
        kinds: &[&str],
        minute: u64,
    ) -> String {
        self.clock.set(EpochMs::new(minute * 60_000).unwrap());
        let caller = Caller::new(AccountId::new(account), &[Grant::Read]);
        let folder = FolderId::new(&format!("f_{folder:016}")).unwrap();
        let sent = SentAgent::new(
            AgentId::new(id).unwrap(),
            AgentLabel::new("Big laptop").unwrap(),
            ServedKinds::new(folder, kinds).unwrap(),
        );

        match self.take_node.take_node(&caller, &sent).await {
            Ok(()) => "ok".to_owned(),
            Err(failure) => failure.to_string(),
        }
    }

    // Two requests of Ann's that both read before either writes: she is held locked until both wait for her.
    async fn ask_at_once(&self, tables: &PgPool, ids: [&str; 2], minute: u64) -> [String; 2] {
        let epoch = self.store.read().await.unwrap().find_epoch().await.unwrap();
        let ann = EngineAccount::new("A").unwrap();
        let held = self.store.write(&ann, &epoch).await.unwrap();

        let release = async {
            loop {
                let waiting: i64 = sqlx::query_scalar(
                    "select count(*) from pg_locks where locktype = 'advisory' and not granted",
                )
                .fetch_one(tables)
                .await
                .unwrap();
                if waiting == 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            held.rollback().await.unwrap();
        };
        let (first, second, ()) = tokio::join!(
            self.ask("A", ids[0], 1, &["Developer"], minute),
            self.ask("A", ids[1], 1, &["Developer"], minute),
            release,
        );

        [first, second]
    }
}

// Each agent as one line: whose, its id, its folder, its kinds, and in minutes since when it runs and until when.
async fn stored_agents(tables: &PgPool) -> Vec<String> {
    let rows = sqlx::query("select * from roadmap.agents order by owner, id").fetch_all(tables);

    rows.await
        .unwrap()
        .iter()
        .map(|row| {
            let agent = PgAgents::stored_agent(row).unwrap();
            format!(
                "{} {} {} {} {}..{}",
                agent.owner().as_str(),
                agent.id().as_str(),
                agent.served().folder().text(),
                agent.served().names().join("+"),
                agent.running_since().millis() / 60_000,
                agent.lease_ends_at().millis() / 60_000,
            )
        })
        .collect()
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_request_makes_an_agent_and_a_later_one_changes_it_renews_its_lease_and_leaves_the_others()
 {
    with_postgres("take_node", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);

        let made = runners.ask("A", "laptop", 1, &["Developer"], 10).await;
        let bobs = runners.ask("B", "laptop", 4, &["Owner"], 10).await;
        let after_first = stored_agents(tables).await;

        let moved = runners.ask("A", "laptop", 2, &["Developer", "Designer"], 11).await;
        let after_move = stored_agents(tables).await;

        let back = runners.ask("A", "laptop", 2, &["Designer"], 90).await;
        let after_silence = stored_agents(tables).await;

        let deleted_folder = runners.ask("A", "laptop", 3, &["Designer"], 91).await;
        let bobs_folder = runners.ask("A", "desktop", 4, &["Designer"], 91).await;
        let after_refusals = stored_agents(tables).await;

        assert_eq!([made, bobs, moved, back], ["ok"; 4]);
        assert_eq!(
            after_first,
            [
                "A laptop f_0000000000000001 Developer 10..25",
                "B laptop f_0000000000000004 Owner 10..25",
            ]
        );
        assert_eq!(
            after_move,
            [
                "A laptop f_0000000000000002 Designer+Developer 10..26",
                "B laptop f_0000000000000004 Owner 10..25",
            ]
        );
        assert_eq!(
            after_silence,
            [
                "A laptop f_0000000000000002 Designer 90..105",
                "B laptop f_0000000000000004 Owner 10..25",
            ]
        );
        assert_eq!(
            [deleted_folder, bobs_folder],
            [
                "the account holds no folder f_0000000000000003",
                "the account holds no folder f_0000000000000004",
            ]
        );
        assert_eq!(after_refusals, after_silence);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_51st_agent_is_refused_until_one_has_been_silent_for_a_day_and_then_takes_its_place() {
    with_postgres("take_node_most", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        for number in 0..50 {
            let id = format!("a-{number:02}");
            assert_eq!(runners.ask("A", &id, 1, &["Developer"], number).await, "ok");
        }

        let day = 24 * 60;
        let early = runners.ask("A", "newcomer", 1, &["Developer"], day - 1).await;
        let bobs = runners.ask("B", "newcomer", 4, &["Developer"], day - 1).await;
        let on_time = runners.ask("A", "newcomer", 1, &["Developer"], day).await;
        let replaced = runners.ask("A", "a-00", 1, &["Developer"], day).await;

        let ids: Vec<String> = sqlx::query_scalar(
            "select id from roadmap.agents where owner = 'A' order by running_since, id",
        )
        .fetch_all(tables)
        .await
        .unwrap();
        let mut kept: Vec<String> = (1..50).map(|number| format!("a-{number:02}")).collect();
        kept.push("newcomer".to_owned());
        let full =
            "the account has 50 agents, and the longest silent keeps its place for 60000 ms more";
        assert_eq!(
            [early.as_str(), &bobs, &on_time, &replaced],
            [full, "ok", "ok", full]
        );
        assert_eq!(ids, kept);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn two_first_requests_at_once_make_one_agent_of_one_id_and_never_a_51st_of_two() {
    with_postgres("take_node_race", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        for number in 0..48 {
            let id = format!("a-{number:02}");
            assert_eq!(runners.ask("A", &id, 1, &["Developer"], 0).await, "ok");
        }

        let same_id = runners.ask_at_once(tables, ["laptop", "laptop"], 5).await;
        let agents_then = stored_agents(tables).await.len();
        let mut two_ids = runners.ask_at_once(tables, ["desktop", "tablet"], 6).await;
        two_ids.sort();
        let agents_at_last = stored_agents(tables).await.len();

        assert_eq!(same_id, ["ok", "ok"]);
        assert_eq!(agents_then, 49);
        assert_eq!(
            two_ids,
            [
                "ok",
                "the account has 50 agents, and the longest silent keeps its place for 86040000 ms more",
            ]
        );
        assert_eq!(agents_at_last, 50);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_erased_account_s_agents_go_with_it_and_a_request_of_its_runner_s_makes_none_again() {
    with_postgres("take_node_erased", async |stores, tables, options| {
        let seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        runners.ask("A", "laptop", 1, &["Developer"], 10).await;
        runners.ask("A", "desktop", 2, &["Designer"], 10).await;
        runners.ask("B", "laptop", 4, &["Owner"], 10).await;

        let ann = EngineAccount::new("A").unwrap();
        EraseAccount::new(seeded.engine()).close(&ann).await.unwrap();
        let left = stored_agents(tables).await;
        let asked_again = runners.ask("A", "laptop", 1, &["Developer"], 11).await;

        assert_eq!(left, ["B laptop f_0000000000000004 Owner 10..25"]);
        assert_eq!(asked_again, "the account is erased: no write of it opens");
        assert_eq!(stored_agents(tables).await, left);
    })
    .await;
}
