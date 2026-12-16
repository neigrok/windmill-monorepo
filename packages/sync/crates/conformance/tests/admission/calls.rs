use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::publisher::Frame;
use sync_server::runtimes::TokioRuntime;
use tokio::sync::OwnedMutexGuard;
use tokio::task::JoinHandle;

use crate::ProbeEngine;
use crate::database::with_database;
use crate::watched::{Injected, Watch};

// One process that calls a tool adding cards, beside others over the same database.
struct Caller {
    engine: Arc<
        ProbeEngine<
            PgStore,
            ProbeRules,
            ProbeCommands,
            ProbeInverses,
            ProbeElsewhere,
            ProbeProjection,
            TokioRuntime,
        >,
    >,
    watch: Arc<Watch>,
}

impl Caller {
    // The first process, over an empty database it migrates.
    async fn new(options: &PgConnectOptions, now: u64) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
                "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(now).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    async fn beside(options: &PgConnectOptions, now: u64) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::beside(
            options.clone(),
            PgPoolOptions::new(),
            EpochMs::new(now).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    // The account's call of `add_cards`, one admit per card, answered as text.
    fn adds(&self, account: &str, request: &str, cards: &[&str]) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let account = AccountId::new(account).unwrap();
        let request = request.to_string();
        let named = cards.iter().map(|card| Json::String((*card).into()));
        let args = Json::Array(named.collect());
        let intents: Vec<Json> = cards
            .iter()
            .map(|card| {
                let intent = format!(
                    r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{card}", "born": null,
                        "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
                );
                Json::parse(intent.as_bytes()).unwrap()
            })
            .collect();

        tokio::spawn(async move {
            let (first, later) = intents.split_first().unwrap();
            let first = InOrder::new(FixedIntent::new(first));
            let admits = later.iter().map(FixedIntent::new).fold(first, InOrder::then);
            let called =
                engine.engine().call(&account, Some(&request), "add_cards", &args, &admits);
            match called.await {
                Ok(answer) => Canonical::new(&answer.to_json()).as_str().to_string(),
                Err(error) => error.to_string(),
            }
        })
    }

    // Holds the store call by this name that comes after `passes` others, until the guard drops.
    async fn held(&self, passes: usize, at: &'static str) -> OwnedMutexGuard<()> {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause_after(passes, at, valve);
        held
    }

    // Every card by scope and seq, stamped when, then every request with its lease, result and parts.
    async fn stored(&self) -> Vec<String> {
        let state = self.engine.dumped().await.unwrap();
        let state = Json::parse(state.as_bytes()).unwrap();
        let text = |value: &Json, name: &str| match value.get(name) {
            Some(Json::String(text)) => text.to_string(),
            Some(value) => Canonical::new(value).as_str().to_string(),
            None => "none".to_string(),
        };
        let section = |name: &str| match state.get(name) {
            Some(section) => section.as_object().unwrap().members().to_vec(),
            None => Vec::new(),
        };

        let rows = section("rows").into_iter().flat_map(|(scope, rows)| {
            let rows = rows.as_array().unwrap().to_vec();
            rows.into_iter().map(move |row| {
                let [id, seq, rc] = ["id", "seq", "rc"].map(|name| text(&row, name));
                format!("{scope} {seq}: {id} of {rc}")
            })
        });
        let requests = section("requests").into_iter().flat_map(|(account, requests)| {
            let requests = requests.as_array().unwrap().to_vec();
            requests.into_iter().map(move |request| {
                let [id, state, started_at] =
                    ["requestId", "state", "startedAt"].map(|name| text(&request, name));
                let parts = request.get("parts").unwrap().as_array().unwrap().iter();
                let parts: Vec<String> = parts
                    .map(|part| format!("{} {}", text(part, "k"), text(part, "result")))
                    .collect();
                let result = text(&request, "result");
                let parts = parts.join(", ");
                format!("{account} {id} {state} since {started_at}: {result} of parts {parts}")
            })
        });
        rows.chain(requests).collect()
    }

    fn published(&self) -> Vec<String> {
        let frames = self.engine.frames();
        let published = frames.iter().map(|frame| match frame {
            Frame::Birth { head } => format!("{} born", head.key()),
            Frame::Change { head, .. } => format!("{} at {}", head.key(), head.seq().get()),
            Frame::Death { head } => format!("{} dead", head.key()),
            Frame::Erased { account } => format!("{} erased", account.as_str()),
        });
        published.collect()
    }
}

pub(crate) fn canonical(state: &str) -> String {
    Canonical::new(&Json::parse(state.as_bytes()).unwrap()).as_str().to_string()
}

// Returns once this many of the database's sessions wait for a lock.
pub(crate) async fn lock_waiters(pool: &PgPool, waiters: i64) {
    let count_waiters = "select count(*) from pg_stat_activity
                   where datname = current_database() and wait_event_type = 'Lock'";
    let waited = async {
        while sqlx::query_scalar::<_, i64>(count_waiters).fetch_one(pool).await.unwrap() < waiters {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), waited).await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_callers_racing_one_fresh_request_run_it_once() {
    with_database("calls_fresh_race", async |options, pool| {
        let winner = Caller::new(&options, 1_000_000).await;
        let racer = Caller::beside(&options, 1_000_001).await;

        let before_first_commit = winner.held(0, "commit").await;
        let won = winner.adds("John Doe", "Original request", &["card0001", "card0002"]);
        winner.watch.reach_pause().await;
        let raced = racer.adds("John Doe", "Original request", &["card0001", "card0002"]);
        lock_waiters(&pool, 1).await;

        let after_first_commit = winner.held(0, "committed").await;
        drop(before_first_commit);
        let raced = raced.await.unwrap();
        drop(after_first_commit);
        let won = won.await.unwrap();

        let repeated = racer.adds("John Doe", "Original request", &["card0001", "card0002"]);
        let repeated = repeated.await.unwrap();
        let other = racer.adds("John Doe", "Original request", &["card0003"]).await.unwrap();

        let running = r#"{"code":"request-running","s":"refused"}"#;
        let conflict = r#"{"code":"request-conflict","s":"refused"}"#;
        assert_eq!(won, r#"{"s":"ok","seq":2}"#);
        assert_eq!([raced, repeated, other], [running, won.as_str(), conflict]);
        assert_eq!(
            winner.published(),
            ["acct:John Doe/probe at 1", "acct:John Doe/probe at 2"]
        );
        assert_eq!(racer.published(), Vec::<String>::new());
        assert_eq!(
            racer.engine.dumped().await.unwrap(),
            canonical(
                r#"{"epoch": "ep-1", "clock": {"ms": 1, "counter": 0},
                    "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
                    "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2,
                        "counters": {"card": 2}, "digest": "a28dffdec2d04240c651586358cb4439bfc3a9090a3dc14b42bfd7dc568dfc08"}},
                    "rows": {"acct:John Doe/probe": [
                        {"t": "card", "id": "card0001", "born": "1000000:0:srv", "life": ["alive", "1000000:0:srv"],
                         "f": {"title": ["Big task", "1000000:0:srv"]}, "seq": 1, "rc": 1000000, "ru": 1000000},
                        {"t": "card", "id": "card0002", "born": "1000000:1:srv", "life": ["alive", "1000000:1:srv"],
                         "f": {"title": ["Big task", "1000000:1:srv"]}, "seq": 2, "rc": 1000000, "ru": 1000000}]},
                    "requests": {"John Doe": [{"requestId": "Original request",
                        "digest": "602c10417b2a6c4e3aa4e8fbdc37e096d4e7364709801aadb75ee38d03956ba0",
                        "state": "done", "result": {"s": "ok", "seq": 2}, "startedAt": 1000000,
                        "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}, {"k": 2, "result": {"s": "ok", "seq": 2}}]}]}}"#
            )
        );
    })
    .await;
}

// Both replay part 1 and neither has written: the first to run part 2 takes the lease.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn of_two_callers_resuming_one_lapsed_request_the_second_to_run_a_part_is_told_it_is_running()
{
    with_database("calls_resume_race", async |options, _pool| {
        let cards = ["card0001", "card0002"];
        let dead = Caller::new(&options, 1_000_000).await;
        let _never_dropped = dead.held(0, "committed").await;
        let call = dead.adds("John Doe", "Original request", &cards);
        dead.watch.reach_pause().await;
        call.abort();
        let _aborted = call.await;

        let slow = Caller::beside(&options, 1_060_000).await;
        let quick = Caller::beside(&options, 1_060_000).await;
        let before_second_part = slow.held(1, "write").await;
        let told_running = slow.adds("John Doe", "Original request", &cards);
        slow.watch.reach_pause().await;
        let after_second_part = quick.held(0, "committed").await;
        let taken_over = quick.adds("John Doe", "Original request", &cards);
        quick.watch.reach_pause().await;
        drop(before_second_part);
        let told_running = told_running.await.unwrap();
        drop(after_second_part);
        let taken_over = taken_over.await.unwrap();

        assert_eq!(told_running, r#"{"code":"request-running","s":"refused"}"#);
        assert_eq!(taken_over, r#"{"s":"ok","seq":2}"#);
        assert_eq!(slow.published(), Vec::<String>::new());
        assert_eq!(quick.published(), ["acct:John Doe/probe at 2"]);
        assert_eq!(
            quick.stored().await,
            [
                "acct:John Doe/probe 1: card0001 of 1000000",
                "acct:John Doe/probe 2: card0002 of 1060000",
                r#"John Doe Original request done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            ]
        );
    })
    .await;
}

// The first holder stalls after part 1; the next one takes its lease and is storing part 2 when the
// first wakes, waits for the request and goes on from there.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_holder_waking_past_its_lease_replays_what_the_next_one_ran_and_no_part_runs_twice() {
    with_database("calls_lapsed_race", async |options, pool| {
        let cards = ["card0001", "card0002", "card0003"];
        let stalled = Caller::new(&options, 1_000_000).await;
        let after_first_part = stalled.held(0, "committed").await;
        let woken = stalled.adds("John Doe", "Original request", &cards);
        stalled.watch.reach_pause().await;

        let next = Caller::beside(&options, 1_060_000).await;
        let before_second_commit = next.held(0, "commit").await;
        let taken_over = next.adds("John Doe", "Original request", &cards);
        next.watch.reach_pause().await;
        drop(after_first_part);
        lock_waiters(&pool, 1).await;

        let after_second_part = next.held(0, "committed").await;
        drop(before_second_commit);
        next.watch.reach_pause().await;
        let after_third_part = stalled.held(0, "committed").await;
        stalled.watch.reach_pause().await;
        drop(after_second_part);
        let taken_over = taken_over.await.unwrap();
        drop(after_third_part);
        let woken = woken.await.unwrap();

        let third = r#"{"s":"ok","seq":3}"#;
        assert_eq!([taken_over, woken], [third, third]);
        assert_eq!(
            stalled.published(),
            ["acct:John Doe/probe at 1", "acct:John Doe/probe at 3"]
        );
        assert_eq!(next.published(), ["acct:John Doe/probe at 2"]);
        assert_eq!(
            next.engine.dumped().await.unwrap(),
            canonical(
                r#"{"epoch": "ep-1", "clock": {"ms": 1060000, "counter": 0},
                    "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
                    "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 3,
                        "counters": {"card": 3}, "digest": "f8a06a6bbf4dc772b6d2d46b6a9144141c654bfc510148ad5d898fa69a14de62"}},
                    "rows": {"acct:John Doe/probe": [
                        {"t": "card", "id": "card0001", "born": "1000000:0:srv", "life": ["alive", "1000000:0:srv"],
                         "f": {"title": ["Big task", "1000000:0:srv"]}, "seq": 1, "rc": 1000000, "ru": 1000000},
                        {"t": "card", "id": "card0002", "born": "1060000:0:srv", "life": ["alive", "1060000:0:srv"],
                         "f": {"title": ["Big task", "1060000:0:srv"]}, "seq": 2, "rc": 1060000, "ru": 1060000},
                        {"t": "card", "id": "card0003", "born": "1000000:1:srv", "life": ["alive", "1000000:1:srv"],
                         "f": {"title": ["Big task", "1000000:1:srv"]}, "seq": 3, "rc": 1000000, "ru": 1000000}]},
                    "requests": {"John Doe": [{"requestId": "Original request",
                        "digest": "4bf95fcd0b866a399d6dd2d55b6080f79a577d44e95d96489e4dd407e1f06605",
                        "state": "done", "result": {"s": "ok", "seq": 3}, "startedAt": 1060000,
                        "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}, {"k": 2, "result": {"s": "ok", "seq": 2}},
                            {"k": 3, "result": {"s": "ok", "seq": 3}}]}]}}"#
            )
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_holder_waking_to_a_request_it_lost_runs_nothing_more_and_takes_the_answer_it_finds() {
    with_database("calls_lost_request", async |options, pool| {
        let first = Caller::new(&options, 1_000_000).await;
        let next = Caller::beside(&options, 1_060_000).await;

        let after_first_part = first.held(0, "committed").await;
        let finished_by_next = first.adds("John Doe", "finished", &["card0001", "card0002"]);
        first.watch.reach_pause().await;
        let finished = next.adds("John Doe", "finished", &["card0001", "card0002"]).await.unwrap();
        drop(after_first_part);
        let finished_by_next = finished_by_next.await.unwrap();

        let after_first_part = first.held(0, "committed").await;
        let gone = first.adds("Jane Doe", "gone", &["card0003", "card0004"]);
        first.watch.reach_pause().await;
        sqlx::query("delete from sync.requests where request_id = 'gone'")
            .execute(&pool)
            .await
            .unwrap();
        drop(after_first_part);
        let gone = gone.await.unwrap();

        let after_first_part = first.held(0, "committed").await;
        let reused = first.adds("Jane Doe", "reused", &["card0005", "card0006"]);
        first.watch.reach_pause().await;
        sqlx::query("delete from sync.requests where request_id = 'reused'")
            .execute(&pool)
            .await
            .unwrap();
        let new_owner = next.adds("Jane Doe", "reused", &["card0007"]).await.unwrap();
        drop(after_first_part);
        let reused = reused.await.unwrap();

        assert_eq!([finished, finished_by_next], [r#"{"s":"ok","seq":2}"#; 2]);
        assert_eq!([gone, reused], [r#"{"code":"internal","s":"refused"}"#; 2]);
        assert_eq!(new_owner, r#"{"s":"ok","seq":3}"#);
        assert_eq!(
            first.published(),
            ["acct:John Doe/probe at 1", "acct:Jane Doe/probe at 1", "acct:Jane Doe/probe at 2"]
        );
        assert_eq!(
            next.published(),
            ["acct:John Doe/probe at 2", "acct:Jane Doe/probe at 3"]
        );
        assert_eq!(
            next.stored().await,
            [
                "acct:Jane Doe/probe 1: card0003 of 1000000",
                "acct:Jane Doe/probe 2: card0005 of 1000000",
                "acct:Jane Doe/probe 3: card0007 of 1060000",
                "acct:John Doe/probe 1: card0001 of 1000000",
                "acct:John Doe/probe 2: card0002 of 1060000",
                r#"Jane Doe reused done since 1060000: {"s":"ok","seq":3} of parts 1 {"s":"ok","seq":3}"#,
                r#"John Doe finished done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            ]
        );
    })
    .await;
}

// One process dies after part 1 and one after its last part; each resumed call replays what stands, then
// finds its row gone, as an erased account leaves it, before part 2 or before its last write.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_resumed_call_whose_request_is_gone_runs_and_writes_nothing_more() {
    with_database("calls_resumed_gone", async |options, pool| {
        let dead = Caller::new(&options, 1_000_000).await;
        let resumed = Caller::beside(&options, 1_060_000).await;

        let resumed_answer = async |parts: usize, account: &str, cards: &[&str]| {
            let _never_dropped = dead.held(parts - 1, "committed").await;
            let call = dead.adds(account, "Original request", cards);
            dead.watch.reach_pause().await;
            call.abort();
            let _aborted = call.await;

            let after_last_replay = resumed.held(parts - 1, "rolled back").await;
            let call = resumed.adds(account, "Original request", cards);
            resumed.watch.reach_pause().await;
            sqlx::query("delete from sync.requests").execute(&pool).await.unwrap();
            drop(after_last_replay);
            call.await.unwrap()
        };
        let before_a_part = resumed_answer(1, "John Doe", &["card0001", "card0002"]).await;
        let before_its_last_write = resumed_answer(2, "Jane Doe", &["card0003", "card0004"]).await;

        assert_eq!(before_a_part, r#"{"code":"internal","s":"refused"}"#);
        assert_eq!(before_its_last_write, r#"{"s":"ok","seq":2}"#);
        assert_eq!(resumed.published(), Vec::<String>::new());
        assert_eq!(
            resumed.stored().await,
            [
                "acct:Jane Doe/probe 1: card0003 of 1000000",
                "acct:Jane Doe/probe 2: card0004 of 1000000",
                "acct:John Doe/probe 1: card0001 of 1000000",
            ]
        );
    })
    .await;
}

// The first holder's part 2 faults, and the next one stores that part before the fault is stored.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_fault_that_meets_the_part_another_caller_stored_replays_it_and_ends_nothing() {
    with_database("calls_fault_overtaken", async |options, pool| {
        let cards = ["card0001", "card0002", "card0003"];
        let first = Caller::new(&options, 1_000_000).await;
        let after_first_part = first.held(0, "committed").await;
        let faulted = first.adds("John Doe", "Original request", &cards);
        first.watch.reach_pause().await;
        first.watch.inject(Some(Injected::FaultOnce("scopes.lock")));
        let before_its_fault_is_stored = first.held(0, "rolled back").await;
        drop(after_first_part);
        first.watch.reach_pause().await;

        let next = Caller::beside(&options, 1_060_000).await;
        let before_second_commit = next.held(0, "commit").await;
        let taken_over = next.adds("John Doe", "Original request", &cards);
        next.watch.reach_pause().await;
        drop(before_its_fault_is_stored);
        lock_waiters(&pool, 1).await;

        let after_second_part = next.held(0, "committed").await;
        drop(before_second_commit);
        let faulted = faulted.await.unwrap();
        drop(after_second_part);
        let taken_over = taken_over.await.unwrap();

        assert_eq!([faulted, taken_over], [r#"{"s":"ok","seq":3}"#; 2]);
        assert_eq!(
            first.published(),
            ["acct:John Doe/probe at 1", "acct:John Doe/probe at 3"]
        );
        assert_eq!(next.published(), ["acct:John Doe/probe at 2"]);
        assert_eq!(
            next.stored().await,
            [
                "acct:John Doe/probe 1: card0001 of 1000000",
                "acct:John Doe/probe 2: card0002 of 1060000",
                "acct:John Doe/probe 3: card0003 of 1000000",
                r#"John Doe Original request done since 1060000: {"s":"ok","seq":3} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}, 3 {"s":"ok","seq":3}"#,
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_accounts_naming_one_request_id_run_their_own_calls_without_waiting() {
    with_database("calls_two_accounts", async |options, _pool| {
        let johns = Caller::new(&options, 1_000_000).await;
        let janes = Caller::beside(&options, 1_000_000).await;

        let before_commit = johns.held(0, "commit").await;
        let john = johns.adds("John Doe", "Original request", &["card0001"]);
        johns.watch.reach_pause().await;
        let jane = janes.adds("Jane Doe", "Original request", &["card0002"]).await.unwrap();
        drop(before_commit);
        let john = john.await.unwrap();

        assert_eq!([john, jane], [r#"{"s":"ok","seq":1}"#; 2]);
        assert_eq!(johns.published(), ["acct:John Doe/probe at 1"]);
        assert_eq!(janes.published(), ["acct:Jane Doe/probe at 1"]);
        assert_eq!(
            janes.stored().await,
            [
                "acct:Jane Doe/probe 1: card0002 of 1000000",
                "acct:John Doe/probe 1: card0001 of 1000000",
                r#"Jane Doe Original request done since 1000000: {"s":"ok","seq":1} of parts 1 {"s":"ok","seq":1}"#,
                r#"John Doe Original request done since 1000000: {"s":"ok","seq":1} of parts 1 {"s":"ok","seq":1}"#,
            ]
        );
    })
    .await;
}

// The process dies before or after each of a two-card call's three commits, and two others repeat the
// call, one within the lease and one past it. Only a death between a commit and its frame loses one.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_call_dead_at_any_commit_is_finished_by_its_next_caller_past_the_lease_with_each_part_once()
 {
    let points = [
        (0, "commit"),
        (0, "committed"),
        (1, "commit"),
        (1, "committed"),
        (2, "commit"),
        (2, "committed"),
    ];
    let mut told = Vec::new();
    for (passes, at) in points {
        let database = format!("calls_dead_{at}_{passes}");
        with_database(&database, async |options, _pool| {
            let dead = Caller::new(&options, 1_000_000).await;
            let _never_dropped = dead.held(passes, at).await;
            let call = dead.adds("John Doe", "Original request", &["card0001", "card0002"]);
            dead.watch.reach_pause().await;
            call.abort();
            let _aborted = call.await;

            let next = Caller::beside(&options, 1_059_999).await;
            let within = next.adds("John Doe", "Original request", &["card0001", "card0002"]);
            let within = within.await.unwrap();
            let later = Caller::beside(&options, 1_060_000).await;
            let past = later.adds("John Doe", "Original request", &["card0001", "card0002"]);
            let past = past.await.unwrap();

            told.push(format!("{at} {passes}: {within} then {past}"));
            let published = [&dead, &next, &later].map(Caller::published);
            told.push(format!("published {published:?}"));
            told.extend(later.stored().await);
        })
        .await;
    }

    assert_eq!(
        told,
        [
            r#"commit 0: {"s":"ok","seq":2} then {"s":"ok","seq":2}"#,
            r#"published [[], ["acct:John Doe/probe at 1", "acct:John Doe/probe at 2"], []]"#,
            "acct:John Doe/probe 1: card0001 of 1059999",
            "acct:John Doe/probe 2: card0002 of 1059999",
            r#"John Doe Original request done since 1059999: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            r#"committed 0: {"code":"request-running","s":"refused"} then {"s":"ok","seq":2}"#,
            r#"published [[], [], ["acct:John Doe/probe at 2"]]"#,
            "acct:John Doe/probe 1: card0001 of 1000000",
            "acct:John Doe/probe 2: card0002 of 1060000",
            r#"John Doe Original request done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            r#"commit 1: {"code":"request-running","s":"refused"} then {"s":"ok","seq":2}"#,
            r#"published [["acct:John Doe/probe at 1"], [], ["acct:John Doe/probe at 2"]]"#,
            "acct:John Doe/probe 1: card0001 of 1000000",
            "acct:John Doe/probe 2: card0002 of 1060000",
            r#"John Doe Original request done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            r#"committed 1: {"code":"request-running","s":"refused"} then {"s":"ok","seq":2}"#,
            r#"published [["acct:John Doe/probe at 1"], [], []]"#,
            "acct:John Doe/probe 1: card0001 of 1000000",
            "acct:John Doe/probe 2: card0002 of 1000000",
            r#"John Doe Original request done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            r#"commit 2: {"code":"request-running","s":"refused"} then {"s":"ok","seq":2}"#,
            r#"published [["acct:John Doe/probe at 1", "acct:John Doe/probe at 2"], [], []]"#,
            "acct:John Doe/probe 1: card0001 of 1000000",
            "acct:John Doe/probe 2: card0002 of 1000000",
            r#"John Doe Original request done since 1060000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
            r#"committed 2: {"s":"ok","seq":2} then {"s":"ok","seq":2}"#,
            r#"published [["acct:John Doe/probe at 1", "acct:John Doe/probe at 2"], [], []]"#,
            "acct:John Doe/probe 1: card0001 of 1000000",
            "acct:John Doe/probe 2: card0002 of 1000000",
            r#"John Doe Original request done since 1000000: {"s":"ok","seq":2} of parts 1 {"s":"ok","seq":1}, 2 {"s":"ok","seq":2}"#,
        ]
    );
}

// Its parts are written: telling the caller anything else would have it repeat them under another id.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_call_whose_request_is_lost_before_its_last_write_answers_its_result_and_writes_nothing()
{
    with_database("calls_lost_last_write", async |options, pool| {
        let first = Caller::new(&options, 1_000_000).await;
        let next = Caller::beside(&options, 1_060_000).await;

        let after_last_part = first.held(0, "committed").await;
        let gone = first.adds("John Doe", "gone", &["card0001"]);
        first.watch.reach_pause().await;
        sqlx::query("delete from sync.requests where request_id = 'gone'")
            .execute(&pool)
            .await
            .unwrap();
        drop(after_last_part);
        let gone = gone.await.unwrap();

        let after_last_part = first.held(0, "committed").await;
        let reused = first.adds("John Doe", "reused", &["card0002"]);
        first.watch.reach_pause().await;
        sqlx::query("delete from sync.requests where request_id = 'reused'")
            .execute(&pool)
            .await
            .unwrap();
        let new_owner = next.adds("John Doe", "reused", &["card0003"]).await.unwrap();
        drop(after_last_part);
        let reused = reused.await.unwrap();

        assert_eq!(gone, r#"{"s":"ok","seq":1}"#);
        assert_eq!(reused, r#"{"s":"ok","seq":2}"#);
        assert_eq!(new_owner, r#"{"s":"ok","seq":3}"#);
        assert_eq!(
            next.stored().await,
            [
                "acct:John Doe/probe 1: card0001 of 1000000",
                "acct:John Doe/probe 2: card0002 of 1000000",
                "acct:John Doe/probe 3: card0003 of 1060000",
                r#"John Doe reused done since 1060000: {"s":"ok","seq":3} of parts 1 {"s":"ok","seq":3}"#,
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_call_whose_last_write_fails_still_answers_and_the_same_call_later_writes_that_answer() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();
    let card = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    let admits = InOrder::new(FixedIntent::new(&card));

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause_after(1, "commit", valve);
    let request = Some("Original request");
    let (answered, ()) = tokio::join!(
        engine.engine().call(&john, request, "add_card", &args, &admits),
        async {
            watch.reach_pause().await;
            watch.inject(Some(Injected::Transient("commit")));
            drop(held);
        }
    );
    watch.inject(None);
    let unfinished = engine.dumped().unwrap();

    let later = ProbeEngine::new(
        &unfinished,
        EpochMs::new(1_060_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();
    let replayed = later.engine().call(&john, request, "add_card", &args, &admits).await;
    let finished = later.dumped().unwrap();

    let answer = r#"{"s":"ok","seq":1}"#;
    let running = r#""startedAt":1000000,"state":"running""#;
    let done = r#""result":{"s":"ok","seq":1},"startedAt":1060000,"state":"done""#;
    let answers = [answered, replayed].map(|answered| {
        let answered = answered.unwrap().to_json();
        Canonical::new(&answered).as_str().to_string()
    });
    assert_eq!(answers, [answer, answer]);
    assert_eq!(unfinished.replace(running, done), finished);
    assert_ne!(unfinished, finished);
}

#[tokio::test(flavor = "current_thread")]
async fn a_call_stopped_at_a_later_admit_says_the_parts_before_it_stand_and_goes_on_from_them_later()
 {
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();
    let card = |id: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let [first, second] = [card("card0001"), card("card0002")];
    let admits = InOrder::new(FixedIntent::new(&first)).then(FixedIntent::new(&second));

    let mut told = Vec::new();
    for failure in [Injected::Transient("commit"), Injected::Fault("commit")] {
        let watch = Arc::new(Watch::default());
        let engine_at = |state: &str, now: u64| {
            ProbeEngine::new(
                state,
                EpochMs::new(now).unwrap(),
                &watch,
                ProbeBinding::new().unwrap().into_binding(),
                TokioRuntime::new(),
            )
            .unwrap()
        };
        let empty = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
        let engine = engine_at(empty, 1_000_000);

        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let after_first_part = Arc::clone(&valve).lock_owned().await;
        watch.pause("committed", valve);
        let request = Some("Original request");
        let (stopped, ()) = tokio::join!(
            engine.engine().call(&john, request, "add_cards", &args, &admits),
            async {
                watch.reach_pause().await;
                watch.inject(Some(failure));
                drop(after_first_part);
            }
        );
        watch.inject(None);
        told.push(stopped.unwrap_err().to_string());

        let later = engine_at(&engine.dumped().unwrap(), 1_060_000);
        let resumed = later.engine().call(&john, request, "add_cards", &args, &admits).await;
        let frames = [engine.frames().len(), later.frames().len()];
        let resumed = Canonical::new(&resumed.unwrap().to_json()).as_str().to_string();
        told.push(format!("{resumed} after {frames:?} frames"));
    }

    assert_eq!(
        told,
        [
            "an admit of the call failed, and those before it stand: transient deadlock (watched: a deadlock injected at commit)",
            r#"{"s":"ok","seq":2} after [1, 1] frames"#,
            "an admit of the call faulted, and those before it stand: fault: statement timeout (watched: a timeout injected at commit); recording the fault failed too: fault: statement timeout (watched: a timeout injected at commit)",
            r#"{"s":"ok","seq":2} after [1, 1] frames"#,
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn each_admit_of_a_call_reads_its_own_time_and_renews_the_lease_at_it() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(b"{}").unwrap();
    let day = |day: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "day", "id": "{day}", "life": ["alive", null],
                "f": {{"score": [5, null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let [first, second] = [day("2000-01-01"), day("2000-01-02")];
    let admits = InOrder::new(FixedIntent::new(&first)).then(FixedIntent::new(&second));

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause("committed", valve);
    let (called, ()) = tokio::join!(
        engine.engine().call(
            &john,
            Some("Original request"),
            "score_days",
            &args,
            &admits
        ),
        async {
            watch.reach_pause().await;
            engine.wall().set(EpochMs::new(1_050_000).unwrap());
            drop(held);
        }
    );

    let dumped = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let rows = dumped.get("rows").and_then(|rows| rows.get("acct:John Doe/probe")).unwrap();
    let admitted_at: Vec<Option<&Json>> =
        rows.as_array().unwrap().iter().map(|row| row.get("rc")).collect();
    let requests = dumped.get("requests").and_then(|requests| requests.get("John Doe")).unwrap();
    let started_at = requests.as_array().unwrap()[0].get("startedAt");
    let [early, late] = ["1000000", "1050000"].map(|ms| Json::parse(ms.as_bytes()).unwrap());
    assert!(called.is_ok());
    assert_eq!(admitted_at, [Some(&early), Some(&late)]);
    assert_eq!(started_at, Some(&late));
}

#[tokio::test(flavor = "current_thread")]
async fn a_calls_scoped_command_answers_its_request_again_with_the_same_receipt_and_writes_nothing()
{
    let watch = Arc::new(Watch::default());
    let engine_at = |state: &str, now: u64| {
        ProbeEngine::new(
            state,
            EpochMs::new(now).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap()
    };
    let engine = engine_at(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        1_000_000,
    );

    let john = AccountId::new("John Doe").unwrap();
    let args = Json::parse(br#"{"parent": "b_0000000a", "child": "b_0000000b"}"#).unwrap();
    let branch = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "board", "id": "b_0000000a", "born": null, "life": ["alive", null]}],
            "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000a", "child": "b_0000000b", "title": "Plan"}}}"#,
    )
    .unwrap();
    let admits = InOrder::new(FixedIntent::new(&branch));
    let request = Some("Original request");

    let answered = engine.engine().call(&john, request, "branch", &args, &admits).await;
    let after_first = engine.dumped().unwrap();
    let later = engine_at(&after_first, 2_000_000);
    let replayed = later.engine().call(&john, request, "branch", &args, &admits).await;

    let [answered, replayed] = [answered, replayed]
        .map(|called| Canonical::new(&called.unwrap().to_json()).as_str().to_string());
    assert_eq!(
        answered,
        canonical(
            r#"{"s": "ok", "seq": 1,
                "write": [{"t": "board", "id": "b_0000000b", "born": "1000000:0:srv"}],
                "detail": {"command": {"created": true}, "windmillKit": {"v": 1, "effects": [
                    {"scope": "self/probe", "beforeSeq": 0, "seq": 1, "rows": [
                        {"t": "board", "id": "b_0000000a", "beforeRowSeq": null, "rowSeq": 1, "slots": [
                        {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}},
                        {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}}]},
                        {"t": "board", "id": "b_0000000b", "beforeRowSeq": null, "rowSeq": 1, "slots": [
                        {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}},
                        {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}}]}]},
                    {"scope": "tree/b_0000000a", "beforeSeq": null, "seq": 1, "rows": [
                        {"t": "meta", "id": "meta", "beforeRowSeq": null, "rowSeq": 1, "slots": [
                            {"slot": {"kind": "field", "name": "title"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}}]}]},
                    {"scope": "tree/b_0000000b", "beforeSeq": null, "seq": 1, "rows": [
                        {"t": "meta", "id": "meta", "beforeRowSeq": null, "rowSeq": 1, "slots": [
                            {"slot": {"kind": "field", "name": "title"}, "version": {"kind": "stamp", "stamp": "1000000:0:srv"}}]}]}]}}}"#
        )
    );
    assert_eq!(replayed, answered);
    assert_eq!(later.dumped().unwrap(), after_first);
    assert!(later.frames().is_empty());
}
