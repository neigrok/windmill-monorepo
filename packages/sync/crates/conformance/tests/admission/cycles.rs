use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sync_core::clock::EpochMs;
use sync_core::errors::JsonError;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Frame;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::TokioRuntime;
use tokio::runtime::{Builder, Runtime};
use tokio::task;
use tokio::time::Instant;

use crate::calls::lock_waiters;
use crate::commands::let_go_at_a_lock_wait;
use crate::database::with_database;
use crate::watched::Watch;
use crate::{ProbeEngine, Unanswered};

pub(crate) fn state() -> &'static str {
    r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
    "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Kate Roe": {"name": "Kate Roe"}},
    "scopes": {
        "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
        "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000bb"},
        "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000",
            "governedBy": "acct:John Doe/probe#board#b_00000001"},
        "tree:b_00000002": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000",
            "governedBy": "acct:Jane Doe/probe#board#b_00000002"},
        "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "tree:b_00000001"},
        "acct:Kate Roe/overlay/b_00000001": {"kind": "overlay", "owner": "Kate Roe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "tree:b_00000001"},
        "acct:John Doe/overlay/b_00000002": {"kind": "overlay", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "tree:b_00000002"}},
    "rows": {
        "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
            "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
        "acct:Jane Doe/probe": [{"t": "board", "id": "b_00000002", "life": ["alive", "2000:0:r_bbbbbbbbbbbb"],
            "born": "2000:0:r_bbbbbbbbbbbb", "seq": 1, "rc": 1000, "ru": 1000}],
        "tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}],
        "tree:b_00000002": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}]}}"#
}

// John's board with Jane's overlay, and Kate, Lee and Mia to overlay it too.
pub(crate) fn four_owners_state() -> &'static str {
    r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
    "accounts": {"John Doe": {"name": "John Doe"}, "Jane Doe": {"name": "Jane Doe"},
        "Kate Roe": {"name": "Kate Roe"}, "Lee Roe": {"name": "Lee Roe"}, "Mia Roe": {"name": "Mia Roe"}},
    "scopes": {
        "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
        "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000",
            "governedBy": "acct:John Doe/probe#board#b_00000001"},
        "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "state": "alive", "seq": 1,
            "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
            "governedBy": "tree:b_00000001"}},
    "rows": {
        "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
            "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
        "tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]},
            "seq": 1, "rc": 1000, "ru": 1000}]}}"#
}

pub(crate) fn board_death(board: &str, actor: &str) -> Result<Json, JsonError> {
    let intent = format!(
        r#"{{"scope": "self/probe", "d": [
            {{"t": "board", "id": "{board}", "born": "2000:0:{actor}", "life": ["dead", null]}}]}}"#
    );
    Json::parse(intent.as_bytes())
}

// Each frame by its kind and scope, a change with its seq, in the order they were published.
pub(crate) fn described(frames: &[Frame]) -> Vec<String> {
    frames
        .iter()
        .map(|frame| match frame {
            Frame::Birth { head } => format!("birth {}", head.key()),
            Frame::Change { head, .. } => format!("change {} at {}", head.key(), head.seq().get()),
            Frame::Death { head } => format!("death {}", head.key()),
            Frame::Erased { account } => format!("erasure of {}", account.as_str()),
        })
        .collect()
}

// The other tasks run until each waits, the paused clock held still while this one keeps yielding.
pub(crate) fn settle(runtime: &Runtime) {
    runtime.block_on(async {
        for _ in 0..1_000 {
            task::yield_now().await;
        }
    });
}

pub(crate) fn ok(seq: Seq) -> Result<Admitted, Unanswered> {
    Ok(Admitted::Answered(IntentResult::Ok {
        seq,
        write: None,
        detail: None,
    }))
}

#[test]
fn two_crossing_deaths_each_reaching_the_others_overlay_both_commit_with_no_lock_timeout() {
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let server = Origin::Server { request: None };
    let started = runtime.block_on(async { Instant::now() });

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("scopes.lock_governed", Arc::clone(&valve));
    let johns = {
        let engine = Arc::clone(&engine);
        let server = server.clone();
        let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
        runtime.spawn(async move { engine.admit(&john, &server, &death).await })
    };
    settle(&runtime);

    let janes = {
        let engine = Arc::clone(&engine);
        let death = board_death("b_00000002", "r_bbbbbbbbbbbb").unwrap();
        runtime.spawn(async move { engine.admit(&jane, &server, &death).await })
    };
    settle(&runtime);
    drop(held);

    let answers = [johns, janes].map(|admission| runtime.block_on(admission).unwrap());
    let elapsed = runtime.block_on(async { started.elapsed() });

    assert_eq!(
        answers,
        [ok(Seq::new(2).unwrap()), ok(Seq::new(2).unwrap())]
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "change acct:John Doe/probe at 2",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
            "change acct:Jane Doe/probe at 2",
            "death acct:John Doe/overlay/b_00000002",
            "death tree:b_00000002",
        ]
    );
}

// Kate's admission waits at 3.4 for the tree John's death holds; in memory, her first call waits.
#[test]
fn a_death_finding_an_overlay_whose_owner_waits_for_the_tree_rolls_back_and_commits_after_it() {
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let kate = AccountId::new("Kate Roe").unwrap();
    let started = runtime.block_on(async { Instant::now() });

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("write", Arc::clone(&valve));
    let kates = {
        let engine = Arc::clone(&engine);
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
        )
        .unwrap();
        runtime.spawn(async move { engine.admit(&kate, &replica, &mark).await })
    };
    settle(&runtime);
    watch.clear();

    let johns = {
        let engine = Arc::clone(&engine);
        let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
        runtime.spawn(async move {
            engine.admit(&john, &Origin::Server { request: None }, &death).await
        })
    };
    settle(&runtime);
    let johns_first_attempt = watch.calls();
    drop(held);

    let answers = [kates, johns].map(|admission| runtime.block_on(admission).unwrap());
    let elapsed = runtime.block_on(async { started.elapsed() });

    assert_eq!(
        johns_first_attempt,
        [
            "write",
            "scopes.lock",
            "rows.lock",
            "meta.find_epoch",
            "scopes.lock",
            "scopes.lock_governed",
            "rollback",
        ]
    );
    assert_eq!(
        answers,
        [ok(Seq::new(2).unwrap()), ok(Seq::new(2).unwrap())]
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "change acct:Kate Roe/overlay/b_00000001 at 2",
            "change acct:John Doe/probe at 2",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
}

// Kate waits in PostgreSQL for the tree row John's death locks; she commits while he stays rolled back.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn over_postgres_a_death_meeting_a_held_owner_frees_the_tree_row_before_it_waits() {
    with_database("cycle_tree_row", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options,
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        let john = AccountId::new("John Doe").unwrap();
        let kate = AccountId::new("Kate Roe").unwrap();

        let before_overlays = Arc::new(tokio::sync::Mutex::new(()));
        let held_before_overlays = Arc::clone(&before_overlays).lock_owned().await;
        watch.pause("scopes.lock_governed", before_overlays);
        let johns = {
            let engine = Arc::clone(&engine);
            let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
            tokio::spawn(async move {
                engine.admit(&john, &Origin::Server { request: None }, &death).await
            })
        };
        watch.reach_pause().await;

        let kates = {
            let engine = Arc::clone(&engine);
            let replica = Origin::Replica {
                replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
                n: IntentNumber::new(1).unwrap(),
            };
            let mark = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "d": [
                    {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
            )
            .unwrap();
            tokio::spawn(async move { engine.admit(&kate, &replica, &mark).await })
        };
        lock_waiters(&pool, 1).await;

        let after_rollback = Arc::new(tokio::sync::Mutex::new(()));
        let held_after_rollback = Arc::clone(&after_rollback).lock_owned().await;
        watch.pause("rolled back", after_rollback);
        drop(held_before_overlays);
        let kates = kates.await.unwrap();
        let calls_while_john_rolls_back = watch.calls();

        drop(held_after_rollback);
        let johns = johns.await.unwrap();

        assert_eq!(
            calls_while_john_rolls_back,
            [
                "write",
                "scopes.lock",
                "rows.lock",
                "meta.find_epoch",
                "scopes.lock",
                "scopes.lock_governed",
                "write",
                "replicas.bind",
                "scopes.find",
                "scopes.lock",
                "rollback",
                "scopes.lock",
                "rows.lock",
                "meta.find_epoch",
                "product.write",
                "commit",
            ]
        );
        assert_eq!(
            [kates, johns],
            [ok(Seq::new(2).unwrap()), ok(Seq::new(2).unwrap())]
        );
        assert_eq!(
            described(&engine.frames()),
            [
                "change acct:Kate Roe/overlay/b_00000001 at 2",
                "change acct:John Doe/probe at 2",
                "death acct:Jane Doe/overlay/b_00000001",
                "death acct:Kate Roe/overlay/b_00000001",
                "death tree:b_00000001",
            ]
        );
    })
    .await;
}

// Two servers share no gate, so row locks alone order an overlay's write and its tree's death.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn over_postgres_an_overlays_write_and_its_trees_death_on_two_servers_each_wait_for_the_other()
 {
    with_database("death_and_overlay", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let first_watch = Arc::new(Watch::default());
        let first_server = ProbeEngine::in_postgres(
            options.clone(),
            state(),
            now,
            &first_watch,
            binding(),
            TokioRuntime::new(),
        );
        let first_server = first_server.await.unwrap();
        let second_watch = Arc::new(Watch::default());
        let second_server = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &second_watch,
            binding(),
            TokioRuntime::new(),
        );
        let second_server = second_server.await.unwrap();
        let server = Origin::Server { request: None };
        let [john, jane, kate] =
            ["John Doe", "Jane Doe", "Kate Roe"].map(|name| AccountId::new(name).unwrap());
        let kates_phone = |n: u64| Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
            n: IntentNumber::new(n).unwrap(),
        };
        let mark = |tree: &str| {
            let mark = format!(
                r#"{{"scope": "self/overlay/{tree}", "d": [
                    {{"t": "mark", "id": "oak", "f": {{"done": [true, "3000:0:r_cccccccccccc"]}}}}]}}"#
            );
            Json::parse(mark.as_bytes()).unwrap()
        };

        let before_commit = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let mark_of_johns = mark("b_00000001");
        let first_of_kates = kates_phone(1);
        let write_first = first_server.admit(&kate, &first_of_kates, &mark_of_johns);
        let death_after = async {
            first_watch.reach_pause().await;
            let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
            second_server.admit(&john, &server, &death).await
        };
        let (written, died, ()) =
            tokio::join!(write_first, death_after, let_go_at_a_lock_wait(&pool, held));
        assert_eq!([written, died], [ok(Seq::new(2).unwrap()), ok(Seq::new(2).unwrap())]);

        let before_commit = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);
        let death = board_death("b_00000002", "r_bbbbbbbbbbbb").unwrap();
        let death_first = first_server.admit(&jane, &server, &death);
        let write_after = async {
            first_watch.reach_pause().await;
            second_server.admit(&kate, &kates_phone(2), &mark("b_00000002")).await
        };
        let (died, refused, ()) =
            tokio::join!(death_first, write_after, let_go_at_a_lock_wait(&pool, held));
        let not_found = IntentResult::Refused(Refusal::new(RefusalCode::NotFound));
        assert_eq!([died, refused], [ok(Seq::new(2).unwrap()), Ok(Admitted::Answered(not_found))]);

        let overlays: Vec<String> = sqlx::query_scalar(
            "select key || ' ' || state || ' at ' || seq from sync.scopes where kind <> 'product' order by key",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            overlays,
            [
                "acct:Jane Doe/overlay/b_00000001 dead at 1",
                "acct:John Doe/overlay/b_00000002 dead at 1",
                "acct:Kate Roe/overlay/b_00000001 dead at 2",
                "tree:b_00000001 dead at 1",
                "tree:b_00000002 dead at 1",
            ]
        );
    })
    .await;
}

// Jane and Kate write overlays of John's eight trees in opposite orders; a deadlock answers transient.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn over_postgres_overlay_writes_racing_the_deaths_of_their_trees_never_deadlock_or_outlive_them()
 {
    with_database("deaths_and_overlays", async |options, pool| {
        let trees: Vec<String> = (1..=8).map(|n| format!("b_0000000{n}")).collect();
        let heads = trees.iter().map(|tree| {
            format!(
                r#""tree:{tree}": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000", "governedBy": "acct:John Doe/probe#board#{tree}"}}"#
            )
        });
        let boards = trees.iter().map(|tree| {
            format!(
                r#"{{"t": "board", "id": "{tree}", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}}"#
            )
        });
        let metas = trees.iter().map(|tree| {
            format!(
                r#""tree:{tree}": [{{"t": "meta", "id": "meta", "f": {{"visibility": ["public", "2500:0:srv"]}}, "seq": 1, "rc": 1000, "ru": 1000}}]"#
            )
        });
        let state = format!(
            r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
                "accounts": {{"Jane Doe": {{"name": "Jane Doe"}}, "John Doe": {{"name": "John Doe"}}, "Kate Roe": {{"name": "Kate Roe"}}}},
                "scopes": {{"acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {{}},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000"}}, {}}},
                "rows": {{"acct:John Doe/probe": [{}], {}}}}}"#,
            heads.collect::<Vec<_>>().join(", "),
            boards.collect::<Vec<_>>().join(", "),
            metas.collect::<Vec<_>>().join(", ")
        );

        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let watch = Arc::new(Watch::default());
        let writers = ProbeEngine::in_postgres(
            options.clone(),
            &state,
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let writers = writers.await.unwrap();
        let closer = ProbeEngine::beside(
            options,
            PgPoolOptions::new(),
            now,
            &watch,
            binding(),
            TokioRuntime::new(),
        );
        let closer = closer.await.unwrap();

        let server = Origin::Server { request: None };
        let marks = async |account: &str, replica: &str, trees: Vec<&String>| {
            let account = AccountId::new(account).unwrap();
            let replica = ReplicaId::new(replica).unwrap();
            let mut answers = BTreeMap::new();
            for (n, tree) in (1..).zip(trees.repeat(6)) {
                let mark = format!(
                    r#"{{"scope": "self/overlay/{tree}", "d": [
                        {{"t": "mark", "id": "oak{n}", "f": {{"done": [true, "3000:0:r_cccccccccccc"]}}}}]}}"#
                );
                let mark = Json::parse(mark.as_bytes()).unwrap();
                let n = IntentNumber::new(n).unwrap();
                let origin = Origin::Replica { replica, n };
                let answer = writers.admit(&account, &origin, &mark).await.unwrap();
                let key = format!("acct:{}/overlay/{tree}", account.as_str());
                answers.entry(key).or_insert_with(Vec::new).push(answer.code().to_string());
            }
            answers
        };
        let deaths = async {
            let john = AccountId::new("John Doe").unwrap();
            let mut answers = Vec::new();
            for tree in &trees {
                let death = board_death(tree, "r_aaaaaaaaaaaa").unwrap();
                answers.push(closer.admit(&john, &server, &death).await.unwrap().code().to_string());
            }
            answers
        };
        let (janes, kates, deaths) = tokio::join!(
            marks(
                "Jane Doe",
                "rp_0000000000000000000000000000000b",
                trees.iter().collect()
            ),
            marks(
                "Kate Roe",
                "rp_0000000000000000000000000000000c",
                trees.iter().rev().collect()
            ),
            deaths
        );

        assert_eq!(deaths, ["ok"; 8]);
        let mut written = Vec::new();
        for (overlay, answers) in janes.iter().chain(&kates) {
            let kept = answers.iter().take_while(|answer| *answer == "ok").count();
            assert!(answers[kept..].iter().all(|answer| answer == "not-found"), "{answers:?}");
            if kept > 0 {
                written.push(format!("{overlay} dead at {kept}"));
            }
        }
        let overlays: Vec<String> = sqlx::query_scalar(
            "select key || ' ' || state || ' at ' || seq from sync.scopes where kind = 'overlay' order by key",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(overlays, written);
    })
    .await;
}

#[test]
fn a_death_rerunning_takes_every_owner_gate_it_learned_first_so_it_waits_there_for_their_next_admission()
 {
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let started = runtime.block_on(async { Instant::now() });
    let paused_mark = |account: &str, replica: &str| {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = runtime.block_on(Arc::clone(&valve).lock_owned());
        watch.pause("write", valve);

        let engine = Arc::clone(&engine);
        let account = AccountId::new(account).unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new(replica).unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_bbbbbbbbbbbb"]}}]}"#,
        )
        .unwrap();
        let admission = runtime.spawn(async move { engine.admit(&account, &replica, &mark).await });
        settle(&runtime);
        (admission, held)
    };

    let (janes, janes_write) = paused_mark("Jane Doe", "rp_0000000000000000000000000000000b");
    let johns = {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
        runtime.spawn(async move {
            engine.admit(&john, &Origin::Server { request: None }, &death).await
        })
    };
    settle(&runtime);

    let (kates, kates_write) = paused_mark("Kate Roe", "rp_0000000000000000000000000000000c");
    drop(janes_write);
    settle(&runtime);
    drop(kates_write);

    let answers = [janes, kates, johns].map(|admission| runtime.block_on(admission).unwrap());
    let elapsed = runtime.block_on(async { started.elapsed() });
    let calls = watch.calls();
    let passes: Vec<&str> = calls
        .into_iter()
        .filter(|call| ["write", "scopes.lock_governed", "commit"].contains(call))
        .collect();

    assert_eq!(
        passes,
        [
            "write",
            "write",
            "scopes.lock_governed",
            "write",
            "commit",
            "commit",
            "write",
            "scopes.lock_governed",
            "commit",
        ]
    );
    assert_eq!(
        answers,
        [
            ok(Seq::new(2).unwrap()),
            ok(Seq::new(2).unwrap()),
            ok(Seq::new(2).unwrap())
        ]
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "change acct:Jane Doe/overlay/b_00000001 at 2",
            "change acct:Kate Roe/overlay/b_00000001 at 2",
            "change acct:John Doe/probe at 2",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
}

// John's death waits out Kate's gate, held by her publishing mark, without Jane's, learned and on a lower stripe.
#[test]
fn a_death_waits_for_a_contended_gate_holding_nothing_so_an_owner_it_learned_goes_on_meanwhile() {
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let started = runtime.block_on(async { Instant::now() });
    let janes_card = |id: &str| {
        let engine = Arc::clone(&engine);
        let jane = AccountId::new("Jane Doe").unwrap();
        let card = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        let card = Json::parse(card.as_bytes()).unwrap();
        runtime.spawn(
            async move { engine.admit(&jane, &Origin::Server { request: None }, &card).await },
        )
    };

    // The stripes are numbered as owners are first asked for: Jane's first card puts hers below Kate's and John's.
    let first_card = runtime.block_on(janes_card("card0001")).unwrap();

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let kates_publication = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("committed", valve);

    let kates = {
        let engine = Arc::clone(&engine);
        let kate = AccountId::new("Kate Roe").unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
        )
        .unwrap();
        runtime.spawn(async move { engine.admit(&kate, &replica, &mark).await })
    };
    settle(&runtime);

    let johns = {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
        runtime.spawn(async move {
            engine.admit(&john, &Origin::Server { request: None }, &death).await
        })
    };
    settle(&runtime);

    let second_card = janes_card("card0002");
    settle(&runtime);
    let finished_while_kate_publishes = second_card.is_finished();
    drop(kates_publication);

    let second_card = runtime.block_on(second_card).unwrap();
    let answers = [kates, johns].map(|admission| runtime.block_on(admission).unwrap());
    let elapsed = runtime.block_on(async { started.elapsed() });

    assert!(finished_while_kate_publishes);
    assert_eq!(
        [first_card, second_card],
        [ok(Seq::new(2).unwrap()), ok(Seq::new(3).unwrap())]
    );
    assert_eq!(
        answers,
        [ok(Seq::new(2).unwrap()), ok(Seq::new(2).unwrap())]
    );
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(
        described(&engine.frames()),
        [
            "change acct:Jane Doe/probe at 2",
            "change acct:Jane Doe/probe at 3",
            "change acct:Kate Roe/overlay/b_00000001 at 2",
            "change acct:John Doe/probe at 2",
            "death acct:Jane Doe/overlay/b_00000001",
            "death acct:Kate Roe/overlay/b_00000001",
            "death tree:b_00000001",
        ]
    );
}

#[test]
fn a_death_meeting_a_new_overlay_owner_at_each_attempt_answers_transient_past_the_bound() {
    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            four_owners_state(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let started = runtime.block_on(async { Instant::now() });
    let mark_committed_unpublished = |account: &str, replica: &str| {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = runtime.block_on(Arc::clone(&valve).lock_owned());
        watch.pause("committed", valve);

        let engine = Arc::clone(&engine);
        let account = AccountId::new(account).unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new(replica).unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let mark = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_bbbbbbbbbbbb"]}}]}"#,
        )
        .unwrap();
        let admission = runtime.spawn(async move { engine.admit(&account, &replica, &mark).await });
        settle(&runtime);
        (admission, held)
    };

    let (janes, janes_publication) =
        mark_committed_unpublished("Jane Doe", "rp_0000000000000000000000000000000b");
    let johns = {
        let engine = Arc::clone(&engine);
        let john = AccountId::new("John Doe").unwrap();
        let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
        runtime.spawn(async move {
            engine.admit(&john, &Origin::Server { request: None }, &death).await
        })
    };
    settle(&runtime);

    let (kates, kates_publication) =
        mark_committed_unpublished("Kate Roe", "rp_0000000000000000000000000000000c");
    drop(janes_publication);
    settle(&runtime);

    let (lees, lees_publication) =
        mark_committed_unpublished("Lee Roe", "rp_0000000000000000000000000000000d");
    drop(kates_publication);
    settle(&runtime);

    let (mias, mias_publication) =
        mark_committed_unpublished("Mia Roe", "rp_0000000000000000000000000000000e");
    drop(lees_publication);
    settle(&runtime);
    drop(mias_publication);

    let marked = [janes, kates, lees, mias].map(|admission| runtime.block_on(admission).unwrap());
    let died = runtime.block_on(johns).unwrap();
    let elapsed = runtime.block_on(async { started.elapsed() });

    let contended = ["Jane Doe", "Kate Roe", "Lee Roe", "Mia Roe"];
    let contended = contended.map(|owner| AccountId::new(owner).unwrap()).to_vec();
    let past_the_bound = StoreFault::Transient(TransientCause::Contended { contended });
    assert_eq!(
        marked,
        [
            ok(Seq::new(2).unwrap()),
            ok(Seq::new(1).unwrap()),
            ok(Seq::new(1).unwrap()),
            ok(Seq::new(1).unwrap())
        ]
    );
    assert_eq!(
        past_the_bound.to_string(),
        "transient contention (4 attempts each met a held owner gate: Jane Doe, Kate Roe, Lee Roe, Mia Roe)"
    );
    assert_eq!(
        died,
        Err(Unanswered::Server(CallError::Transient(past_the_bound)))
    );
    assert_eq!(elapsed, Duration::ZERO);
}
