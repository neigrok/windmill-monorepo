use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeKey, ScopeRef};
use sync_core::json::Json;
use sync_core::limits::LOCK_TIMEOUT;
use sync_core::seq::Seq;
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{AdapterReport, AdmitError, StoreFault, TransientCause};
use sync_server::ports::product::Origin;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::TokioRuntime;
use tokio::runtime::Builder;
use tokio::task;
use tokio::time::Instant;

use crate::ProbeEngine;
use crate::watched::Watch;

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
    assert_eq!(timed_out, Err(AdmitError::Transient(timeout)));
    assert_eq!(waited, LOCK_TIMEOUT);
    assert_eq!(paused, Ok(Admitted::Answered(ok)));
}
