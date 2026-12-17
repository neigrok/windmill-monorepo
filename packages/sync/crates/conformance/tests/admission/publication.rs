use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ScopeKey, ScopeRef};
use sync_core::json::Json;
use sync_probe::binding::ProbeBinding;
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::product::Origin;
use sync_server::ports::publisher::Frame;
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::runtimes::InlineRuntime;

use crate::watched::Watch;
use crate::{ProbeEngine, finished};

#[test]
fn an_admission_publishes_its_scope_inlining_rows_up_to_the_bound_and_raises_the_clock_floor() {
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
    let origin = Origin::Server { request: None };

    let big_task = Json::parse(
        br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
            "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
    )
    .unwrap();
    finished(engine.admit(&john, &origin, &big_task)).unwrap();

    let days: Vec<String> = (0..600)
        .map(|year| {
            format!(
                r#"{{"t": "day", "id": "{}-01-01", "life": ["alive", null], "f": {{"score": [5, null]}}}}"#,
                1000 + year
            )
        })
        .collect();
    let many_days = format!(r#"{{"scope": "self/probe", "d": [{}]}}"#, days.join(","));
    let many_days = Json::parse(many_days.as_bytes()).unwrap();
    finished(engine.admit(&john, &origin, &many_days)).unwrap();

    let mut read = finished(engine.engine().store().read()).unwrap();
    let floor = finished(read.find_clock_floor()).unwrap();

    let product = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();
    let published: Vec<(ScopeKey, u64, bool, Option<Box<str>>)> = engine
        .frames()
        .into_iter()
        .map(|frame| match frame {
            Frame::Change { head, rows, .. } => {
                (head.key().clone(), head.seq().get(), head.open(), rows)
            }
            Frame::Birth { .. } | Frame::Death { .. } | Frame::Erased { .. } => {
                unreachable!("the one product scope changes both times")
            }
        })
        .collect();
    let big_task_row = r#"{"born":"1000000:0:srv","f":{"title":["Big task","1000000:0:srv"]},"id":"card0001","life":["alive","1000000:0:srv"],"rc":1000000,"ru":1000000,"seq":1,"t":"card"}"#;
    assert_eq!(
        published,
        [
            (product.clone(), 1, false, Some(big_task_row.into())),
            (product, 2, false, None),
        ]
    );
    assert_eq!(floor, ClockFloor::new(1_000_000));
}

#[test]
fn a_trees_open_flag_follows_its_opener_both_ways() {
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(
        r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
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
        InlineRuntime::new(),
    )
    .unwrap();
    let john = AccountId::new("John Doe").unwrap();
    let origin = Origin::Server { request: None };

    for visibility in ["public", "private"] {
        let intent = format!(
            r#"{{"scope": "tree/b_00000001", "d": [{{"t": "meta", "id": "meta", "f": {{"visibility": ["{visibility}", null]}}}}]}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        finished(engine.admit(&john, &origin, &intent)).unwrap();
    }

    let opens: Vec<bool> = engine
        .frames()
        .into_iter()
        .map(|frame| match frame {
            Frame::Change { head, .. } => head.open(),
            Frame::Birth { .. } | Frame::Death { .. } | Frame::Erased { .. } => {
                unreachable!("the one tree changes both times")
            }
        })
        .collect();
    assert_eq!(opens, [true, false]);
}

#[test]
fn a_tree_with_no_row_of_its_own_is_published_as_it_is_born_and_as_it_dies() {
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
    let origin = Origin::Server { request: None };

    for (born, life) in [("null", "alive"), (r#""1000000:0:srv""#, "dead")] {
        let intent = format!(
            r#"{{"scope": "self/probe", "d": [{{"t": "board", "id": "b_00000001", "born": {born}, "life": ["{life}", null]}}]}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        finished(engine.admit(&john, &origin, &intent)).unwrap();
    }

    let published: Vec<String> = engine
        .frames()
        .iter()
        .map(|frame| match frame {
            Frame::Birth { head } => format!("{} of {} is born", head.key(), head.owner().as_str()),
            Frame::Change { head, .. } => format!("{} changes at {}", head.key(), head.seq().get()),
            Frame::Death { head } => format!("{} of {} dies", head.key(), head.owner().as_str()),
            Frame::Erased { account } => format!("{} is erased", account.as_str()),
        })
        .collect();
    assert_eq!(
        published,
        [
            "acct:John Doe/probe changes at 1",
            "tree:b_00000001 of John Doe is born",
            "acct:John Doe/probe changes at 2",
            "tree:b_00000001 of John Doe dies",
        ]
    );
}
