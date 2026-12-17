use std::future::{Future, ready};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::LOCK_TIMEOUT;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{AdapterReport, CallError, StoreFault, TransientCause};
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Frame;
use sync_server::ports::runtime::{Compute, Runtime};
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::TokioRuntime;
use tokio::runtime::Builder;
use tokio::task;
use tokio::time::{self, Instant};

use crate::reads::four_trees;
use crate::watched::Watch;
use crate::{ProbeEngine, Unanswered, finished};

#[test]
fn one_callers_admissions_take_turns_at_its_owner_gate_across_its_scopes_while_others_pass() {
    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 0, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
            "rows": {"acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("write", Arc::clone(&valve));

    let admit = |account: &AccountId, intent: String| {
        let engine = Arc::clone(&engine);
        let account = account.clone();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        async move { engine.admit(&account, &Origin::Server { request: None }, &intent).await }
    };
    let card = |id: &str| {
        format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        )
    };
    let meta = r#"{"scope": "tree/b_00000001", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Plan", null]}}]}"#.to_string();
    let paused = runtime.spawn(admit(&john, card("card0001")));
    runtime.block_on(task::yield_now());
    let second_scope = runtime.spawn(admit(&john, meta));
    let janes_caller = runtime.spawn(admit(&jane, card("card0002")));
    runtime.block_on(async {
        for _ in 0..100 {
            task::yield_now().await;
        }
    });
    let finished_while_held = [second_scope.is_finished(), janes_caller.is_finished()];

    drop(held);
    let results =
        [paused, second_scope, janes_caller].map(|admission| runtime.block_on(admission).unwrap());

    let ok = |seq: u64| {
        Ok(Admitted::Answered(IntentResult::Ok {
            seq: Seq::new(seq).unwrap(),
            write: None,
            detail: None,
        }))
    };
    assert_eq!(finished_while_held, [false, true]);
    assert_eq!(results, [ok(2), ok(1), ok(1)]);
}

// Only its owner writes a scope, so her gate, held until her admission has published, keeps its frames in seq order.
#[test]
fn an_owners_next_admission_times_out_at_her_gate_while_her_last_one_waits_to_publish() {
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let admit = |id: &str| {
        let engine = Arc::clone(&engine);
        let john = john.clone();
        let card = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        let card = Json::parse(card.as_bytes()).unwrap();
        async move { engine.admit(&john, &Origin::Server { request: None }, &card).await }
    };

    let publication = engine.hold_next_publication();
    let first_admission = admit("card0001");
    let first_thread = thread::spawn(move || {
        Builder::new_current_thread().enable_time().build().unwrap().block_on(first_admission)
    });
    publication.wait_arrival(Duration::from_secs(5));
    watch.clear();

    let runtime = Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    let second = runtime.block_on(admit("card0002"));
    let calls_while_held = watch.calls();

    publication.release();
    let first = first_thread.join().unwrap();
    let third = runtime.block_on(admit("card0003"));

    let frames: Vec<String> = engine
        .frames()
        .iter()
        .map(|frame| match frame {
            Frame::Change { head, .. } => format!("change {} at {}", head.key(), head.seq().get()),
            Frame::Birth { .. } | Frame::Death { .. } | Frame::Erased { .. } => {
                unreachable!("cards only change their scope")
            }
        })
        .collect();

    let ok = |seq: u64| {
        Ok(Admitted::Answered(IntentResult::Ok {
            seq: Seq::new(seq).unwrap(),
            write: None,
            detail: None,
        }))
    };
    let report = AdapterReport::new("gates", "the owner gate of John Doe stayed held past 2s");
    let timeout = StoreFault::Transient(TransientCause::LockTimeout(report));

    assert_eq!(calls_while_held, Vec::<&str>::new());
    assert_eq!(
        [first, second, third],
        [
            ok(1),
            Err(Unanswered::Server(CallError::Transient(timeout))),
            ok(2)
        ]
    );
    assert_eq!(
        frames,
        [
            "change acct:John Doe/probe at 1",
            "change acct:John Doe/probe at 2"
        ]
    );
}

#[test]
fn an_owners_admission_passes_a_strangers_on_his_scope_which_holds_nothing_of_it() {
    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 0, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
            "rows": {"acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("write", Arc::clone(&valve));

    let admit = |account: &AccountId| {
        let engine = Arc::clone(&engine);
        let account = account.clone();
        let intent = Json::parse(
            br#"{"scope": "tree/b_00000001", "d": [{"t": "meta", "id": "meta", "f": {"title": ["Plan", null]}}]}"#,
        )
        .unwrap();
        async move { engine.admit(&account, &Origin::Server { request: None }, &intent).await }
    };
    let holding = runtime.spawn(admit(&jane));
    runtime.block_on(task::yield_now());
    let waiting = runtime.spawn(admit(&john));
    runtime.block_on(async {
        for _ in 0..100 {
            task::yield_now().await;
        }
    });
    let finished_while_held = [holding.is_finished(), waiting.is_finished()];

    drop(held);
    let results = [holding, waiting].map(|admission| runtime.block_on(admission).unwrap());

    let not_found = IntentResult::Refused(Refusal::new(RefusalCode::NotFound));
    let ok = IntentResult::Ok {
        seq: Seq::new(1).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(finished_while_held, [false, true]);
    assert_eq!(
        results,
        [
            Ok(Admitted::Answered(not_found)),
            Ok(Admitted::Answered(ok))
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_gate_held_past_the_lock_timeout_answers_transient_at_the_timeout() {
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = Arc::clone(&valve).lock_owned().await;
    watch.pause("write", Arc::clone(&valve));

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };
    let card = |id: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };
    let paused = {
        let engine = Arc::clone(&engine);
        let john = john.clone();
        let origin = origin.clone();
        let intent = card("card0001");
        tokio::spawn(async move { engine.admit(&john, &origin, &intent).await })
    };
    task::yield_now().await;

    let started = Instant::now();
    let timed_out = engine.admit(&john, &origin, &card("card0002")).await;
    let waited = started.elapsed();

    drop(held);
    let paused = paused.await.unwrap();

    let report = AdapterReport::new("gates", "the owner gate of John Doe stayed held past 2s");
    let timeout = StoreFault::Transient(TransientCause::LockTimeout(report));
    let ok = IntentResult::Ok {
        seq: Seq::new(1).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(
        timed_out,
        Err(Unanswered::Server(CallError::Transient(timeout)))
    );
    assert_eq!(waited, LOCK_TIMEOUT);
    assert_eq!(paused, Ok(Admitted::Answered(ok)));
}

#[test]
fn a_death_finding_an_overlay_whose_owner_has_committed_but_not_published_restarts_after_it_and_publishes_after_its_frame()
 {
    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                    "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"}},
            "rows": {
                "acct:John Doe/probe": [
                    {"t": "board", "id": "b_00000001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                        "born": "2000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
                "tree:b_00000001": [{"t": "meta", "id": "meta", "f": {"visibility": ["public", "2500:0:srv"]},
                    "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        )
        .unwrap(),
    );
    let john = AccountId::new("John Doe").unwrap();
    let overlay = ScopeRef::new("self/overlay/b_00000001").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let janes_overlay = ScopeKey::new(&overlay, Some(&jane)).unwrap();

    let settle_after = |call: &'static str| {
        runtime.block_on(async {
            for _ in 0..1_000 {
                if watch.calls().contains(&call) {
                    break;
                }
                time::sleep(Duration::from_millis(1)).await;
            }
            time::sleep(Duration::from_millis(20)).await;
        });
    };

    let valve = Arc::new(tokio::sync::Mutex::new(()));
    let held = runtime.block_on(Arc::clone(&valve).lock_owned());
    watch.pause("committed", Arc::clone(&valve));
    let mark = Json::parse(
        br#"{"scope": "self/overlay/b_00000001", "d": [
            {"t": "mark", "id": "oak", "f": {"done": [true, "1000:0:r_bbbbbbbbbbbb"]}}]}"#,
    )
    .unwrap();
    let marked = {
        let engine = Arc::clone(&engine);
        let jane = jane.clone();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000b").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        runtime.spawn(async move { engine.admit(&jane, &replica, &mark).await })
    };
    settle_after("commit");
    watch.clear();

    let board_death = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "board", "id": "b_00000001", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["dead", null]}]}"#,
    )
    .unwrap();
    let killed = {
        let engine = Arc::clone(&engine);
        let john = john.clone();
        runtime.spawn(async move {
            engine.admit(&john, &Origin::Server { request: None }, &board_death).await
        })
    };
    settle_after("scopes.lock_governed");
    let finished_while_held = [marked.is_finished(), killed.is_finished()];
    let calls_while_held = watch.calls();
    watch.clear();

    drop(held);
    let results = [marked, killed].map(|admission| runtime.block_on(admission).unwrap());
    let calls_after = watch.calls();

    let frames: Vec<String> = engine
        .frames()
        .iter()
        .map(|frame| match frame {
            Frame::Birth { head } => format!("birth {}", head.key()),
            Frame::Change { head, .. } => format!("change {}", head.key()),
            Frame::Death { head } => format!("death {}", head.key()),
            Frame::Erased { account } => format!("erasure of {}", account.as_str()),
        })
        .collect();
    let ok = |seq: u64| {
        Ok(Admitted::Answered(IntentResult::Ok {
            seq: Seq::new(seq).unwrap(),
            write: None,
            detail: None,
        }))
    };
    let attempt = [
        "write",
        "scopes.lock",
        "rows.lock",
        "meta.find_epoch",
        "scopes.lock",
        "scopes.lock_governed",
    ];
    assert_eq!(finished_while_held, [false, false]);
    assert_eq!(
        calls_while_held,
        [attempt.as_slice(), &["rollback"]].concat()
    );
    assert_eq!(
        calls_after,
        [attempt.as_slice(), &["product.write", "commit"]].concat()
    );
    assert_eq!(results, [ok(1), ok(2)]);
    assert_eq!(
        frames,
        [
            format!("change {janes_overlay}"),
            "change acct:John Doe/probe".to_string(),
            format!("death {janes_overlay}"),
            "death tree:b_00000001".to_string(),
        ]
    );
}

// A runtime that runs each piece of work where it is asked for, and counts the pieces it is handed.
struct CountingRuntime {
    handed: Arc<AtomicUsize>,
}

impl Runtime for CountingRuntime {
    fn compute<W: Compute>(
        &self,
        work: W,
    ) -> impl Future<Output = Result<W::Output, StoreFault>> + Send {
        self.handed.fetch_add(1, Ordering::SeqCst);
        ready(Ok(work.compute()))
    }
}

#[test]
fn a_join_pass_that_merges_a_text_goes_to_the_runtime_and_one_that_merges_none_stays_on_the_loop() {
    let handed = Arc::new(AtomicUsize::new(0));
    let runtime = CountingRuntime {
        handed: Arc::clone(&handed),
    };
    let engine = ProbeEngine::new(
        &four_trees(),
        EpochMs::new(1_000_000).unwrap(),
        &Arc::new(Watch::default()),
        ProbeBinding::new().unwrap().into_binding(),
        runtime,
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let replica = |n: u64| Origin::Replica {
        replica: ReplicaId::new(&format!("rp_{}", "a".repeat(32))).unwrap(),
        n: IntentNumber::new(n).unwrap(),
    };
    let marked = |delta: &str| {
        let intent = format!(r#"{{"scope": "self/overlay/b_00000004", "d": [{delta}]}}"#);
        Json::parse(intent.as_bytes()).unwrap()
    };

    let done =
        marked(r#"{"t": "mark", "id": "oak", "f": {"done": [true, "1000:0:r_aaaaaaaaaaaa"]}}"#);
    let done = finished(engine.admit(&john, &replica(1), &done));
    let handed_for_done = handed.load(Ordering::SeqCst);

    let memo = marked(
        r#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Big task", "base": {"text": ""}}}}"#,
    );
    let memo = finished(engine.admit(&john, &replica(2), &memo));
    let handed_for_memo = handed.load(Ordering::SeqCst);

    let results: Vec<String> = [done, memo]
        .iter()
        .map(|admitted| Canonical::new(&admitted.as_ref().unwrap().to_json()).as_str().to_string())
        .collect();
    assert_eq!(results, [r#"{"s":"ok","seq":2}"#, r#"{"s":"ok","seq":3}"#]);
    assert_eq!([handed_for_done, handed_for_memo], [0, 1]);
}
