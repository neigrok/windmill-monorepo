use std::sync::Arc;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey, ScopeRef};
use sync_core::json::Json;
use sync_core::limits::LOCK_TIMEOUT;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{AdapterReport, CallError, StoreFault, TransientCause};
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Frame;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::TokioRuntime;
use tokio::runtime::Builder;
use tokio::task;
use tokio::time::{self, Instant};

use crate::watched::Watch;
use crate::{ProbeEngine, Unanswered};

#[test]
fn one_callers_admissions_take_turns_at_its_owner_gate_across_its_scopes_while_others_pass() {
    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Richard Roe": {"name": "Richard Roe"}},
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
    let gates = engine.engine().gates();
    let john = AccountId::new("John Doe").unwrap();
    let product = ScopeRef::new("self/probe").unwrap();
    let product_of = |account: &AccountId| ScopeKey::new(&product, Some(account)).unwrap();
    let other = ["Jane Doe", "Richard Roe"]
        .map(|name| AccountId::new(name).unwrap())
        .into_iter()
        .find(|other| {
            gates.stripe(other) != gates.stripe(&john)
                && gates.stripe(&product_of(other)) != gates.stripe(&product_of(&john))
        });
    let other = other.unwrap();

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
    let other_caller = runtime.spawn(admit(&other, card("card0002")));
    runtime.block_on(async {
        for _ in 0..100 {
            task::yield_now().await;
        }
    });
    let finished_while_held = [second_scope.is_finished(), other_caller.is_finished()];

    drop(held);
    let results =
        [paused, second_scope, other_caller].map(|admission| runtime.block_on(admission).unwrap());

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

#[test]
fn an_admission_waits_at_the_scope_mutex_another_caller_holds_on_its_scope() {
    let runtime = Builder::new_current_thread().enable_time().build().unwrap();
    let watch = Arc::new(Watch::default());
    let engine = Arc::new(
        ProbeEngine::new(
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Richard Roe": {"name": "Richard Roe"}},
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
    let gates = engine.engine().gates();
    let john = AccountId::new("John Doe").unwrap();
    let other = ["Jane Doe", "Richard Roe"]
        .map(|name| AccountId::new(name).unwrap())
        .into_iter()
        .find(|other| gates.stripe(other) != gates.stripe(&john));
    let other = other.unwrap();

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
    let holding = runtime.spawn(admit(&other));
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
    assert_eq!(finished_while_held, [false, false]);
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
            "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Richard Roe": {"name": "Richard Roe"}},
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
    let gates = engine.engine().gates();
    let john = AccountId::new("John Doe").unwrap();
    let product = ScopeRef::new("self/probe").unwrap();
    let johns_product = ScopeKey::new(&product, Some(&john)).unwrap();
    let overlay = ScopeRef::new("self/overlay/b_00000001").unwrap();
    let reader = ["Jane Doe", "Richard Roe"]
        .map(|name| AccountId::new(name).unwrap())
        .into_iter()
        .find(|reader| {
            let readers_overlay = ScopeKey::new(&overlay, Some(reader)).unwrap();
            gates.stripe(reader) != gates.stripe(&john)
                && gates.stripe(&readers_overlay) != gates.stripe(&johns_product)
        });
    let reader = reader.unwrap();
    let readers_overlay = ScopeKey::new(&overlay, Some(&reader)).unwrap();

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
        let reader = reader.clone();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000b").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        runtime.spawn(async move { engine.admit(&reader, &replica, &mark).await })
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
            Frame::Change { scope, .. } => format!("change {scope}"),
            Frame::Death { scope, tree_owner } => {
                format!("death {scope} gone to {}", tree_owner.as_str())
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
    let attempt = [
        "write",
        "scopes.lock",
        "rows.lock_ids",
        "rows.find_holders",
        "rows.lock",
        "scopes.find",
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
            format!("change {readers_overlay}"),
            "change acct:John Doe/probe".to_string(),
            format!("death {readers_overlay} gone to John Doe"),
            "death tree:b_00000001 gone to John Doe".to_string(),
        ]
    );
}
