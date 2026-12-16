use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sync_core::clock::EpochMs;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::elsewhere::ProbeElsewhere;
use sync_probe::projection::ProbeProjection;
use sync_probe::rules::ProbeRules;
use sync_server::runtimes::TokioRuntime;
use tokio::sync::OwnedMutexGuard;
use tokio::task::JoinHandle;

use crate::ProbeEngine;
use crate::calls::lock_waiters;
use crate::database::with_database;
use crate::pushes::{PhonePush, bookkeeping, push, scored_day};
use crate::watched::{Cut, Injected, Watch};

// One process that serves John's pushes, beside others over the same database.
struct Door {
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

impl Door {
    // The first process, over an empty database it migrates.
    async fn new(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    async fn beside(options: &PgConnectOptions) -> Self {
        let watch = Arc::new(Watch::default());
        let engine = ProbeEngine::beside(
            options.clone(),
            PgPoolOptions::new(),
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let engine = Arc::new(engine.await.unwrap());
        Self { engine, watch }
    }

    fn sends(&self, sent: &PhonePush) -> JoinHandle<String> {
        let engine = Arc::clone(&self.engine);
        let body = sent.body();
        tokio::spawn(async move { push(&engine, &body).await })
    }

    // Holds the store call by this name that comes after `passes` others, until the guard drops.
    async fn held(&self, passes: usize, at: &'static str) -> OwnedMutexGuard<()> {
        let valve = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&valve).lock_owned().await;
        self.watch.pause_after(passes, at, valve);
        held
    }

    async fn stored(&self) -> Vec<String> {
        bookkeeping(&self.engine.dumped().await.unwrap())
    }
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_sent_twice_at_once_to_two_servers_applies_each_intent_once_and_is_answered_alike() {
    with_database("pushed_twice", async |options, pool| {
        let first = Door::new(&options).await;
        let second = Door::beside(&options).await;
        let three_days = PhonePush::new(1, 1..=3, scored_day);

        let held = first.held(2, "commit").await;
        let firsts = first.sends(&three_days);
        first.watch.reach_pause().await;
        let seconds = second.sends(&three_days);
        lock_waiters(&pool, 1).await;
        drop(held);

        let answers = [firsts.await.unwrap(), seconds.await.unwrap()];
        assert_eq!(answers, ["200 lastN 3: 1 ok 1, 2 ok 2, 3 ok 3"; 2]);
        assert_eq!(
            first.stored().await,
            [
                "1 lastN 3: 1 ok 1, 2 ok 2, 3 ok 3",
                "1 2001-01-01",
                "2 2001-01-02",
                "3 2001-01-03",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_replicas_pushing_into_one_scope_at_once_each_take_their_own_seqs_in_order() {
    with_database("two_replicas", async |options, pool| {
        let first = Door::new(&options).await;
        let second = Door::beside(&options).await;

        let held = first.held(2, "commit").await;
        let firsts = first.sends(&PhonePush::new(1, 1..=20, scored_day));
        first.watch.reach_pause().await;
        let seconds = second.sends(&PhonePush::new(2, 1..=20, scored_day));
        lock_waiters(&pool, 1).await;
        drop(held);

        let answers = [firsts.await.unwrap(), seconds.await.unwrap()];
        let seqs = answers.each_ref().map(|answer| {
            let words = answer.split([' ', ',']);
            let seqs = words.clone().zip(words.skip(1)).filter(|(word, _)| *word == "ok");
            seqs.map(|(_, seq)| seq.parse().unwrap()).collect::<Vec<u64>>()
        });
        let [firsts, seconds] = &seqs;
        assert!(firsts.is_sorted() && seconds.is_sorted(), "{answers:?}");
        let mut every_seq = seqs.concat();
        every_seq.sort_unstable();
        assert_eq!(every_seq, (1..=40).collect::<Vec<u64>>());

        let stored = first.stored().await;
        let kept = (1..)
            .zip(&answers)
            .map(|(replica, answer)| answer.replacen("200", &format!("{replica}"), 1));
        assert_eq!(stored[..2], kept.collect::<Vec<String>>());
    })
    .await;
}

// What a gap leaves of the binding it made: the first server answers its 409 while the second one pushes
// as the same replica, at each point the two can cross.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_conflict_takes_back_the_binding_it_made_unless_another_push_has_used_it() {
    with_database("unbound_by_conflict", async |options, pool| {
        let first = Door::new(&options).await;
        let second = Door::beside(&options).await;
        let gap = |replica: u64| PhonePush::new(replica, 2..=2, scored_day);
        let next = |replica: u64| PhonePush::new(replica, 1..=1, scored_day);
        let mut answers = Vec::new();

        let before_the_lock = first.held(0, "replicas.lock").await;
        let conflict = first.sends(&gap(1));
        first.watch.reach_pause().await;
        let admitted = second.sends(&next(1)).await.unwrap();
        drop(before_the_lock);
        answers.push((
            "admitted before the lock",
            conflict.await.unwrap(),
            admitted,
        ));

        let before_the_lock = first.held(0, "replicas.lock").await;
        let conflict = first.sends(&gap(2));
        first.watch.reach_pause().await;
        second.watch.inject(Some(Injected::Fault("rows.lock")));
        let faulted = second.sends(&next(2)).await.unwrap();
        second.watch.inject(None);
        drop(before_the_lock);
        answers.push(("faulted before the lock", conflict.await.unwrap(), faulted));

        let under_the_lock = first.held(1, "commit").await;
        let conflict = first.sends(&gap(3));
        first.watch.reach_pause().await;
        let waiting = second.sends(&next(3));
        lock_waiters(&pool, 1).await;
        drop(under_the_lock);
        answers.push((
            "waiting for the lock",
            conflict.await.unwrap(),
            waiting.await.unwrap(),
        ));

        let before_the_lock = first.held(0, "replicas.lock").await;
        let conflict = first.sends(&gap(4));
        first.watch.reach_pause().await;
        let bound = second.held(1, "write").await;
        let late = second.sends(&next(4));
        second.watch.reach_pause().await;
        drop(before_the_lock);
        let conflict = conflict.await.unwrap();
        drop(bound);
        answers.push(("bound before the lock", conflict, late.await.unwrap()));

        let before_the_lock = first.held(0, "replicas.lock").await;
        let conflict = first.sends(&gap(5));
        first.watch.reach_pause().await;
        let other_gap = second.sends(&gap(5)).await.unwrap();
        drop(before_the_lock);
        answers.push(("a gap before the lock", conflict.await.unwrap(), other_gap));

        let before_the_lock = first.held(0, "replicas.lock").await;
        let conflict = first.sends(&gap(6));
        first.watch.reach_pause().await;
        second.sends(&next(6)).await.unwrap();
        let pruning = PhonePush::new(6, 2..=2, scored_day).acknowledging(1);
        let pruned = second.sends(&pruning).await.unwrap();
        drop(before_the_lock);
        answers.push(("pruned before the lock", conflict.await.unwrap(), pruned));

        let told: Vec<String> = answers
            .iter()
            .map(|(crossed, conflict, beside)| format!("{crossed}: {conflict}, {beside}"))
            .collect();
        assert_eq!(
            told,
            [
                "admitted before the lock: 409 gap, 200 lastN 1: 1 ok 1",
                "faulted before the lock: 409 gap, 200 lastN 0: ; retry 1 in 0",
                "waiting for the lock: 409 gap, 200 lastN 1: 1 ok 2",
                "bound before the lock: 409 gap, 200 lastN 1: 1 ok 3",
                "a gap before the lock: 409 gap, 409 gap",
                "pruned before the lock: 409 gap, 200 lastN 2: 2 ok 5",
            ]
        );
        assert_eq!(
            first.stored().await,
            [
                "1 lastN 1: 1 ok 1",
                "2 lastN 0: 1 faults",
                "3 lastN 1: 1 ok 2",
                "4 lastN 1: 1 ok 3",
                "6 lastN 2: 2 ok 5",
                "1 2001-01-01",
                "2 2003-01-01",
                "3 2004-01-01",
                "4 2006-01-01",
                "5 2006-01-02",
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_intent_a_push_leaves_is_measured_against_what_its_replica_has_admitted_by_then() {
    with_database("left_behind", async |options, _| {
        let first = Door::new(&options).await;
        let second = Door::beside(&options).await;
        let first_and_third = |replica: u64| {
            format!(
                r#"{{"replica": "rp_{replica:032x}", "account": "John Doe", "ackThrough": 0, "intents": [
                    {{"n": 1, "scope": "self/probe", "d": [{}]}},
                    {{"n": 3, "scope": "self/probe", "cmd": {{"name": "probe.capture", "args": {{}}}}}}]}}"#,
                scored_day(replica, 1)
            )
        };

        let before_it_looks = first.held(0, "replicas.lock").await;
        let engine = Arc::clone(&first.engine);
        let filled = first_and_third(1);
        let filled = tokio::spawn(async move { push(&engine, &filled).await });
        first.watch.reach_pause().await;
        second.sends(&PhonePush::new(1, 2..=2, scored_day)).await.unwrap();
        drop(before_it_looks);

        let answers = [
            filled.await.unwrap(),
            push(&first.engine, &first_and_third(2)).await,
        ];
        assert_eq!(answers, ["200 lastN 2: 1 ok 1; retry 3 in 0", "409 gap"]);
        assert_eq!(
            first.stored().await,
            [
                "1 lastN 2: 1 ok 1, 2 ok 2",
                "2 lastN 1: 1 ok 3",
                "1 2001-01-01",
                "2 2001-01-02",
                "3 2002-01-01",
            ]
        );
    })
    .await;
}

// The read of the intent a push leaves, once the account's rows are deleted under it: its binding is gone,
// or another account's phone has taken its id. Neither is told of by what the push bound or admitted.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_that_finds_its_binding_gone_makes_no_other_and_answers_nothing_of_another_accounts()
{
    with_database("binding_gone", async |options, pool| {
        let door = Door::new(&options).await;
        let taken_by_jane = "insert into sync.replicas (id, account, last_n, last_seen)
            values ('rp_00000000000000000000000000000002', 'Jane Doe', 0, 1000)";

        let mut told = Vec::new();
        for (replica, taken) in [(1, ""), (2, taken_by_jane)] {
            door.sends(&PhonePush::new(replica, 1..=1, scored_day)).await.unwrap();
            let day_and_capture = format!(
                r#"{{"replica": "rp_{replica:032x}", "account": "John Doe", "ackThrough": 0, "intents": [
                    {{"n": 1, "scope": "self/probe", "d": [{}]}},
                    {{"n": 2, "scope": "self/probe", "cmd": {{"name": "probe.capture", "args": {{}}}}}}]}}"#,
                scored_day(replica, 1)
            );

            let before_it_looks = door.held(0, "replicas.lock").await;
            let engine = Arc::clone(&door.engine);
            let sent = tokio::spawn(async move { push(&engine, &day_and_capture).await });
            door.watch.reach_pause().await;
            sqlx::raw_sql("delete from sync.results; delete from sync.replicas")
                .execute(&pool)
                .await
                .unwrap();
            sqlx::raw_sql(taken).execute(&pool).await.unwrap();
            drop(before_it_looks);

            let answer = sent.await.unwrap();
            let bound: Vec<String> =
                sqlx::query_scalar("select account || ' at ' || last_n from sync.replicas")
                    .fetch_all(&pool)
                    .await
                    .unwrap();
            told.push(format!("{answer}, leaving {bound:?}"));
        }

        assert_eq!(
            told,
            [
                "409 gap, leaving []",
                r#"409 replica-foreign, leaving ["Jane Doe at 0"]"#,
            ]
        );
    })
    .await;
}

// Each cut falls before or after one store call of the push, and an uncut push says which those are, so
// every machine cuts at the same places.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_cut_off_before_or_after_any_store_call_and_sent_again_applies_each_intent_once() {
    with_database("cut_off", async |options, _| {
        let door = Door::new(&options).await;
        let first_day = |replica: u64| PhonePush::new(replica, 1..=1, scored_day);
        let two_more = |replica: u64| PhonePush::new(replica, 2..=3, scored_day).acknowledging(1);

        door.sends(&first_day(1)).await.unwrap();
        door.watch.clear();
        let mut answers = vec![door.sends(&two_more(1)).await.unwrap()];
        let calls = door.watch.calls();

        let cuts = (1..=calls.len()).flat_map(|nth| [Cut::Before(nth), Cut::After(nth)]);
        let cuts: Vec<Cut> = cuts.collect();
        for (replica, cut) in (2..).zip(&cuts) {
            let first = door.sends(&first_day(replica)).await.unwrap();
            assert_eq!(
                first,
                format!("200 lastN 1: 1 ok {}", 3 * (replica - 1) + 1)
            );

            door.watch.clear();
            let body = two_more(replica).body();
            let answered = door.watch.cut_off(*cut, push(&door.engine, &body)).await;
            assert_eq!(answered, None, "{cut:?} of {calls:?}");

            answers.push(door.sends(&two_more(replica)).await.unwrap());
        }

        let replicas = 1..=1 + 2 * calls.len() as u64;
        let results = replicas.clone().map(|replica| {
            let seq = 3 * (replica - 1);
            format!("lastN 3: 2 ok {}, 3 ok {}", seq + 2, seq + 3)
        });
        let results: Vec<String> = results.collect();
        let answered = results.iter().map(|results| format!("200 {results}"));
        assert_eq!(answers, answered.collect::<Vec<String>>());

        let kept = replicas
            .clone()
            .zip(&results)
            .map(|(replica, results)| format!("{replica:x} {results}"));
        let days = replicas.flat_map(|replica| {
            (1..=3).map(move |n| format!("{} {}-01-0{n}", 3 * (replica - 1) + n, 2000 + replica))
        });
        assert_eq!(
            door.stored().await,
            kept.chain(days).collect::<Vec<String>>()
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_push_cancelled_while_its_commit_is_in_flight_leaves_the_one_sent_again_that_result() {
    with_database("cut_in_flight", async |options, pool| {
        let door = Door::new(&options).await;
        let three_days = PhonePush::new(1, 1..=3, scored_day);
        let held_at_commit = "create function public.wait_at_commit() returns trigger language plpgsql
                set lock_timeout = 0 as
                $$ begin perform pg_advisory_xact_lock_shared(1); return null; end $$;
            create constraint trigger wait_at_commit after insert on sync.results
                deferrable initially deferred for each row execute function public.wait_at_commit();";
        sqlx::raw_sql(held_at_commit).execute(&pool).await.unwrap();

        let mut holder = pool.begin().await.unwrap();
        sqlx::raw_sql("select pg_advisory_xact_lock(1)").execute(&mut *holder).await.unwrap();
        let cancelled = door.sends(&three_days);
        lock_waiters(&pool, 1).await;
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());

        door.watch.clear();
        let again = door.sends(&three_days);
        lock_waiters(&pool, 2).await;
        holder.rollback().await.unwrap();

        assert_eq!(
            again.await.unwrap(),
            "200 lastN 3: 1 ok 1, 2 ok 2, 3 ok 3"
        );
        assert_eq!(
            door.watch.calls()[..7],
            [
                "write",
                "replicas.bind",
                "commit",
                "write",
                "replicas.bind",
                "results.find",
                "rollback",
            ]
        );
        assert_eq!(
            door.stored().await,
            [
                "1 lastN 3: 1 ok 1, 2 ok 2, 3 ok 3",
                "1 2001-01-01",
                "2 2001-01-02",
                "3 2001-01-03",
            ]
        );
    })
    .await;
}
