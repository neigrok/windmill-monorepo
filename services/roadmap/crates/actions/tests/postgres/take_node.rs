use std::future::Future;
use std::sync::Arc;

use actions::errors::TakeFailure;
use actions::take_node::{TakeNode, Takes};
use binding::binding::RoadmapBinding;
use futures_util::future::join_all;
use product_roadmap::agents::agent::{SentAgent, ServedKinds};
use product_roadmap::agents::assignments::AgentSteps;
use product_roadmap::ids::{AccountId, AgentId, FolderId};
use product_roadmap::plans::planned::{Caller, Grant};
use product_roadmap::values::AgentLabel;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use storage::agents::PgAgents;
use storage::assignments::PgAssignments;
use storage::batch::PgBatchWriter;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_postgres::store::PgStore;
use sync_server::actions::erase_account::EraseAccount;
use sync_server::ports::store::{ReadTransaction, Store, WriteTransaction};

use crate::support::{admit_as, engine, json, wait_for_locked, with_postgres};

// Ann with folders 1 and 2, a folder 3 she deleted, and 25 steps a developer could work in folder 1; Bob with a folder 4.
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

    let alive = format!(
        r#""life": ["alive", "{stamp}"], "born": "{stamp}", "seq": 1, "rc": 100, "ru": 100"#
    );
    let steps: Vec<String> = (1..=25)
        .map(|number| {
            format!(
                r#"{{"t": "node", "id": "step-{number:02}", {alive}, "f": {{"label": ["Task {number}", "{stamp}"],
                    "color": ["olive", "{stamp}"], "ord": ["a0", "{stamp}"]}}}}"#
            )
        })
        .collect();
    let steps = steps.join(", ");

    json(&format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 3000, "counter": 0}},
            "accounts": {{"A": {{"name": "Ann"}}, "B": {{"name": "Bob"}}}},
            "scopes": {{{}, {},
                "tree:t_0000000000000001": {{"kind": "tree", "owner": "A", "state": "alive", "seq": 1,
                    "counters": {{"node": 25, "kind": 1}}, "digest": "{zeros}",
                    "governedBy": "acct:A/roadmap#tree#t_0000000000000001"}},
                "acct:A/overlay/t_0000000000000001": {{"kind": "overlay", "owner": "A", "state": "alive", "seq": 1,
                    "counters": {{}}, "digest": "{zeros}", "governedBy": "tree:t_0000000000000001"}}}},
            "rows": {{
                "acct:A/roadmap": [{}, {}, {},
                    {{"t": "tree", "id": "t_0000000000000001", {alive},
                      "f": {{"folder": ["f_0000000000000001", "{stamp}"]}}}}],
                "acct:B/roadmap": [{}],
                "tree:t_0000000000000001": [
                    {{"t": "meta", "id": "meta", "f": {{"title": ["Big roadmap", "{stamp}"]}}, "seq": 1, "rc": 100, "ru": 100}},
                    {{"t": "kind", "id": "build", {alive}, "f": {{"hue": ["olive", "{stamp}"],
                      "label": ["Developer", "{stamp}"], "description": ["", "{stamp}"], "ord": ["a0", "{stamp}"]}}}},
                    {steps}]}}}}"#,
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
    take_node: TakeNode<PgStore, PgAgents, PgAssignments, PgBatchWriter>,
}

impl Runners {
    fn new(options: &PgConnectOptions) -> Runners {
        let binding = RoadmapBinding::new().unwrap();
        let pool = PgPoolOptions::new().max_connections(12);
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
                PgAssignments::new(),
                PgBatchWriter::tables(),
                clock,
            ),
        }
    }

    async fn send(
        &self,
        account: &str,
        id: &str,
        folder: u64,
        kinds: &[&str],
        ready: bool,
    ) -> Result<AgentSteps, TakeFailure> {
        let caller = Caller::new(AccountId::new(account), &[Grant::Read]);
        let sent = SentAgent::new(
            AgentId::new(id).unwrap(),
            AgentLabel::new("Big laptop").unwrap(),
            ServedKinds::new(FolderId::derived(folder), kinds).unwrap(),
        );

        self.take_node.take_node(&caller, &sent, ready).await
    }

    // A request at `minute` of an agent that is not ready: `ok`, or why not, after `busy` where it is to be sent again.
    async fn ask(
        &self,
        account: &str,
        id: &str,
        folder: u64,
        kinds: &[&str],
        minute: u64,
    ) -> String {
        self.clock.set(EpochMs::new(minute * 60_000).unwrap());

        match self.send(account, id, folder, kinds, false).await {
            Ok(_) => "ok".to_owned(),
            Err(failure) if failure.is_transient() => format!("busy: {failure}"),
            Err(failure) => failure.to_string(),
        }
    }

    // The step a ready agent of Ann's that serves her folder 1 is told to work on: `none` where there is no more.
    async fn take(&self, id: &str, kinds: &[&str]) -> String {
        let steps = self.send("A", id, 1, kinds, true).await.unwrap();

        steps.next().map_or("none", |place| place.step().as_str()).to_owned()
    }

    // Requests of Ann's that all read before any writes: she is held locked until every one waits for her.
    async fn at_once(
        &self,
        tables: &PgPool,
        requests: Vec<impl Future<Output = String>>,
    ) -> Vec<String> {
        let epoch = self.store.read().await.unwrap().find_epoch().await.unwrap();
        let ann = EngineAccount::new("A").unwrap();
        let held = self.store.write(&ann, &epoch).await.unwrap();

        let waiting = requests.len() as i64;
        let release = async {
            wait_for_locked(tables, waiting).await;
            held.rollback().await.unwrap();
        };
        let (answers, ()) = tokio::join!(join_all(requests), release);

        answers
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

// Who took what: the agent and the step, in the steps' order.
async fn stored_assignments(tables: &PgPool) -> Vec<String> {
    sqlx::query_scalar("select agent || ' ' || step from roadmap.assignments order by step")
        .fetch_all(tables)
        .await
        .unwrap()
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
async fn a_51st_agent_is_refused_until_one_is_silent_for_a_day_and_then_takes_its_place_and_step() {
    with_postgres("take_node_most", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        assert_eq!(runners.take("a-00", &["Developer"]).await, "step-01");
        for number in 1..50 {
            let id = format!("a-{number:02}");
            assert_eq!(runners.ask("A", &id, 1, &["Developer"], number).await, "ok");
        }

        let day = 24 * 60;
        let early = runners.ask("A", "newcomer", 1, &["Developer"], day - 1).await;
        let bobs = runners.ask("B", "newcomer", 4, &["Developer"], day).await;
        let on_time = runners.take("newcomer", &["Developer"]).await;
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
            [full, "ok", "step-01", full]
        );
        assert_eq!(ids, kept);
        assert_eq!(stored_assignments(tables).await, ["newcomer step-01"]);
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

        let developer = ["Developer"];
        let same_id = ["laptop", "laptop"].map(|id| runners.ask("A", id, 1, &developer, 5));
        let same_id = runners.at_once(tables, same_id.into()).await;
        let agents_then = stored_agents(tables).await.len();
        let two_ids = ["desktop", "tablet"].map(|id| runners.ask("A", id, 1, &developer, 6));
        let mut two_ids = runners.at_once(tables, two_ids.into()).await;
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
        runners.ask("A", "desktop", 2, &["Designer"], 10).await;
        runners.ask("B", "laptop", 4, &["Owner"], 10).await;
        let taken = runners.take("laptop", &["Developer"]).await;
        let held = stored_assignments(tables).await;

        let ann = EngineAccount::new("A").unwrap();
        EraseAccount::new(seeded.engine()).close(&ann).await.unwrap();
        let left = stored_agents(tables).await;
        let held_after = stored_assignments(tables).await;
        let asked_again = runners.ask("A", "laptop", 1, &["Developer"], 11).await;

        assert_eq!(taken, "step-01");
        assert_eq!(held, ["laptop step-01"]);
        assert_eq!(held_after, [""; 0]);
        assert_eq!(left, ["B laptop f_0000000000000004 Owner 10..25"]);
        assert_eq!(asked_again, "the account is erased: no write of it opens");
        assert_eq!(stored_agents(tables).await, left);
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn ten_agents_that_ask_at_once_get_a_step_each_the_same_one_again_and_the_next_once_it_is_done()
 {
    with_postgres("take_node_ten", async |stores, tables, options| {
        let seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        let ids: Vec<String> = (0..10).map(|number| format!("a-{number}")).collect();
        let ask_all = async || {
            let requests = ids.iter().map(|id| runners.take(id, &["Developer"])).collect();
            runners.at_once(tables, requests).await
        };

        let mut handed = Vec::new();
        let mut handed_again = Vec::new();
        for round in 1..=3 {
            let steps = ask_all().await;
            handed_again.push(ask_all().await == steps);

            let stamp = format!("{}:0:r_aaaaaaaaaaaa", 2000 * round);
            let mark = format!(
                r#"{{"mark": [{{"status": "complete", "outOfOrder": false}}, "{stamp}"]}}"#
            );
            let done: Vec<String> = steps
                .iter()
                .filter(|step| *step != "none")
                .map(|step| format!(r#"{{"t": "progress", "id": "{step}", "f": {mark}}}"#))
                .collect();
            let done = format!(
                r#"{{"scope": "self/overlay/t_0000000000000001", "d": [{}]}}"#,
                done.join(", ")
            );
            admit_as(&seeded, "A", &json(&done)).await;

            let mut steps = steps;
            steps.sort();
            handed.push(steps.join(" "));
        }

        assert_eq!(
            handed,
            [
                "step-01 step-02 step-03 step-04 step-05 step-06 step-07 step-08 step-09 step-10",
                "step-11 step-12 step-13 step-14 step-15 step-16 step-17 step-18 step-19 step-20",
                "none none none none none step-21 step-22 step-23 step-24 step-25",
            ]
        );
        assert_eq!(handed_again, [true; 3]);
    })
    .await;
}

// Desktop served developers, then designers, so its step may go to laptop. It turns back just as laptop asks.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_agent_that_turns_back_to_its_step_as_another_takes_it_never_shares_it() {
    with_postgres("take_node_turns_back", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        let took = runners.take("desktop", &["Developer"]).await;
        let turned = runners.take("desktop", &["Designer"]).await;

        let requests = ["desktop", "laptop"].map(|id| runners.take(id, &["Developer"]));
        let mut steps = runners.at_once(tables, requests.into()).await;
        steps.sort();

        assert_eq!([took.as_str(), &turned], ["step-01", "none"]);
        assert_eq!(steps, ["step-01", "step-02"]);
        assert_eq!(stored_assignments(tables).await.len(), 2);
    })
    .await;
}

// Tablet takes `step-02` a minute before the dead laptop's lease ends, and nine others ask at the minute it does.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_dead_agent_s_step_goes_to_one_of_nine_as_its_lease_ends_and_it_starts_again_on_another()
{
    with_postgres("take_node_dead", async |stores, tables, options| {
        let _seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        let developer = ["Developer"];
        let others: Vec<String> = (0..9).map(|number| format!("a-{number}")).collect();

        let laptops = runners.take("laptop", &developer).await;
        for minute in 9..=14 {
            for id in others.iter().map(String::as_str).chain(["tablet"]) {
                assert_eq!(runners.ask("A", id, 1, &developer, minute).await, "ok");
            }
        }
        let before_it_ends = runners.take("tablet", &developer).await;

        runners.clock.set(EpochMs::new(15 * 60_000).unwrap());
        let requests = others.iter().map(|id| runners.take(id, &developer)).collect();
        let mut as_it_ends = runners.at_once(tables, requests).await;
        as_it_ends.sort();
        let laptops_next = runners.take("laptop", &developer).await;

        assert_eq!([laptops.as_str(), &before_it_ends], ["step-01", "step-02"]);
        assert_eq!(
            as_it_ends,
            [
                "step-01", "step-03", "step-04", "step-05", "step-06", "step-07", "step-08",
                "step-09", "step-10",
            ]
        );
        assert_eq!(laptops_next, "step-11");
        assert_eq!(stored_assignments(tables).await.len(), 11);
    })
    .await;
}

// The first has finished its step. It asks from minute 66 and looks for another at 70, as the others first ask again.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn of_ten_agents_that_were_silent_together_for_an_hour_none_is_handed_another_s_step() {
    with_postgres("take_node_slept", async |stores, _, options| {
        let seeded = engine(stores, &two_accounts()).await;
        let runners = Runners::new(options);
        let ids: Vec<String> = (0..10).map(|number| format!("a-{number}")).collect();
        let take_all = async || {
            let mut steps = Vec::new();
            for id in &ids {
                steps.push(runners.take(id, &["Developer"]).await);
            }
            steps
        };

        for minute in 0..=6 {
            for id in &ids {
                assert_eq!(runners.ask("A", id, 1, &["Developer"], minute).await, "ok");
            }
        }
        let taken = take_all().await;
        let done = r#"{"scope": "self/overlay/t_0000000000000001", "d": [{"t": "progress", "id": "step-01",
            "f": {"mark": [{"status": "complete", "outOfOrder": false}, "2000:0:r_aaaaaaaaaaaa"]}}]}"#;
        admit_as(&seeded, "A", &json(done)).await;
        for minute in 66..=69 {
            assert_eq!(runners.ask("A", "a-0", 1, &["Developer"], minute).await, "ok");
        }
        runners.clock.set(EpochMs::new(70 * 60_000).unwrap());
        let awake = take_all().await;

        let mut kept = taken.clone();
        kept[0] = "step-11".to_owned();
        assert_eq!(
            taken,
            [
                "step-01", "step-02", "step-03", "step-04", "step-05", "step-06", "step-07",
                "step-08", "step-09", "step-10",
            ]
        );
        assert_eq!(awake, kept);
    })
    .await;
}
