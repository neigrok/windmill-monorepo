use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, RequestId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{
    AdapterReport, AdmitError, FaultCause, FaultCount, StoreFault, TransientCause,
};
use sync_server::ports::product::Origin;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::InlineRuntime;

use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, finished};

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
    assert_eq!(admitted, Err(AdmitError::Transient(transient)));
    assert_eq!(engine.dumped().unwrap(), before);
    assert_eq!(watch.calls(), ["write", "replicas.bind"]);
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
    let attempts: Vec<Result<Admitted, AdmitError>> =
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
            Err(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(1),
            }),
            Err(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(2),
            }),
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
            "rows.lock"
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
            Err(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(1),
            }),
            Err(AdmitError::Faulted {
                fault: fault(),
                count: FaultCount::Counted(2),
            }),
            Ok(Admitted::Answered(refused)),
            Ok(Admitted::Stored(stored)),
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
fn a_capture_and_a_server_request_refuse_internal_until_their_nodes_land() {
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

    let capture = Json::parse(
        format!(r#"{{"scope": "self/probe", "d": [{card}], "cmd": {{"name": "probe.capture", "args": {{}}}}}}"#)
            .as_bytes(),
    )
    .unwrap();
    let captured = finished(engine.admit(&john, &Origin::Server { request: None }, &capture));

    let origin = Origin::Server {
        request: Some(RequestId::new("Original request").unwrap()),
    };
    let plain =
        Json::parse(format!(r#"{{"scope": "self/probe", "d": [{card}]}}"#).as_bytes()).unwrap();
    let requested = finished(engine.admit(&john, &origin, &plain));

    let refused = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(captured, Ok(Admitted::Answered(refused.clone())));
    assert_eq!(requested, Ok(Admitted::Answered(refused)));
    assert_eq!(engine.dumped().unwrap(), before);
}
