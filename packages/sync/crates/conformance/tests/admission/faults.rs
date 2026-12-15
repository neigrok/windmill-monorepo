use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{
    AdapterReport, AdmitError, CallError, FaultCause, FaultCount, StoreFault, TransientCause,
};
use sync_server::ports::product::Origin;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::{InlineRuntime, TokioRuntime};

use crate::cycles::{board_death, ok, state};
use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, Unanswered, finished};

#[test]
fn a_transient_failure_before_the_intent_is_taken_rolls_back_and_records_nothing() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let before = engine.dumped().unwrap();
    watch.inject(Some(Injected::Transient("replicas.bind")));

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let intent = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let admitted = finished(engine.admit(&john, &origin, &intent));

    let report = AdapterReport::new("watched", "a deadlock injected at replicas.bind");
    let transient = StoreFault::Transient(TransientCause::Deadlock(report));
    assert_eq!(
        admitted,
        Err(Unanswered::Replica(AdmitError::Transient(transient)))
    );
    assert_eq!(engine.dumped().unwrap(), before);
    assert_eq!(watch.calls(), ["write", "replicas.bind", "rollback"]);
}

#[test]
fn a_replica_fault_is_counted_until_the_kth_answers_refused_internal_for_good() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    watch.inject(Some(Injected::Fault("rows.lock")));

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let intent = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let attempts: Vec<Result<Admitted, Unanswered>> =
        (0..4).map(|_| finished(engine.admit(&john, &origin, &intent))).collect();

    let fault = || {
        let report = AdapterReport::new("watched", "a timeout injected at rows.lock");
        StoreFault::Fault(FaultCause::StatementTimeout(report))
    };
    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    let stored = Json::parse(br#"{"code": "internal", "s": "refused"}"#).unwrap();
    assert_eq!(
        attempts,
        [
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(1),
            })),
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(2),
            })),
            Ok(Admitted::Answered(refused)),
            Ok(Admitted::Stored(stored)),
        ]
    );

    let state = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let bookkeeping = [state.get("replicas"), state.get("results")].map(|section| {
        let section = section.cloned().unwrap_or(Json::Null);
        sync_core::jcs::Canonical::new(&section).as_str().to_string()
    });
    assert_eq!(
        bookkeeping,
        [
            r#"{"rp_0000000000000000000000000000000a":{"account":"John Doe","lastN":1}}"#,
            r#"{"rp_0000000000000000000000000000000a":[{"digest":"d642ce76f38ce3558760fbccb5b155650220be9db914f1f39cf435a15f91b227","faults":3,"n":1,"result":{"code":"internal","s":"refused"}}]}"#,
        ]
    );
}

#[test]
fn a_server_origin_fault_is_refused_internal_at_its_first_fault() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let before = engine.dumped().unwrap();
    watch.inject(Some(Injected::Fault("rows.lock")));

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };
    let intent = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    let admitted = finished(engine.admit(&john, &origin, &intent));

    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(admitted, Ok(Admitted::Answered(refused)));
    assert_eq!(engine.dumped().unwrap(), before);
    assert_eq!(
        watch.calls(),
        [
            "write",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "rollback",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_transient_rollback_at_contention_answers_transient_while_the_owner_commits() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    );
    let engine = Arc::new(engine.unwrap());
    let john = AccountId::new("John Doe").unwrap();
    let kate = AccountId::new("Kate Roe").unwrap();

    let before_kates_write = Arc::new(tokio::sync::Mutex::new(()));
    let held_kates_write = Arc::clone(&before_kates_write).lock_owned().await;
    watch.pause("write", before_kates_write);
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
    while watch.calls().is_empty() {
        tokio::task::yield_now().await;
    }

    watch.inject(Some(Injected::Transient("rollback")));
    let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
    let johns = engine.admit(&john, &Origin::Server { request: None }, &death).await;
    let calls_while_kate_waits = watch.calls();

    drop(held_kates_write);
    let kates = kates.await.unwrap();

    let report = AdapterReport::new("watched", "a deadlock injected at rollback");
    let transient = StoreFault::Transient(TransientCause::Deadlock(report));
    assert_eq!(
        [johns, kates],
        [
            Err(Unanswered::Server(CallError::Transient(transient))),
            ok(Seq::new(2).unwrap())
        ]
    );
    assert_eq!(
        calls_while_kate_waits,
        [
            "write",
            "write",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "scopes.find",
            "meta.find_epoch",
            "scopes.lock",
            "scopes.lock_governed",
            "rollback",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_faulted_rollback_at_contention_refuses_a_server_origin_internal() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    );
    let engine = Arc::new(engine.unwrap());
    let john = AccountId::new("John Doe").unwrap();
    let kate = AccountId::new("Kate Roe").unwrap();

    let before_kates_write = Arc::new(tokio::sync::Mutex::new(()));
    let held_kates_write = Arc::clone(&before_kates_write).lock_owned().await;
    watch.pause("write", before_kates_write);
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
    while watch.calls().is_empty() {
        tokio::task::yield_now().await;
    }

    watch.inject(Some(Injected::Fault("rollback")));
    let death = board_death("b_00000001", "r_aaaaaaaaaaaa").unwrap();
    let johns = engine.admit(&john, &Origin::Server { request: None }, &death).await;
    let calls_while_kate_waits = watch.calls();

    drop(held_kates_write);
    let kates = kates.await.unwrap();

    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(
        [johns, kates],
        [Ok(Admitted::Answered(refused)), ok(Seq::new(2).unwrap())]
    );
    assert_eq!(
        calls_while_kate_waits,
        [
            "write",
            "write",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "scopes.find",
            "meta.find_epoch",
            "scopes.lock",
            "scopes.lock_governed",
            "rollback",
        ]
    );
}

#[test]
fn a_refusal_whose_rollback_fails_is_still_answered_and_stored() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    watch.inject(Some(Injected::Fault("rollback")));

    let kate = AccountId::new("Kate Roe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let missing_tree = Json::parse(
        br#"{"scope": "self/overlay/b_00000009", "d": [
            {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
    )
    .unwrap();
    let admitted = finished(engine.admit(&kate, &origin, &missing_tree));

    let not_found = IntentResult::Refused(Refusal::new(RefusalCode::NotFound));
    assert_eq!(admitted, Ok(Admitted::Answered(not_found)));
    assert_eq!(
        watch.calls(),
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "scopes.lock",
            "rollback",
            "write",
            "replicas.bind",
            "commit",
        ]
    );

    let state = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let results = state.get("results").cloned().unwrap_or(Json::Null);
    assert_eq!(
        sync_core::jcs::Canonical::new(&results).as_str(),
        r#"{"rp_0000000000000000000000000000000c":[{"digest":"d6b5708605c7c1a98f3fcc8f895e96bf8e11bbf8dfe4f5225b75003f30ffe504","faults":0,"n":1,"result":{"code":"not-found","s":"refused"}}]}"#
    );
}

#[tokio::test(start_paused = true)]
async fn step_r_and_its_fault_count_each_roll_back_a_failed_bind() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state(),
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        TokioRuntime::new(),
    );
    let engine = Arc::new(engine.unwrap());
    let before = engine.dumped().unwrap();

    let after_rollback = Arc::new(tokio::sync::Mutex::new(()));
    let held_after_rollback = Arc::clone(&after_rollback).lock_owned().await;
    watch.pause("rolled back", after_rollback);
    let kates = {
        let engine = Arc::clone(&engine);
        let kate = AccountId::new("Kate Roe").unwrap();
        let replica = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000c").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let missing_tree = Json::parse(
            br#"{"scope": "self/overlay/b_00000009", "d": [
                {"t": "mark", "id": "oak", "f": {"done": [true, "3000:0:r_cccccccccccc"]}}]}"#,
        )
        .unwrap();
        tokio::spawn(async move { engine.admit(&kate, &replica, &missing_tree).await })
    };
    for _ in 0..1_000 {
        tokio::task::yield_now().await;
    }

    watch.inject(Some(Injected::Fault("replicas.bind")));
    drop(held_after_rollback);
    let kates = kates.await.unwrap();

    let fault = || {
        let report = AdapterReport::new("watched", "a timeout injected at replicas.bind");
        StoreFault::Fault(FaultCause::StatementTimeout(report))
    };
    assert_eq!(
        kates,
        Err(Unanswered::Replica(AdmitError::Faulted {
            fault: fault(),
            count: FaultCount::Uncounted(Box::new(fault())),
        }))
    );
    assert_eq!(engine.dumped().unwrap(), before);
    assert_eq!(
        watch.calls(),
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "scopes.lock",
            "rollback",
            "write",
            "replicas.bind",
            "rollback",
            "write",
            "replicas.bind",
            "rollback",
        ]
    );
}

#[test]
fn a_fault_at_step_rs_commit_is_counted_up_to_poison_like_any_other() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let unknown_type = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "nothing", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let mut attempts = Vec::new();
    for _ in 0..3 {
        watch.inject(Some(Injected::FaultOnce("commit")));
        attempts.push(finished(engine.admit(&john, &origin, &unknown_type)));
    }
    attempts.push(finished(engine.admit(&john, &origin, &unknown_type)));

    let fault = || {
        let report = AdapterReport::new("watched", "a timeout injected at commit");
        StoreFault::Fault(FaultCause::StatementTimeout(report))
    };
    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    let stored = Json::parse(br#"{"code": "internal", "s": "refused"}"#).unwrap();
    assert_eq!(
        attempts,
        [
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(1),
            })),
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(2),
            })),
            Ok(Admitted::Answered(refused)),
            Ok(Admitted::Stored(stored)),
        ]
    );
}

// Every commit panics: an attempt's or step R's, then the one that counts that fault.
#[test]
fn a_panic_in_any_transaction_of_an_admission_is_the_fault_of_that_transaction() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Replica {
        replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
        n: IntentNumber::new(1).unwrap(),
    };
    let record = |type_name: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "{type_name}", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
                "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };

    watch.inject(Some(Injected::Panic("commit")));
    let attempted = finished(engine.admit(&john, &origin, &record("card")));
    let refused = finished(engine.admit(&john, &origin, &record("nothing")));
    watch.inject(Some(Injected::Panic("rows.lock")));
    let counted = finished(engine.admit(&john, &origin, &record("card")));

    let told = [attempted, refused, counted].map(|answer| match answer.unwrap_err() {
        Unanswered::Replica(error) => error.to_string(),
        Unanswered::Server(error) => error.to_string(),
    });
    assert_eq!(
        told,
        [
            "the admission faulted (fault: a panic: a panic injected at commit) and counting the fault failed too: fault: a panic: a panic injected at commit",
            "the admission faulted (fault: a panic: a panic injected at commit) and counting the fault failed too: fault: a panic: a panic injected at commit",
            "the admission faulted, 1 time(s) so far: fault: a panic: a panic injected at rows.lock",
        ]
    );
}

#[test]
fn an_exhausted_server_clock_is_a_fault_so_a_server_origin_answers_internal_with_no_detail() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 9007199254740991, "counter": 4294967295},
        "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let before = engine.dumped().unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };
    let intent = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    let admitted = finished(engine.admit(&john, &origin, &intent));

    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(admitted, Ok(Admitted::Answered(refused)));
    assert_eq!(engine.dumped().unwrap(), before);
}

#[test]
fn a_restore_and_an_inverse_refuse_internal_until_their_node_lands() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let before = engine.dumped().unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let card = r#"{"t": "card", "id": "card0001", "born": null, "life": ["alive", null],
        "f": {"title": ["Big task", null]}}"#;

    let called = |command: &str| {
        let intent = format!(r#"{{"scope": "self/probe", "d": [{card}], "cmd": {command}}}"#);
        let intent = Json::parse(intent.as_bytes()).unwrap();
        finished(engine.admit(&john, &Origin::Server { request: None }, &intent))
    };
    let restored = called(r#"{"name": "probe.restore", "args": {}}"#);
    let reversed = called(
        r#"{"name": "probe.unbranch", "args": {"input": {"parent": "b_00000001", "child": "b_00000002", "title": "Plan"}}}"#,
    );

    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(restored, Ok(Admitted::Answered(refused.clone())));
    assert_eq!(reversed, Ok(Admitted::Answered(refused)));
    assert_eq!(engine.dumped().unwrap(), before);
}
