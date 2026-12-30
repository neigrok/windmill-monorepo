use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::codes::RefusalCode;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::errors::{AdapterReport, AdmitError, FaultCause, FaultCount, StoreFault};
use sync_server::ports::product::Origin;
use sync_server::refusal::Refusal;
use sync_server::runtimes::InlineRuntime;

use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, Unanswered, finished};

#[test]
fn a_replicas_results_answer_by_its_n_and_the_payload_digest() {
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
    let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
    let numbered = |n: u64| Origin::Replica {
        replica,
        n: IntentNumber::new(n).unwrap(),
    };

    let unknown_type = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "nothing", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa",
            "life": ["alive", "5000:0:r_aaaaaaaaaaaa"], "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();

    watch.inject(Some(Injected::FaultOnce("commit")));
    let refusal_faulted = finished(engine.admit(&john, &numbered(1), &unknown_type));
    watch.inject(Some(Injected::FaultOnce("rows.lock")));
    let other_payload_faulted = finished(engine.admit(&john, &numbered(1), &big_task));

    let refused = finished(engine.admit(&john, &numbered(1), &unknown_type));
    let resent = finished(engine.admit(&john, &numbered(1), &unknown_type));
    let forked = finished(engine.admit(&john, &numbered(1), &big_task));
    let gap = finished(engine.admit(&john, &numbered(3), &unknown_type));

    let fault = |at: &str| {
        let report = AdapterReport::new("watched", &format!("a timeout injected at {at}"));
        StoreFault::Fault(FaultCause::StatementTimeout(report))
    };
    let invalid = IntentResult::Refused(Refusal::new(RefusalCode::Invalid));
    let stored = Json::parse(br#"{"code": "invalid", "s": "refused"}"#).unwrap();
    assert_eq!(
        [refusal_faulted, other_payload_faulted],
        [
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault("commit"),
                count: FaultCount::Counted(1),
            })),
            Err(Unanswered::Replica(AdmitError::Faulted {
                fault: fault("rows.lock"),
                count: FaultCount::Counted(1),
            })),
        ]
    );
    assert_eq!(
        [refused, resent, forked, gap],
        [
            Ok(Admitted::Answered(invalid)),
            Ok(Admitted::Stored(stored)),
            Err(Unanswered::Replica(AdmitError::Forked {
                replica,
                n: IntentNumber::new(1).unwrap(),
            })),
            Err(Unanswered::Replica(AdmitError::Gap {
                replica,
                n: IntentNumber::new(3).unwrap(),
                last_n: IntentNumber::new(1).unwrap(),
            })),
        ]
    );
}
