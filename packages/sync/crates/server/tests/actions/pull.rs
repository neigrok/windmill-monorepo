use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::cursor::{Cursor, CursorKey, CursorMode};
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;
use sync_probe::binding::ProbeBinding;
use sync_server::actions::pull::{Pull, PullLimits};
use sync_server::envelope::Received;
use sync_server::ports::product::NothingElsewhere;

use crate::recorded::{HidingOne, Log, RecordedBeforePull};
use crate::{body, johns_phone, recorded_store};

#[test]
fn a_pull_runs_before_pull_between_the_access_snapshot_and_a_fresh_page_snapshot() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let store = recorded_store(
        r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}},
            "rows": {"acct:John Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                 "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
        &registry,
        &log,
    ).unwrap();

    let credentials = johns_phone().unwrap();
    let before_pull = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&log));

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let request = br#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#;
    let received = Received::new(Some("6"), &headers, request);
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        PullLimits::new(),
    );
    let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

    assert_eq!(
        log.events(),
        [
            "open",
            "find_epoch",
            "close",
            "open",
            "find_scopes",
            "close",
            "probe.tick for John Doe in self/probe",
            "WARN a beforePull run refused scope=self/probe command=probe.tick code=internal",
            "open",
            "find_scopes",
            "read_boot_page",
            "count_boot_rows",
            "close",
        ]
    );
    assert_eq!(answer.status().get(), 200);
    assert_eq!(
        body(&answer).unwrap(),
        Json::parse(
            br#"{"as": "John Doe", "epoch": "Epoch one", "serverTime": 1000000, "pages": [{
                "cursor": "eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjoxfQ",
                "digest": "00000000000000000000000000000000000000000000000000000000000000aa",
                "kind": "rows", "more": false, "scope": "self/probe", "seq": 1, "total": 1,
                "rows": [{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                    "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                    "seq": 1, "rc": 1000, "ru": 1000}]}]}"#
        )
        .unwrap()
    );
}

#[test]
fn a_before_pull_run_that_fails_is_logged_with_its_cause_and_its_page_is_served() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let store = recorded_store(
        r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}}}"#,
        &registry,
        &log,
    ).unwrap();

    let credentials = johns_phone().unwrap();
    let before_pull = RecordedBeforePull::new(registry, Arc::clone(&log)).with_lost_runs();
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        PullLimits::new(),
    );

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let request = br#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#;
    let received = Received::new(Some("6"), &headers, request);
    let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

    let warnings: Vec<String> =
        log.events().into_iter().filter(|event| event.starts_with("WARN")).collect();
    assert_eq!(
        warnings,
        [
            "WARN a beforePull run failed scope=self/probe command=probe.tick error=an admit of the call failed, and those before it stand: transient connection failure (recorded: the connection is gone)"
        ]
    );
    assert_eq!(
        answer.body().as_str(),
        r#"{"as":"John Doe","epoch":"Epoch one","pages":[{"cursor":"eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjoxfQ","digest":"00000000000000000000000000000000000000000000000000000000000000aa","kind":"rows","more":false,"rows":[],"scope":"self/probe","seq":1,"total":0}],"serverTime":1000000}"#
    );
}

#[test]
fn a_before_pull_runs_as_the_owner_for_each_scope_its_principal_reads_and_for_no_other() {
    let probe = Json::parse(ProbeBinding::REGISTRY).unwrap();
    let mut members: BTreeMap<Box<str>, Json> =
        probe.as_object().unwrap().members().iter().cloned().collect();
    let mut commands = members["commands"].as_array().unwrap().to_vec();
    commands.push(
        Json::parse(
            br#"{"name": "probe.tidy", "scope": "tree", "origins": ["server"], "serverInternal": true,
                "beforePull": true, "args": {}}"#,
        )
        .unwrap(),
    );
    members.insert("commands".into(), Json::Array(commands.into()));
    let registry = Arc::new(Registry::load(&Json::Object(Object::new(members))).unwrap());

    let log = Arc::new(Log::default());
    let store = recorded_store(
        r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0},
            "accounts": {"John Doe": {"name": "John Doe"}, "Jane Doe": {"name": "Jane Doe"}},
            "scopes": {
                "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"},
                "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 2,
                    "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000bb"},
                "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 0,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:John Doe/probe#board#b_00000001"},
                "tree:b_00000002": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 0,
                    "counters": {}, "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                    "governedBy": "acct:Jane Doe/probe#board#b_00000002"},
                "tree:b_00000003": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 1,
                    "counters": {}, "digest": "00000000000000000000000000000000000000000000000000000000000000cc",
                    "governedBy": "acct:Jane Doe/probe#board#b_00000003"}},
            "rows": {
                "acct:John Doe/probe": [{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                    "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}],
                "acct:Jane Doe/probe": [
                    {"t": "board", "id": "b_00000002", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                        "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000},
                    {"t": "board", "id": "b_00000003", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                        "born": "2000:0:r_aaaaaaaaaaaa", "seq": 2, "rc": 2000, "ru": 2000}],
                "tree:b_00000003": [{"t": "meta", "id": "meta",
                    "f": {"title": ["Plan", "2000:0:r_aaaaaaaaaaaa"], "visibility": ["public", "2500:0:srv"]},
                    "seq": 1, "rc": 2000, "ru": 2000}]}}"#,
        &registry,
        &log,
    )
    .unwrap();

    let credentials = johns_phone().unwrap();
    let before_pull = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&log));
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        PullLimits::new(),
    );

    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let request = br#"{"scopes":[{"cursor":null,"scope":"tree/b_00000001"},{"cursor":null,"scope":"tree/b_00000002"},
        {"cursor":null,"scope":"tree/b_00000003"},{"cursor":null,"scope":"tree/b_00000009"}]}"#;
    let received = Received::new(Some("6"), &headers, request);
    let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

    let runs: Vec<String> =
        log.events().into_iter().filter(|event| event.starts_with("probe.")).collect();
    let pages = body(&answer).unwrap().get("pages").unwrap().as_array().unwrap().to_vec();
    let kinds: Vec<&str> =
        pages.iter().map(|page| page.get("kind").unwrap().as_str().unwrap()).collect();
    assert_eq!(
        runs,
        [
            "probe.tidy for John Doe in tree/b_00000001",
            "probe.tidy for Jane Doe in tree/b_00000003",
        ]
    );
    assert_eq!(kinds, ["rows", "not-found", "rows", "not-found"]);
}

#[test]
fn a_pull_answers_a_hidden_owners_open_tree_as_no_tree_and_asks_about_open_trees_of_others_alone() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let tree = |tree: &str, owner: &str| {
        format!(
            r#""tree:{tree}": {{"kind": "tree", "owner": "{owner}", "state": "alive", "seq": 1, "counters": {{}},
                "digest": "00000000000000000000000000000000000000000000000000000000000000cc",
                "governedBy": "acct:{owner}/probe#board#{tree}"}}"#
        )
    };
    let visibility = |tree: &str, visibility: &str| {
        format!(
            r#""tree:{tree}": [{{"t": "meta", "id": "meta", "f": {{"visibility": ["{visibility}", "1000:0:srv"]}},
                "seq": 1, "rc": 1000, "ru": 1000}}]"#
        )
    };
    let trees = [
        tree("b_00000001", "John Doe"),
        tree("b_00000002", "Jane Doe"),
        tree("b_00000003", "Jane Doe"),
        tree("b_00000004", "Jim Doe"),
    ];
    let rows = [
        visibility("b_00000001", "public"),
        visibility("b_00000002", "private"),
        visibility("b_00000003", "public"),
        visibility("b_00000004", "public"),
    ];
    let state = format!(
        r#"{{"epoch": "Epoch one", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"Jane Doe": {{"name": ""}}, "Jim Doe": {{"name": ""}}, "John Doe": {{"name": ""}}}},
            "scopes": {{{}}}, "rows": {{{}}}}}"#,
        trees.join(", "),
        rows.join(", ")
    );
    let store = recorded_store(&state, &registry, &log).unwrap();

    let credentials = johns_phone().unwrap();
    let before_pull = RecordedBeforePull::new(registry, Arc::clone(&log));
    let john = AccountId::new("John Doe").unwrap();
    let jane = AccountId::new("Jane Doe").unwrap();
    let hiding = HidingOne::new(john, jane, Arc::clone(&log));
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &hiding,
        PullLimits::new(),
    );

    let phone = [("Authorization", b"Bearer john-phone".as_slice())];
    let request = br#"{"scopes":[{"cursor":null,"scope":"tree/b_00000001"},{"cursor":null,"scope":"tree/b_00000002"},
        {"cursor":null,"scope":"tree/b_00000003"},{"cursor":null,"scope":"self/overlay/b_00000003"},
        {"cursor":null,"scope":"tree/b_00000004"},{"cursor":null,"scope":"tree/b_00000009"}]}"#;
    let mut answered = Vec::new();
    for headers in [&phone[..], &[]] {
        let received = Received::new(Some("6"), headers, request);
        let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

        let pages = body(&answer).unwrap().get("pages").unwrap().as_array().unwrap().to_vec();
        let kinds: Vec<String> =
            pages.iter().map(|page| page.get("kind").unwrap().as_str().unwrap().into()).collect();
        answered.push(kinds);
    }

    let asked: Vec<String> =
        log.events().into_iter().filter(|event| event.contains("asks of")).collect();
    assert_eq!(
        answered,
        [
            [
                "rows",
                "not-found",
                "not-found",
                "not-found",
                "rows",
                "not-found"
            ],
            [
                "rows",
                "not-found",
                "rows",
                "not-found",
                "rows",
                "not-found"
            ],
        ]
    );
    assert_eq!(
        asked,
        [
            "John Doe asks of Jane Doe",
            "John Doe asks of Jane Doe",
            "John Doe asks of Jim Doe",
        ]
    );
}

#[test]
fn a_pull_makes_the_same_store_calls_however_many_rows_its_scope_and_its_page_hold() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let credentials = johns_phone().unwrap();
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];
    let request = br#"{"scopes":[{"cursor":null,"scope":"tree/b_00000001"}]}"#;
    let received = Received::new(Some("6"), &headers, request);
    let tree_of = |tags: u64| {
        let rows: Vec<String> = (1..=tags)
            .map(|tag| {
                format!(
                    r#"{{"t": "tag", "id": "tag{tag:02}", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                        "born": "2000:0:r_aaaaaaaaaaaa", "f": {{"label": ["Oak", "2000:0:r_aaaaaaaaaaaa"]}},
                        "seq": {tag}, "rc": 2000, "ru": 2000}}"#
                )
            })
            .collect();
        format!(
            r#"{{"epoch": "Epoch one", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{"John Doe": {{"name": "John Doe"}}}},
                "scopes": {{
                    "acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                        "counters": {{}}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}},
                    "tree:b_00000001": {{"kind": "tree", "owner": "John Doe", "state": "alive", "seq": {tags},
                        "counters": {{}}, "digest": "00000000000000000000000000000000000000000000000000000000000000bb",
                        "governedBy": "acct:John Doe/probe#board#b_00000001"}}}},
                "rows": {{
                    "acct:John Doe/probe": [{{"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                        "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000}}],
                    "tree:b_00000001": [{}]}}}}"#,
            rows.join(",")
        )
    };

    let small_log = Arc::new(Log::default());
    let small = recorded_store(&tree_of(1), &registry, &small_log).unwrap();
    let small_runs = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&small_log));
    let small_pull = Pull::new(
        &small,
        &credentials,
        &small_runs,
        &NothingElsewhere,
        PullLimits::new(),
    );
    let small_answer =
        small_log.record_run(small_pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

    let large_log = Arc::new(Log::default());
    let large = recorded_store(&tree_of(12), &registry, &large_log).unwrap();
    let large_runs = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&large_log));
    let large_pull = Pull::new(
        &large,
        &credentials,
        &large_runs,
        &NothingElsewhere,
        PullLimits::new(),
    );
    let large_answer =
        large_log.record_run(large_pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();

    let calls = [
        "open",
        "find_epoch",
        "close",
        "open",
        "find_scopes",
        "read_boot_page",
        "count_boot_rows",
        "find_accounts",
        "close",
    ];
    assert_eq!(small_log.events(), calls);
    assert_eq!(large_log.events(), calls);

    let totals = [&small_answer, &large_answer].map(|answer| {
        let answered = body(answer).unwrap();
        let page = &answered.get("pages").unwrap().as_array().unwrap()[0];
        let rows = page.get("rows").unwrap().as_array().unwrap().len();
        (
            rows,
            page.get("total").cloned(),
            page.get("header").cloned(),
        )
    });

    let header = Json::parse(br#"{"owner": {"name": "John Doe"}}"#).unwrap();
    assert_eq!(
        totals,
        [
            (1, Some(Json::parse(b"1").unwrap()), Some(header.clone())),
            (12, Some(Json::parse(b"12").unwrap()), Some(header)),
        ]
    );
}

#[test]
fn a_boot_cuts_at_the_byte_budget_resumes_inside_a_seq_and_counts_every_row_on_each_page() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());

    let big_task = r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":1000,"seq":1,"t":"card"}"#;
    let small_task = r#"{"born":"2000:0:r_aaaaaaaaaaaa","f":{"title":["Small task","2000:0:r_aaaaaaaaaaaa"]},"id":"card0002","life":["alive","2000:0:r_aaaaaaaaaaaa"],"rc":2000,"ru":2000,"seq":2,"t":"card"}"#;
    let other_task = r#"{"born":"2000:0:r_aaaaaaaaaaaa","f":{"title":["Other task","2000:0:r_aaaaaaaaaaaa"]},"id":"card0003","life":["alive","2000:0:r_aaaaaaaaaaaa"],"rc":2000,"ru":2000,"seq":2,"t":"card"}"#;
    let state = format!(
        r#"{{"epoch": "Epoch one", "clock": {{"ms": 0, "counter": 0}}, "accounts": {{"John Doe": {{"name": "John Doe"}}}},
            "scopes": {{"acct:John Doe/probe": {{"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2,
                "counters": {{"card": 3}}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}}}},
            "rows": {{"acct:John Doe/probe": [{big_task}, {small_task}, {other_task}]}}}}"#
    );
    let store = recorded_store(&state, &registry, &log).unwrap();

    let credentials = johns_phone().unwrap();
    let budget = ByteCount::new(big_task.len() + small_task.len());
    let limits = PullLimits::new().with_page_bytes(budget);
    let before_pull = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&log));
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        limits,
    );
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];

    let first_request = br#"{"scopes":[{"cursor":null,"scope":"self/probe"}]}"#;
    let first = Received::new(Some("6"), &headers, first_request);
    let first_page = log.record_run(pull.run(&first, EpochMs::new(1_000_000).unwrap())).unwrap();

    let resumed_request = br#"{"scopes":[{"cursor":"eyJhIjoyLCJlIjoiRXBvY2ggb25lIiwiayI6WyJjYXJkIiwiY2FyZDAwMDIiXSwibSI6ImJvb3QiLCJzIjoyfQ","scope":"self/probe"}]}"#;
    let resumed = Received::new(Some("6"), &headers, resumed_request);
    let second_page = log.record_run(pull.run(&resumed, EpochMs::new(1_000_000).unwrap())).unwrap();

    let page = |cursor: &str, more: bool, rows: &[&str]| {
        let text = format!(
            r#"{{"as": "John Doe", "epoch": "Epoch one", "serverTime": 1000000, "pages": [{{
                "cursor": "{cursor}", "digest": "00000000000000000000000000000000000000000000000000000000000000aa",
                "kind": "rows", "more": {more}, "rows": [{}], "scope": "self/probe", "seq": 2, "total": 3}}]}}"#,
            rows.join(",")
        );
        Json::parse(text.as_bytes()).unwrap()
    };
    assert_eq!(
        body(&first_page).unwrap(),
        page(
            "eyJhIjoyLCJlIjoiRXBvY2ggb25lIiwiayI6WyJjYXJkIiwiY2FyZDAwMDIiXSwibSI6ImJvb3QiLCJzIjoyfQ",
            true,
            &[big_task, small_task]
        )
    );
    assert_eq!(
        body(&second_page).unwrap(),
        page(
            "eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjoyfQ",
            false,
            &[other_task]
        )
    );
}

#[test]
fn a_pull_checks_its_envelope_in_order_and_answers_each_refusal_with_its_closed_code() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let store = recorded_store(
        r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}}"#,
        &registry,
        &log,
    )
    .unwrap();
    let credentials = johns_phone().unwrap();
    let limits = PullLimits::new().with_max_bytes(ByteCount::new(60));
    let before_pull = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&log));
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        limits,
    );
    let john = [("Authorization", b"Bearer john-phone".as_slice())];
    let stranger = [("Authorization", b"Bearer jane-phone".as_slice())];
    let fits = br#"{"scopes":[]}"#;
    let shapeless = br#"{"scopes":{}}"#;
    let oversized = br#"{"scopes":[{"cursor":null,"scope":"tree/b_00000001"},{"cursor":null,"scope":"self/probe"}]}"#;

    let requests = [
        Received::new(None, &john, fits),
        Received::new(Some("06"), &john, fits),
        Received::new(Some("1"), &stranger, fits),
        Received::new(Some("-6"), &john, fits),
        Received::new(Some("6"), &stranger, oversized),
        Received::new(Some("6"), &john, oversized),
        Received::new(Some("6"), &john, shapeless),
        Received::new(Some("6"), &[], fits),
    ];
    let answers = requests.map(|received| {
        let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();
        (answer.status().get(), answer.body().as_str().to_string())
    });

    assert_eq!(
        answers,
        [
            (400, r#"{"epoch":"Epoch one","error":"malformed","serverTime":1000000}"#.to_string()),
            (400, r#"{"epoch":"Epoch one","error":"malformed","serverTime":1000000}"#.to_string()),
            (426, r#"{"epoch":"Epoch one","error":"upgrade-required","serverTime":1000000}"#.to_string()),
            (426, r#"{"epoch":"Epoch one","error":"upgrade-required","serverTime":1000000}"#.to_string()),
            (401, r#"{"as":null,"epoch":"Epoch one","error":"unauthenticated","serverTime":1000000}"#.to_string()),
            (413, r#"{"as":"John Doe","epoch":"Epoch one","error":"request-too-large","serverTime":1000000}"#.to_string()),
            (400, r#"{"as":"John Doe","epoch":"Epoch one","error":"malformed","serverTime":1000000}"#.to_string()),
            (200, r#"{"as":null,"epoch":"Epoch one","pages":[],"serverTime":1000000}"#.to_string()),
        ]
    );

    let ran = log.events().iter().filter(|event| event.starts_with("probe.")).count();
    assert_eq!(ran, 0);
}

#[test]
fn no_body_reference_or_cursor_a_client_sends_panics_a_pull() {
    let registry = Arc::clone(ProbeBinding::new().unwrap().registry());
    let log = Arc::new(Log::default());
    let store = recorded_store(
        r#"{"epoch": "Epoch one", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
            "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1,
                "counters": {"card": 1}, "digest": "00000000000000000000000000000000000000000000000000000000000000aa"}},
            "rows": {"acct:John Doe/probe": [
                {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                 "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
        &registry,
        &log,
    ).unwrap();
    let credentials = johns_phone().unwrap();
    let limits = PullLimits::new().with_max_bytes(ByteCount::new(1_000_000));
    let before_pull = RecordedBeforePull::new(Arc::clone(&registry), Arc::clone(&log));
    let pull = Pull::new(
        &store,
        &credentials,
        &before_pull,
        &NothingElsewhere,
        limits,
    );
    let headers = [("Authorization", b"Bearer john-phone".as_slice())];

    let deep_id = format!(r#"{}"x"{}"#, "[".repeat(990), "]".repeat(990));
    let deep_key = CursorKey::new(
        "card",
        RecordId::new(&Json::parse(deep_id.as_bytes()).unwrap()).unwrap(),
    );
    let deep_cursor = Cursor::new(
        "Epoch one",
        CursorMode::Live,
        Seq::new(1).unwrap(),
        Some(deep_key),
    )
    .unwrap();
    let scopes = [
        ("", "null".to_string()),
        ("self/", "null".to_string()),
        ("tree/", "null".to_string()),
        ("self/overlay/", "null".to_string()),
        ("device/probe", "null".to_string()),
        ("self/probe/extra", "null".to_string()),
        ("self/probe", format!(r#""{}""#, deep_cursor.encode())),
        (
            "self/probe",
            r#""eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjo5MDA3MTk5MjU0NzQwOTkzfQ""#.to_string(),
        ),
        (
            "self/probe",
            r#""eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjotMX0""#.to_string(),
        ),
        ("self/probe", r#""bm90IGpzb24""#.to_string()),
        ("self/probe", r#""=""#.to_string()),
    ];
    let wanted: Vec<String> = scopes
        .iter()
        .map(|(scope, cursor)| format!(r#"{{"cursor":{cursor},"scope":"{scope}"}}"#))
        .collect();
    let request = format!(r#"{{"scopes":[{}]}}"#, wanted.join(","));
    let deep_body = format!("{}{}", "[".repeat(1001), "]".repeat(1001));

    let bodies = [request.as_bytes(), deep_body.as_bytes(), &[0xff, 0xfe]];
    let answers = bodies.map(|bytes| {
        let received = Received::new(Some("6"), &headers, bytes);
        let answer = log.record_run(pull.run(&received, EpochMs::new(1_000_000).unwrap())).unwrap();
        (answer.status().get(), body(&answer).unwrap())
    });

    let [(status, pulled), (deep_status, _), (bytes_status, _)] = answers;
    let pages = pulled.get("pages").unwrap().as_array().unwrap();
    let kinds: Vec<(&str, &str, Option<&Json>)> = pages
        .iter()
        .map(|page| {
            (
                page.get("scope").unwrap().as_str().unwrap(),
                page.get("kind").unwrap().as_str().unwrap(),
                page.get("cursor"),
            )
        })
        .collect();
    let at_head = Json::parse(br#""eyJlIjoiRXBvY2ggb25lIiwibSI6ImxpdmUiLCJzIjoxfQ""#).unwrap();
    assert_eq!([status, deep_status, bytes_status], [200, 400, 400]);
    assert_eq!(
        kinds,
        [
            ("", "not-found", None),
            ("self/", "not-found", None),
            ("tree/", "not-found", None),
            ("self/overlay/", "not-found", None),
            ("device/probe", "not-found", None),
            ("self/probe/extra", "not-found", None),
            ("self/probe", "rows", Some(&at_head)),
            ("self/probe", "reset", None),
            ("self/probe", "reset", None),
            ("self/probe", "reset", None),
            ("self/probe", "reset", None),
        ]
    );
}
