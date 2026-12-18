use std::slice;
use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use sync_conformance::relay::Relay;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, ReplicaId, ScopeKey, TreeId};
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::IntentNumber;
use sync_postgres::store::PgStore;
use sync_probe::binding::ProbeBinding;
use sync_probe::postgres::PgProbeTables;
use sync_server::access::Reader;
use sync_server::admission::bounds::Bounds;
use sync_server::admission::result::Admitted;
use sync_server::engine::ServedStore;
use sync_server::ports::product::Origin;
use sync_server::ports::store::{LockMode, ScopeLocks, ScopeRepository, Store, WriteTransaction};
use sync_server::runtimes::{InlineRuntime, TokioRuntime};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::database::with_database;
use crate::reads::four_trees;
use crate::watched::{Watch, WatchedStore};
use crate::{ProbeEngine, finished};

// Jane's public board, its tree titled and holding two alive tags, a link and a dead tag.
fn janes_plan() -> &'static str {
    r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0},
        "accounts": {"Jane Doe": {"name": "Jane Doe"}, "John Doe": {"name": "John Doe"}, "Kate Roe": {"name": "Kate Roe"}},
        "scopes": {
            "acct:Jane Doe/probe": {"kind": "product", "owner": "Jane Doe", "state": "alive", "seq": 1, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
            "tree:b_00000001": {"kind": "tree", "owner": "Jane Doe", "state": "alive", "seq": 5, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:Jane Doe/probe#board#b_00000001"}},
        "rows": {
            "acct:Jane Doe/probe": [
                {"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                 "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_00000001": [
                {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_bbbbbbbbbbbb"], "visibility": ["public", "1000:0:srv"]},
                 "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                 "f": {"label": ["Oak", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 2, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "elm", "life": ["alive", "1000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                 "f": {"label": ["Elm", "1000:0:r_bbbbbbbbbbbb"]}, "seq": 3, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "ash", "life": ["dead", "2000:0:r_bbbbbbbbbbbb"], "born": "1000:0:r_bbbbbbbbbbbb",
                 "seq": 4, "rc": 1000, "ru": 2000},
                {"t": "link", "id": ["elm", "oak"], "life": ["alive", "1000:0:r_bbbbbbbbbbbb"],
                 "f": {"strength": [5, "1000:0:r_bbbbbbbbbbbb"]}, "seq": 5, "rc": 1000, "ru": 1000}]}}"#
}

// An account's replica at one of its numbers; `a` and `b` name two replicas of any account.
fn replica(letter: char, n: u64) -> Origin {
    Origin::Replica {
        replica: ReplicaId::new(&format!("rp_{}", String::from(letter).repeat(32))).unwrap(),
        n: IntentNumber::new(n).unwrap(),
    }
}

// An answer in a line: whether it is the stored one, then each record its write map names, or its
// refusal.
fn described(admitted: &Admitted) -> String {
    let answered = match admitted {
        Admitted::Answered(_) => "answered",
        Admitted::Stored(_) => "stored",
    };
    let result = admitted.to_json();
    if let Some(code) = result.get("code") {
        return format!("{answered} refused {}", code.as_str().unwrap());
    }

    let mut line = format!("{answered} ok");
    let written = result.get("write").and_then(Json::as_array).unwrap_or_default();
    for entry in written {
        line.push_str(&format!(
            " {}",
            entry.get("id").and_then(Json::as_str).unwrap()
        ));
        if let Some(from) = entry.get("from").and_then(Json::as_str) {
            line.push_str(&format!(" from {from}"));
        }
    }
    line
}

// Every command in turn, with the retries that replay one, as John's two replicas and the server send
// them; the first start is refused after the command has run.
fn johns_calls() -> Vec<(Origin, Json)> {
    let calls = [
        (
            replica('a', 1),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00001", "startedAt": 5000, "join": true}},
                "d": [{"t": "lap", "id": "lap00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                       "f": {"runId": ["run00009", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        ),
        (
            replica('a', 2),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00001", "startedAt": 5000, "join": true}}}"#,
        ),
        (
            replica('b', 1),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00002", "startedAt": 6000, "join": true}}}"#,
        ),
        (
            replica('b', 2),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00002", "startedAt": 6000, "join": true}}}"#,
        ),
        (
            replica('a', 3),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.end", "args": {"runId": "run00001", "endedAt": 900000}}}"#,
        ),
        (
            replica('a', 4),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00003", "startedAt": 7000, "join": false}}}"#,
        ),
        (
            Origin::Server { request: None },
            r#"{"scope": "self/probe", "cmd": {"name": "probe.tick", "args": {}}}"#,
        ),
        (
            replica('a', 5),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_0000000a"}}}"#,
        ),
        (
            replica('b', 3),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_0000000a"}}}"#,
        ),
        (
            replica('a', 6),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000b"}}}"#,
        ),
        (
            replica('b', 4),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000c"}}}"#,
        ),
        (
            replica('a', 7),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000a", "child": "b_0000000d", "title": "Big plan"}}}"#,
        ),
        (
            replica('b', 5),
            r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000a", "child": "b_0000000d", "title": "Big plan"}}}"#,
        ),
        (
            replica('a', 8),
            r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.adopt", "args": {"tag": "fir", "label": "Oak"}}}"#,
        ),
        (
            replica('a', 9),
            r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.captureTree", "args": {}},
                "d": [{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "life": ["dead", "9000:0:r_aaaaaaaaaaaa"]}]}"#,
        ),
        (
            replica('a', 9),
            r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.captureTree", "args": {}},
                "d": [{"t": "tag", "id": "oak", "born": "1000:0:r_bbbbbbbbbbbb", "life": ["dead", "9000:0:r_aaaaaaaaaaaa"]}]}"#,
        ),
        (
            replica('a', 10),
            r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.adopt", "args": {"tag": "fir", "label": "Oak"}}}"#,
        ),
    ];
    let parsed =
        |(origin, intent): (Origin, &str)| (origin, Json::parse(intent.as_bytes()).unwrap());
    calls.into_iter().map(parsed).collect()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_commands_leave_in_postgres_the_answers_the_state_and_the_findings_they_leave_in_memory()
 {
    with_database("commands_parity", async |options, _| {
        let now = EpochMs::new(1_000_000).unwrap();
        let watch = Arc::new(Watch::default());
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let in_memory =
            ProbeEngine::new(janes_plan(), now, &watch, binding(), InlineRuntime::new()).unwrap();
        let in_postgres = ProbeEngine::in_postgres(
            options,
            janes_plan(),
            now,
            &watch,
            binding(),
            InlineRuntime::new(),
        );
        let in_postgres = in_postgres.await.unwrap();
        let john = AccountId::new("John Doe").unwrap();

        let mut memory_answers = Vec::new();
        let mut postgres_answers = Vec::new();
        for (origin, intent) in johns_calls() {
            memory_answers.push(in_memory.admit(&john, &origin, &intent).await.unwrap());
            postgres_answers.push(in_postgres.admit(&john, &origin, &intent).await.unwrap());
        }

        let tables = in_memory.engine().store().store().snapshot().unwrap();
        let mut read = in_postgres.engine().store().read().await.unwrap();
        let findings = PgProbeTables::new(read.connection()).find_all().await.unwrap();
        let lines: Vec<String> = memory_answers.iter().map(described).collect();

        assert_eq!(
            lines,
            [
                "answered refused parent-dead",
                "answered ok run00001",
                "answered ok run00001 from run00002",
                "answered ok run00001 from run00002",
                "answered ok run00001",
                "answered ok run00003",
                "answered ok",
                "answered ok b_0000000a",
                "answered ok b_0000000a",
                "answered ok b_0000000b",
                "answered ok b_0000000b from b_0000000c",
                "answered ok b_0000000d",
                "answered ok b_0000000d",
                "answered ok oak from fir",
                "answered ok",
                "stored ok",
                "answered ok fir",
            ]
        );
        assert_eq!(postgres_answers, memory_answers);
        assert_eq!(
            in_postgres.dumped().await.unwrap(),
            in_memory.dumped().unwrap()
        );
        assert_eq!(findings, tables.product().writes());
    })
    .await;
}

// Each call as the server sends it for John, in a line.
fn answered(calls: &[&str], state: &str, bounds: Bounds) -> Vec<String> {
    let binding = ProbeBinding::new().unwrap().into_binding();
    let now = EpochMs::new(1_000_000).unwrap();
    let watch = Arc::new(Watch::default());
    let engine = ProbeEngine::new(state, now, &watch, binding, InlineRuntime::new()).unwrap();
    let engine = engine.with_bounds(bounds);
    let john = AccountId::new("John Doe").unwrap();
    let server = Origin::Server { request: None };

    let calls = calls.iter().map(|intent| Json::parse(intent.as_bytes()).unwrap());
    calls
        .map(|intent| described(&finished(engine.admit(&john, &server, &intent)).unwrap()))
        .collect()
}

#[test]
fn a_run_ends_at_its_start_or_ten_minutes_after_it_and_a_start_of_the_open_run_joins_itself() {
    let open_run = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
        "scopes": {"acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
        "rows": {"acct:John Doe/probe": [
            {"t": "run", "id": "run00001", "life": ["alive", "400000:0:srv"], "born": "400000:0:srv",
             "f": {"startedAt": [400000, "400000:0:srv"]}, "seq": 1, "rc": 400000, "ru": 400000}]}}"#;
    let start_itself = r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00001", "startedAt": 5000, "join": true}}}"#;
    let start_next = r#"{"scope": "self/probe", "cmd": {"name": "probe.start", "args": {"id": "run00002", "startedAt": 5000, "join": true}}}"#;
    let end_before = r#"{"scope": "self/probe", "cmd": {"name": "probe.end", "args": {"runId": "run00001", "endedAt": 399999}}}"#;
    let end_at_start = r#"{"scope": "self/probe", "cmd": {"name": "probe.end", "args": {"runId": "run00001", "endedAt": 400000}}}"#;
    let tick = r#"{"scope": "self/probe", "cmd": {"name": "probe.tick", "args": {}}}"#;

    let ended = answered(
        &[start_itself, end_before, end_at_start, start_next],
        open_run,
        Bounds::new(),
    );
    let ticked = answered(&[tick, start_next], open_run, Bounds::new());

    assert_eq!(
        ended,
        [
            "answered ok run00001 from run00001",
            "answered refused invalid",
            "answered ok run00001",
            "answered ok run00002",
        ]
    );
    assert_eq!(ticked, ["answered ok", "answered ok run00002"]);
}

#[test]
fn a_replay_answers_past_a_stale_guard_and_a_call_that_differs_from_the_first_is_no_replay() {
    let copy = r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_0000000a"}}}"#;
    let copy_of_itself = r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_0000000a", "dst": "b_0000000a"}}}"#;
    let branch_off_itself = r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000e", "child": "b_0000000e", "title": "Big plan"}}}"#;
    let sprout = r#"{"scope": "self/probe", "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000b"}}}"#;
    let guarded = |scope: &str, guard: &str, name: &str, args: &str| {
        format!(
            r#"{{"scope": "{scope}", "guard": [{guard}], "cmd": {{"name": "{name}", "args": {args}}}}}"#
        )
    };
    let stale_board =
        r#"{"t": "board", "id": "b_0000000a", "field": "parent", "stamp": "900:0:r_aaaaaaaaaaaa"}"#;
    let stale_tag =
        r#"{"t": "tag", "id": "oak", "field": "label", "stamp": "900:0:r_aaaaaaaaaaaa"}"#;
    let copy_again = guarded(
        "self/probe",
        stale_board,
        "probe.copy",
        r#"{"src": "b_00000001", "dst": "b_0000000a"}"#,
    );
    let sprout_again = guarded(
        "self/probe",
        stale_board,
        "probe.sprout",
        r#"{"board": "b_0000000a", "tag": "oak", "child": "b_0000000c"}"#,
    );
    let sprout_elsewhere = guarded(
        "self/probe",
        stale_board,
        "probe.sprout",
        r#"{"board": "b_0000000a", "tag": "elm", "child": "b_0000000c"}"#,
    );
    let adopt_again = guarded(
        "tree/b_0000000a",
        stale_tag,
        "probe.adopt",
        r#"{"tag": "fir", "label": "Oak"}"#,
    );
    let adopt_another = guarded(
        "tree/b_0000000a",
        stale_tag,
        "probe.adopt",
        r#"{"tag": "fir", "label": "Fir"}"#,
    );

    let answers = answered(
        &[
            copy,
            &copy_again,
            copy_of_itself,
            branch_off_itself,
            sprout,
            &sprout_again,
            &sprout_elsewhere,
            &adopt_again,
            &adopt_another,
        ],
        janes_plan(),
        Bounds::new(),
    );

    assert_eq!(
        answers,
        [
            "answered ok b_0000000a",
            "answered ok b_0000000a",
            "answered refused id-taken",
            "answered refused invalid",
            "answered ok b_0000000b",
            "answered ok b_0000000b from b_0000000c",
            "answered refused stale",
            "answered ok oak from fir",
            "answered refused stale",
        ]
    );
}

#[test]
fn a_copy_onto_an_id_in_use_still_answers_not_found_for_a_source_the_caller_cannot_read() {
    let copied = |src: &str| {
        format!(
            r#"{{"scope": "self/probe", "cmd": {{"name": "probe.copy", "args": {{"src": "{src}", "dst": "b_00000004"}}}}}}"#
        )
    };
    let calls = [
        copied("b_00000001"),
        copied("b_00000002"),
        copied("b_00000009"),
        copied("b_00000003"),
    ];

    let answers = answered(
        &calls.each_ref().map(String::as_str),
        &four_trees(),
        Bounds::new(),
    );

    assert_eq!(
        answers,
        [
            "answered refused not-found",
            "answered refused not-found",
            "answered refused not-found",
            "answered refused id-taken",
        ]
    );
}

#[test]
fn no_command_creates_a_board_or_a_tag_under_an_id_in_use_and_says_so_before_its_writes_are_counted()
 {
    let ids_in_use = r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
        "scopes": {
            "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
            "tree:b_0000000a": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 2, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#board#b_0000000a"},
            "tree:b_0000000b": {"kind": "tree", "owner": "John Doe", "state": "dead", "deadAt": 2000, "seq": 0, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#board#b_0000000b"},
            "tree:b_0000000c": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 0, "counters": {},
                "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                "governedBy": "acct:John Doe/probe#board#b_0000000c"}},
        "rows": {
            "acct:John Doe/probe": [
                {"t": "board", "id": "b_0000000a", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv", "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "board", "id": "b_0000000b", "life": ["dead", "2000:0:srv"], "born": "1000:0:srv", "seq": 2, "rc": 1000, "ru": 2000},
                {"t": "board", "id": "b_0000000c", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv", "seq": 1, "rc": 1000, "ru": 1000}],
            "tree:b_0000000a": [
                {"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000},
                {"t": "tag", "id": "ash", "life": ["dead", "2000:0:srv"], "born": "1000:0:srv", "seq": 2, "rc": 1000, "ru": 2000}]}}"#;
    let onto_ids_in_use = [
        r#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_0000000a", "dst": "b_0000000b"}}}"#,
        r#"{"scope": "self/probe", "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000b"}}}"#,
        r#"{"scope": "self/probe", "cmd": {"name": "probe.branch", "args": {"parent": "b_0000000a", "child": "b_0000000c", "title": "Big plan"}}}"#,
        r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.adopt", "args": {"tag": "ash", "label": "Ash"}}}"#,
    ];
    let onto_fresh_ids = [
        r#"{"scope": "self/probe", "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000d"}}}"#,
        r#"{"scope": "tree/b_0000000a", "cmd": {"name": "probe.adopt", "args": {"tag": "fir", "label": "Fir"}}}"#,
    ];
    let one_byte = Bounds::new().shrink_effects(ByteCount::new(1));

    let taken = answered(&onto_ids_in_use, ids_in_use, one_byte);
    let counted = answered(&onto_fresh_ids, ids_in_use, one_byte);

    assert_eq!(taken, ["answered refused id-taken"; 4]);
    assert_eq!(counted, ["answered refused too-large"; 2]);
}

// John's and Kate's products of a board and `rows` open runs each, their boards' trees of as many tags.
fn two_products(rows: usize) -> String {
    let mut scopes = Vec::new();
    let mut held = Vec::new();
    for (account, letter) in [("John Doe", "a"), ("Kate Roe", "b")] {
        let product = format!("acct:{account}/probe");
        let board = format!("b_{letter}0000001");
        let head = format!(
            r#""owner": "{account}", "state": "alive", "seq": 100, "counters": {{}}, "digest": "{}""#,
            "0".repeat(64)
        );
        scopes.push(format!(r#""{product}": {{"kind": "product", {head}}}"#));
        scopes.push(format!(
            r#""tree:{board}": {{"kind": "tree", {head}, "governedBy": "{product}#board#{board}"}}"#
        ));

        let born = r#""born": "1000:0:r_cccccccccccc", "life": ["alive", "1000:0:r_cccccccccccc"], "rc": 1000, "ru": 1000"#;
        let runs = (0..rows).map(|n| {
            format!(
                r#"{{"t": "run", "id": "run{letter}{n:04}", {born}, "f": {{"startedAt": [1000, "1000:0:r_cccccccccccc"]}}, "seq": {}}}"#,
                n + 2
            )
        });
        let runs: Vec<String> = runs.collect();
        let tags = (0..rows).map(|n| {
            format!(
                r#"{{"t": "tag", "id": "tag{n:04}", {born}, "f": {{"label": ["Label {n}", "1000:0:r_cccccccccccc"]}}, "seq": {}}}"#,
                n + 2
            )
        });
        let tags: Vec<String> = tags.collect();
        held.push(format!(
            r#""{product}": [{{"t": "board", "id": "{board}", {born}, "seq": 1}}, {}]"#,
            runs.join(", ")
        ));
        held.push(format!(r#""tree:{board}": [{}]"#, tags.join(", ")));
    }

    format!(
        r#"{{"epoch": "ep-1", "clock": {{"ms": 0, "counter": 0}},
            "accounts": {{"John Doe": {{"name": "John Doe"}}, "Kate Roe": {{"name": "Kate Roe"}}}},
            "scopes": {{{}}}, "rows": {{{}}}}}"#,
        scopes.join(", "),
        held.join(", ")
    )
}

// Each command beside so many deltas of its own scope, over an account's board and tree of that letter.
fn calls_beside_deltas(letter: char, deltas: usize) -> Vec<(String, Json)> {
    let commands = [
        ("self/probe", r#""probe.tick", "args": {}"#),
        (
            "self/probe",
            r#""probe.start", "args": {"id": "runx9001", "startedAt": 5000, "join": true}"#,
        ),
        (
            "self/probe",
            r#""probe.start", "args": {"id": "runx9002", "startedAt": 5000, "join": true}"#,
        ),
        (
            "self/probe",
            r#""probe.end", "args": {"runId": "runx9001", "endedAt": 900000}"#,
        ),
        (
            "self/probe",
            r#""probe.copy", "args": {"src": "b_x0000001", "dst": "b_x0000002"}"#,
        ),
        (
            "self/probe",
            r#""probe.sprout", "args": {"board": "b_x0000001", "tag": "tag0000", "child": "b_x0000003"}"#,
        ),
        (
            "self/probe",
            r#""probe.branch", "args": {"parent": "b_x0000001", "child": "b_x0000004", "title": "Big plan"}"#,
        ),
        ("self/probe", r#""probe.capture", "args": {}"#),
        (
            "tree/b_x0000001",
            r#""probe.adopt", "args": {"tag": "fir", "label": "Fir"}"#,
        ),
        ("tree/b_x0000001", r#""probe.captureTree", "args": {}"#),
    ];

    let mut calls = Vec::new();
    for (call, (scope, command)) in commands.into_iter().enumerate() {
        let written = (1..=deltas).map(|n| {
            if scope == "self/probe" {
                return format!(
                    r#"{{"t": "day", "id": "20{call:02}-01-{n:02}", "life": ["alive", null], "f": {{"score": [5, null]}}}}"#
                );
            }
            format!(
                r#"{{"t": "tag", "id": "new{call}{n}", "born": null, "life": ["alive", null], "f": {{"label": ["New {call} {n}", null]}}}}"#
            )
        });
        let written: Vec<String> = written.collect();

        let intent = format!(
            r#"{{"scope": "{scope}", "cmd": {{"name": {command}}}, "d": [{}]}}"#,
            written.join(", ")
        );
        let intent =
            intent.replace("_x", &format!("_{letter}")).replace("runx", &format!("run{letter}"));
        let name = command.split('"').nth(1).unwrap().to_string();
        calls.push((name, Json::parse(intent.as_bytes()).unwrap()));
    }
    calls
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_command_sends_as_many_statements_beside_many_rows_and_deltas_as_beside_one() {
    let john = AccountId::new("John Doe").unwrap();
    let server = Origin::Server { request: None };

    let mut counted = Vec::new();
    for (database, rows, deltas) in [("beside_one", 1, 1), ("beside_many", 60, 25)] {
        with_database(database, async |options, _| {
            let binding = || ProbeBinding::new().unwrap().into_binding();
            let state = two_products(rows);
            let now = EpochMs::new(1_000_000).unwrap();
            let watch = Arc::new(Watch::default());
            let seeded = ProbeEngine::in_postgres(
                options.clone(),
                &state,
                now,
                &watch,
                binding(),
                InlineRuntime::new(),
            );
            seeded.await.unwrap();

            let relay = Relay::new(&options).await.unwrap();
            let engine = ProbeEngine::beside(
                relay.options().clone(),
                PgPoolOptions::new().max_connections(1),
                now,
                &watch,
                binding(),
                InlineRuntime::new(),
            );
            let engine = engine.await.unwrap();
            let pool = engine.engine().store().store().pool();
            relay.take_once_idle(pool).await.unwrap();

            let mut statements = Vec::new();
            for (name, call) in calls_beside_deltas('a', deltas) {
                let answer = engine.admit(&john, &server, &call).await.unwrap();
                let sent = relay.take_once_idle(pool).await.unwrap().statements();

                assert!(
                    !described(&answer).contains("refused"),
                    "{name}: {}",
                    described(&answer)
                );
                statements.push(format!("{name} {}: {sent}", described(&answer)));
            }
            counted.push(statements);
        })
        .await;
    }

    assert_eq!(counted[0].len(), 10);
    assert_eq!(counted[1], counted[0]);
}

// Lets the first server's commit go once the second's admission waits for a lock it holds, as one of these wait events.
pub(crate) async fn let_go_at_a_lock_wait(
    pool: &PgPool,
    wait_events: &[&str],
    held: OwnedMutexGuard<()>,
) {
    for _ in 0..1000 {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity
             where datname = current_database() and wait_event_type = 'Lock' and wait_event = any($1)",
        )
        .bind(wait_events)
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting == 1 {
            drop(held);
            return;
        }

        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    panic!("the second admission never waited for the first on {wait_events:?}");
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_replicas_starting_a_run_on_two_servers_at_once_share_the_one_run() {
    with_database("starts_at_once", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let first_watch = Arc::new(Watch::default());
        let first_server = ProbeEngine::in_postgres(
            options.clone(),
            janes_plan(),
            now,
            &first_watch,
            binding(),
            TokioRuntime::new(),
        );
        let first_server = first_server.await.unwrap();
        let second_watch = Arc::new(Watch::default());
        let second_binding = binding();
        let registry = Arc::clone(second_binding.registry());
        let second_store = PgStore::new(options, PgPoolOptions::new(), registry);
        let second_store = WatchedStore::new(second_store, Arc::clone(&second_watch));
        let second_server = ProbeEngine::over(
            ServedStore::new(second_store, first_server.engine().epoch().clone()),
            first_server.engine().clock().current(),
            now,
            second_binding,
            TokioRuntime::new(),
        );
        let second_server = second_server.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let start = |id: &str| {
            let intent = format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.start", "args": {{"id": "{id}", "startedAt": 5000, "join": true}}}}}}"#
            );
            Json::parse(intent.as_bytes()).unwrap()
        };
        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);

        let phones_origin = replica('a', 1);
        let phones_start = start("run00001");
        let phone = first_server.admit(&john, &phones_origin, &phones_start);
        let laptop = async {
            first_watch.reach_pause().await;
            second_server.admit(&john, &replica('b', 1), &start("run00002")).await
        };
        let (phone, laptop, ()) = tokio::join!(phone, laptop, let_go_at_a_lock_wait(&pool, &["advisory"], held));

        let attempts = [&first_watch, &second_watch].map(|watch| {
            watch.calls().iter().filter(|call| **call == "write").count()
        });
        let runs: Vec<String> =
            sqlx::query_scalar("select convert_from(id, 'UTF8') from sync.rows where type = 'run'")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            [phone, laptop].map(|answer| described(&answer.unwrap())),
            ["answered ok run00001", "answered ok run00001 from run00002"]
        );
        assert_eq!(attempts, [1, 1]);
        assert_eq!(runs, [r#""run00001""#]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn two_accounts_copying_onto_one_fresh_board_on_two_servers_at_once_make_it_for_the_first_alone()
 {
    with_database("copies_at_once", async |options, pool| {
        let now = EpochMs::new(1_000_000).unwrap();
        let binding = || ProbeBinding::new().unwrap().into_binding();
        let first_watch = Arc::new(Watch::default());
        let first_server = ProbeEngine::in_postgres(
            options.clone(),
            janes_plan(),
            now,
            &first_watch,
            binding(),
            TokioRuntime::new(),
        );
        let first_server = first_server.await.unwrap();
        let second_watch = Arc::new(Watch::default());
        let second_binding = binding();
        let registry = Arc::clone(second_binding.registry());
        let second_store = PgStore::new(options, PgPoolOptions::new(), registry);
        let second_store = WatchedStore::new(second_store, Arc::clone(&second_watch));
        let second_server = ProbeEngine::over(
            ServedStore::new(second_store, first_server.engine().epoch().clone()),
            first_server.engine().clock().current(),
            now,
            second_binding,
            TokioRuntime::new(),
        );
        let second_server = second_server.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let kate = AccountId::new("Kate Roe").unwrap();
        let copy = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.copy", "args": {"src": "b_00000001", "dst": "b_0000000a"}}}"#,
        )
        .unwrap();
        let before_commit = Arc::new(Mutex::new(()));
        let held = Arc::clone(&before_commit).lock_owned().await;
        first_watch.pause("commit", before_commit);

        let johns_origin = replica('a', 1);
        let johns = first_server.admit(&john, &johns_origin, &copy);
        let kates = async {
            first_watch.reach_pause().await;
            second_server.admit(&kate, &replica('b', 1), &copy).await
        };
        let (johns, kates, ()) = tokio::join!(johns, kates, let_go_at_a_lock_wait(&pool, &["advisory"], held));

        let rows: Vec<String> = sqlx::query_scalar(
            "select s.key || ' ' || convert_from(r.id, 'UTF8')
             from sync.rows r join sync.scopes s on s.id = r.scope_id
             where r.type = 'board' or s.key = 'tree:b_0000000a'
             order by s.key, r.type, r.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let copies: Vec<String> = sqlx::query_scalar("select scope || ' ' || dst from probe.copies")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(
            [johns, kates].map(|answer| described(&answer.unwrap())),
            ["answered ok b_0000000a", "answered refused id-taken"]
        );
        assert_eq!(
            second_watch.calls(),
            [
                "write",
                "replicas.bind",
                "scopes.find",
                "scopes.lock",
                "product.find_copy",
                "rows.lock",
                "rows.lock_ids",
                "rows.find_holders",
                "scopes.find",
                "rows.lock",
                "rows.lock_ids",
                "rows.find_holders",
                "scopes.find",
                "rollback",
                "write",
                "replicas.bind",
                "commit",
            ]
        );
        assert_eq!(
            rows,
            [
                r#"acct:Jane Doe/probe "b_00000001""#,
                r#"acct:John Doe/probe "b_0000000a""#,
                r#"tree:b_0000000a ["elm","oak"]"#,
                r#"tree:b_0000000a "meta""#,
                r#"tree:b_0000000a "elm""#,
                r#"tree:b_0000000a "oak""#,
            ]
        );
        assert_eq!(copies, ["acct:John Doe/probe b_0000000a"]);
    })
    .await;
}

// engine.md §6.1 steps 7 and 8: a replay is found in its own scope before its guards, and reads the tree of its step
// only under step 8's one lock pass, so another server's writer of that tree waits for it and finds the step revived.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_replay_past_a_stale_guard_holds_the_tree_it_revives_a_step_in_so_another_servers_writer_waits()
 {
    with_database("replay_locks", async |options, pool| {
        let watch = Arc::new(Watch::default());
        let server = ProbeEngine::in_postgres(
            options.clone(),
            r#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
                "scopes": {
                    "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 2, "counters": {"card": 1},
                        "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                    "tree:b_0000000a": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 1, "counters": {},
                        "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_0000000a"}},
                "rows": {
                    "acct:John Doe/probe": [
                        {"t": "board", "id": "b_0000000a", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                         "seq": 1, "rc": 1000, "ru": 1000},
                        {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                         "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 1000}],
                    "tree:b_0000000a": [
                        {"t": "tag", "id": "oak", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                         "f": {"label": ["Oak", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}]}}"#,
            EpochMs::new(1_000_000).unwrap(),
            &watch,
            ProbeBinding::new().unwrap().into_binding(),
            TokioRuntime::new(),
        );
        let server = server.await.unwrap();
        let registry = Arc::clone(server.engine().binding().registry());
        let other_store = PgStore::new(options, PgPoolOptions::new(), registry);

        let john = AccountId::new("John Doe").unwrap();
        let sprout = Json::parse(
            br#"{"scope": "self/probe", "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "1000:0:r_aaaaaaaaaaaa"}],
                 "cmd": {"name": "probe.sprout", "args": {"board": "b_0000000a", "tag": "oak", "child": "b_0000000b"}}}"#,
        )
        .unwrap();
        let retitled = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                 "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();
        let felled = Json::parse(
            br#"{"scope": "tree/b_0000000a", "d": [{"t": "tag", "id": "oak", "born": "1000:0:r_aaaaaaaaaaaa",
                 "life": ["dead", "2000:0:r_aaaaaaaaaaaa"]}]}"#,
        )
        .unwrap();
        let mut answers = Vec::new();
        for (n, intent) in [(1, &sprout), (2, &retitled), (3, &felled)] {
            let answer = server.admit(&john, &replica('a', n), intent).await.unwrap();
            answers.push(described(&answer));
        }

        let after_its_locks = Arc::new(Mutex::new(()));
        let held = Arc::clone(&after_its_locks).lock_owned().await;
        watch.clear();
        watch.pause_after(2, "rows.lock", after_its_locks);
        let laptops_origin = replica('b', 1);
        let replayed = server.admit(&john, &laptops_origin, &sprout);
        let written = async {
            watch.reach_pause().await;
            let tree = ScopeKey::tree(&TreeId::new("b_0000000a").unwrap());
            let mut writer = other_store.maintain().await.unwrap();
            let heads = writer.scopes().find(slice::from_ref(&tree)).await.unwrap();
            let writable = Reader::new(Some(&john)).writable(&tree, heads.first()).unwrap();

            let mut locks = ScopeLocks::new();
            locks.lock(&writable, LockMode::NoKeyUpdate);
            let held_scopes = writer.scopes().lock(&locks).await.unwrap();
            writer.rollback().await.unwrap();
            held_scopes[0].head().seq().get()
        };
        let (replayed, seq_found, ()) =
            tokio::join!(replayed, written, let_go_at_a_lock_wait(&pool, &["transactionid", "tuple"], held));
        answers.push(described(&replayed.unwrap()));

        let oak: Vec<String> = sqlx::query_scalar(
            r#"select state || ' at ' || seq::text from sync.rows where id = '"oak"'"#,
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            answers,
            [
                "answered ok b_0000000b",
                "answered ok",
                "answered ok",
                "answered ok b_0000000b"
            ]
        );
        assert_eq!(
            watch.calls(),
            [
                "write",
                "replicas.bind",
                "scopes.lock",
                "rows.lock",
                "product.find_by_value",
                "rows.lock",
                "scopes.find",
                "scopes.find",
                "scopes.lock",
                "rows.lock",
                "rows.lock",
                "product.write",
                "commit",
            ]
        );
        assert_eq!(seq_found, 3);
        assert_eq!(oak, ["present at 3"]);
    })
    .await;
}
