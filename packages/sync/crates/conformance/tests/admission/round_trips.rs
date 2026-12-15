use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, ReplicaId, RequestId};
use sync_core::jcs::ObjectWriter;
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::binding::ProbeBinding;
use sync_server::admission::result::{Admitted, IntentResult};
use sync_server::ports::call::{FixedIntent, InOrder};
use sync_server::ports::product::Origin;
use sync_server::refusal::{Refusal, RefusalCode};
use sync_server::runtimes::InlineRuntime;

use crate::watched::{Injected, Watch};
use crate::{ProbeEngine, finished};

#[test]
fn an_admission_makes_the_same_store_calls_for_one_delta_of_each_kind_as_for_many_of_more_types() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2,
                "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
            "rows": {"acct:John Doe/probe": [
                {"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                 "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "run", "id": "run00002", "life": ["alive", "2000:0:srv"], "born": "2000:0:srv",
                 "f": {"startedAt": [2000, "2000:0:srv"]}, "seq": 2, "rc": 2000, "ru": 2000}]}}"#,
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
            {"t": "lap", "id": "lap00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00001", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
            {"t": "card", "id": "card0001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
             "f": {"title": ["Big task", "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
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
             "f": {"runId": ["run00002", "6000:0:r_aaaaaaaaaaaa"], "at": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "lap", "id": "lap00004", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"runId": ["run00002", "6000:0:r_aaaaaaaaaaaa"], "at": [6000, "6000:0:r_aaaaaaaaaaaa"]}},
            {"t": "card", "id": "card0002", "born": "6000:0:r_aaaaaaaaaaaa", "life": ["alive", "6000:0:r_aaaaaaaaaaaa"],
             "f": {"title": ["Small task", "6000:0:r_aaaaaaaaaaaa"]}},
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
            "rows.lock",
            "rows.find_max_serials",
            "product.write",
            "commit",
        ]
    );
    assert_eq!(many_of_each, one_of_each);
}

#[test]
fn a_run_death_reads_its_scopes_laps_once_and_a_board_death_locks_its_tree_then_its_overlays() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
            "accounts": {"John Doe": {"name": "John Doe"}, "Jane Doe": {"name": "Jane Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 4,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "governedBy": "acct:John Doe/probe#board#b_00000001",
                    "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                "acct:Jane Doe/overlay/b_00000001": {"kind": "overlay", "owner": "Jane Doe", "governedBy": "tree:b_00000001",
                    "state": "alive", "seq": 0, "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
            "rows": {"acct:John Doe/probe": [
                {"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                 "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                 "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 2, "rc": 1000, "ru": 1000},
                {"t": "lap", "id": "lap00001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                 "f": {"runId": ["run00001", "2000:0:r_aaaaaaaaaaaa"], "at": [2000, "2000:0:r_aaaaaaaaaaaa"]},
                 "v": {"no": 1}, "seq": 3, "rc": 2000, "ru": 2000},
                {"t": "lap", "id": "lap00002", "life": ["alive", "3000:0:r_aaaaaaaaaaaa"], "born": "3000:0:r_aaaaaaaaaaaa",
                 "f": {"runId": ["run00001", "3000:0:r_aaaaaaaaaaaa"], "at": [3000, "3000:0:r_aaaaaaaaaaaa"]},
                 "v": {"no": 2}, "seq": 4, "rc": 3000, "ru": 3000}]}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();

    let run_death = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "run", "id": "run00001", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let first = Origin::Replica {
        replica,
        n: IntentNumber::new(1).unwrap(),
    };
    let run_died = finished(engine.admit(&john, &first, &run_death)).unwrap();
    let run_calls = watch.calls();
    watch.clear();

    let board_death = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "board", "id": "b_00000001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "6000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let second = Origin::Replica {
        replica,
        n: IntentNumber::new(2).unwrap(),
    };
    let board_died = finished(engine.admit(&john, &second, &board_death)).unwrap();
    let board_calls = watch.calls();

    let dumped = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let spent = dumped.get("spent").and_then(|spent| spent.get("acct:John Doe/probe"));
    let spent: Vec<&str> = spent
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(|spent| spent.get("id").and_then(Json::as_str))
        .collect();
    let state = |key: &str| {
        let scope = dumped.get("scopes").and_then(|scopes| scopes.get(key));
        scope.and_then(|scope| scope.get("state")).and_then(Json::as_str).map(str::to_string)
    };

    let ok = |seq: u64| {
        Admitted::Answered(IntentResult::Ok {
            seq: Seq::new(seq).unwrap(),
            write: None,
            detail: None,
        })
    };
    assert_eq!([run_died, board_died], [ok(5), ok(6)]);
    assert_eq!(spent, ["lap00001", "lap00002", "run00001"]);
    assert_eq!(
        [
            state("tree:b_00000001"),
            state("acct:Jane Doe/overlay/b_00000001")
        ],
        [Some("dead".to_string()), Some("dead".to_string())]
    );
    assert_eq!(
        run_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "meta.find_epoch",
            "rows.find_children",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "product.write",
            "commit",
        ]
    );
    assert_eq!(
        board_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "scopes.find",
            "meta.find_epoch",
            "scopes.lock",
            "scopes.lock_governed",
            "product.write",
            "commit",
        ]
    );
}

#[test]
fn three_dying_runs_read_their_laps_in_one_call_and_a_run_dead_as_stored_reads_none() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 4,
                "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
            "rows": {"acct:John Doe/probe": [
                {"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                 "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "run", "id": "run00002", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                 "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "run", "id": "run00003", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                 "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "lap", "id": "lap00001", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                 "f": {"runId": ["run00001", "2000:0:r_aaaaaaaaaaaa"], "at": [2000, "2000:0:r_aaaaaaaaaaaa"]},
                 "v": {"no": 1}, "seq": 2, "rc": 2000, "ru": 2000},
                {"t": "lap", "id": "lap00002", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                 "f": {"runId": ["run00003", "2000:0:r_aaaaaaaaaaaa"], "at": [2000, "2000:0:r_aaaaaaaaaaaa"]},
                 "v": {"no": 1}, "seq": 3, "rc": 2000, "ru": 2000},
                {"t": "lap", "id": "lap00003", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"], "born": "2000:0:r_aaaaaaaaaaaa",
                 "f": {"runId": ["run00009", "2000:0:r_aaaaaaaaaaaa"], "at": [2000, "2000:0:r_aaaaaaaaaaaa"]},
                 "v": {"no": 1}, "seq": 4, "rc": 2000, "ru": 2000}]}}"#,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();

    let three_deaths = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "run", "id": "run00001", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
            {"t": "run", "id": "run00002", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
            {"t": "run", "id": "run00003", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let first = Origin::Replica {
        replica,
        n: IntentNumber::new(1).unwrap(),
    };
    let three_died = finished(engine.admit(&john, &first, &three_deaths)).unwrap();
    let three_calls = watch.calls();
    watch.clear();

    let dead_again = Json::parse(
        br#"{"scope": "self/probe", "d": [
            {"t": "run", "id": "run00001", "born": "1000:0:srv", "life": ["dead", "6000:0:r_aaaaaaaaaaaa"]}]}"#,
    )
    .unwrap();
    let second = Origin::Replica {
        replica,
        n: IntentNumber::new(2).unwrap(),
    };
    let died_again = finished(engine.admit(&john, &second, &dead_again)).unwrap();
    let again_calls = watch.calls();

    let dumped = Json::parse(engine.dumped().unwrap().as_bytes()).unwrap();
    let rows = dumped.get("rows").and_then(|rows| rows.get("acct:John Doe/probe"));
    let alive: Vec<&str> = rows
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter(|row| {
            row.get("life").and_then(Json::as_array).unwrap()[0].as_str() == Some("alive")
        })
        .filter_map(|row| row.get("id").and_then(Json::as_str))
        .collect();

    let ok = |seq: u64| {
        Admitted::Answered(IntentResult::Ok {
            seq: Seq::new(seq).unwrap(),
            write: None,
            detail: None,
        })
    };
    assert_eq!([three_died, died_again], [ok(5), ok(6)]);
    assert_eq!(alive, ["lap00003"]);
    assert_eq!(
        three_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "meta.find_epoch",
            "rows.find_children",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "product.write",
            "commit",
        ]
    );
    assert_eq!(
        again_calls,
        [
            "write",
            "replicas.bind",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "meta.find_epoch",
            "product.write",
            "commit",
        ]
    );
}

#[test]
fn a_call_adds_one_lock_to_its_admit_then_one_write_and_a_replay_costs_one_lock() {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let named = Origin::Server {
        request: Some(RequestId::new("Original request").unwrap()),
    };
    let unnamed = Origin::Server { request: None };
    let card = |id: &str| {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "card", "id": "{id}", "born": null,
                "life": ["alive", null], "f": {{"title": ["Big task", null]}}}}]}}"#
        );
        Json::parse(intent.as_bytes()).unwrap()
    };

    finished(engine.admit(&john, &named, &card("card0001"))).unwrap();
    let fresh = watch.calls();
    watch.clear();

    finished(engine.admit(&john, &named, &card("card0001"))).unwrap();
    let answered = watch.calls();
    watch.clear();

    finished(engine.admit(&john, &unnamed, &card("card0002"))).unwrap();
    let without_request = watch.calls();
    watch.clear();

    let admit = [
        "scopes.lock",
        "rows.lock_ids",
        "rows.find_holders",
        "rows.lock",
        "meta.find_epoch",
        "product.write",
        "commit",
    ];
    let finish = ["write", "requests.lock", "commit"];
    assert_eq!(
        fresh,
        [&["write", "requests.lock"], &admit[..], &finish].concat()
    );
    assert_eq!(answered, ["write", "requests.lock", "rollback"]);
    assert_eq!(without_request, [&["write"], &admit[..]].concat());
}

#[test]
fn a_fault_ends_its_call_in_the_one_transaction_that_stores_its_part() {
    let state = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}}}"#;
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        state,
        EpochMs::new(1_000_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let named = Origin::Server {
        request: Some(RequestId::new("Original request").unwrap()),
    };
    let card = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();

    watch.inject(Some(Injected::FaultOnce("scopes.lock")));
    let faulted = finished(engine.admit(&john, &named, &card));

    let internal = IntentResult::Refused(Refusal::new(RefusalCode::Internal));
    assert_eq!(faulted, Ok(Admitted::Answered(internal)));
    assert_eq!(
        watch.calls(),
        [
            "write",
            "requests.lock",
            "scopes.lock",
            "rollback",
            "write",
            "requests.lock",
            "commit",
        ]
    );
}

#[test]
fn a_takeover_costs_one_lock_for_each_stored_part_then_what_a_fresh_call_would() {
    let stored = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
        "requests": {"John Doe": [{"requestId": "Original request", "digest": "DIGEST", "state": "running", "startedAt": 1000000,
            "parts": [{"k": 1, "result": {"s": "ok", "seq": 1}}, {"k": 2, "result": {"s": "ok", "seq": 2}}]}]}}"#;
    let mut called = ObjectWriter::new();
    called.json("args", &Json::parse(b"{}").unwrap());
    called.str("tool", "add_cards");
    let digest = PayloadDigest::new(&called.finish()).to_string();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        &stored.replace("DIGEST", &digest),
        EpochMs::new(1_060_000).unwrap(),
        &watch,
        ProbeBinding::new().unwrap().into_binding(),
        InlineRuntime::new(),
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
    let admits = admits.then(FixedIntent::new(&card)).then(FixedIntent::new(&card));
    let request = Some("Original request");
    let called = finished(engine.engine().call(&john, request, "add_cards", &args, &admits));

    let ok = IntentResult::Ok {
        seq: Seq::new(1).unwrap(),
        write: None,
        detail: None,
    };
    assert_eq!(called, Ok(Admitted::Answered(ok)));
    assert_eq!(
        watch.calls(),
        [
            "write",
            "requests.lock",
            "rollback",
            "write",
            "requests.lock",
            "rollback",
            "write",
            "requests.lock",
            "scopes.lock",
            "rows.lock_ids",
            "rows.find_holders",
            "rows.lock",
            "meta.find_epoch",
            "product.write",
            "commit",
            "write",
            "requests.lock",
            "commit",
        ]
    );
}
