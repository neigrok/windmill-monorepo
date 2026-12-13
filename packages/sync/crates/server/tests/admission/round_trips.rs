use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::seq::IntentNumber;
use sync_probe::binding::ProbeBinding;
use sync_server::ports::product::Origin;
use sync_server::runtimes::InlineRuntime;

use crate::watched::Watch;
use crate::{ProbeEngine, finished};

#[test]
fn an_admission_makes_the_same_store_calls_for_one_delta_of_each_kind_as_for_many_of_more_types() {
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

    let one = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "run", "id": "run00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
             "f": {"startedAt": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
            {"t": "lap", "id": "lap00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00001", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let first = Origin::Replica {
        replica,
        n: IntentNumber::new(1).unwrap(),
    };
    finished(engine.admit(&john, &first, &one)).unwrap();
    let one_of_each = watch.calls();
    watch.clear();

    let many = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "lap", "id": "lap00002", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00001", "6000:0:r_aaaaaaaaaaaa"], "at": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "lap", "id": "lap00003", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00001", "6000:0:r_aaaaaaaaaaaa"], "at": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "lap", "id": "lap00004", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00001", "6000:0:r_aaaaaaaaaaaa"], "at": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "run", "id": "run00002", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"startedAt": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "run", "id": "run00003", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"startedAt": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "card", "id": "card0001", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"title": ["Big task", "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "day", "id": "2000-01-01", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"score": [5, "6000:0:r_aaaaaaaaaaaa"]}}]}"#,
    )
    .unwrap();
    let second = Origin::Replica {
        replica,
        n: IntentNumber::new(2).unwrap(),
    };
    finished(engine.admit(&john, &second, &many)).unwrap();
    let many_of_each = watch.calls();

    assert_eq!(
        one_of_each,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "meta.find_epoch",
            "rows.find_max_serials",
            "product.write",
            "commit",
        ]
    );
    assert_eq!(many_of_each, one_of_each);
}
