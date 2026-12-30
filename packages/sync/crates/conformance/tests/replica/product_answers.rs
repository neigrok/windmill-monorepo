use std::collections::BTreeSet;
use std::fs;
use std::sync::{Arc, Mutex};

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::{DoorHost, DoorOutcome};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::ProductName;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::errors::Refusal;
use sync_replica::hooks::answered_push::{
    HeardResult, HeardResults, KeptRow, RenamedRecord, ResultEdits,
};
use sync_replica::hooks::questions::{Hook, Hooks, MetRows, ProductHooks, RowValues};
use sync_replica::replica::Replica;

// What a product does with the answers of its pushes beyond the corpus's tables: a tally it keeps of all the server took, a notice it takes back, and two pictures that come to be of one run.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// Counts on its rack what the server took, dismisses what tells of the first task once a later one is in, and makes two pictures of one run a list. It keeps how many results it was asked of at once, result by result.
#[derive(Debug, Default)]
struct Tally {
    // A key no row of the probe takes, written with every result where the test sets one.
    astray: Option<&'static str>,
    // A notice nobody was told of, dismissed with every result where the test sets one.
    unknown: Option<&'static str>,
    // Every picture a rename moves comes under the key of the run the server knows, whichever run it was of.
    gathers: bool,
    asked_at_once: Mutex<Vec<usize>>,
}

impl ProductHooks for Tally {
    fn hooks(&self) -> Hooks {
        let probe = || ProductName::new("probe").unwrap();
        Hooks::default()
            .with_hook(Hook::PushResults, probe(), &["rack"])
            .with_hook(Hook::RenamedRows, probe(), &["picture"])
            .with_hook(Hook::LandedRows, probe(), &["picture"])
    }

    fn pending_rows(&self, _product: &ProductName, _rows: &RowValues) -> BTreeSet<Box<str>> {
        unreachable!("no account changes here")
    }

    fn adopted_rows(&self, _product: &ProductName, _met: &MetRows) -> RowValues {
        unreachable!("no account changes here")
    }

    fn ending_rows(&self, _product: &ProductName, _rows: &RowValues) -> BTreeSet<Box<str>> {
        unreachable!("no account changes here")
    }

    fn push_result(
        &self,
        _product: &ProductName,
        heard: &HeardResult,
        over: &HeardResults,
    ) -> ResultEdits {
        self.asked_at_once.lock().unwrap().push(over.results().len());
        let mut edits = ResultEdits::default();
        if let Some(row_key) = self.astray {
            edits = edits.with_row(row_key, Json::Bool(true));
        }
        if let Some(notice) = self.unknown {
            edits = edits.dismissing(notice);
        }
        if heard.result().get("s").unwrap().as_str() != Some("ok") {
            return edits;
        }

        let first = over.notices().iter().filter(|(_, told)| {
            let told = Canonical::new(told).into_string();
            told.contains("Task 1\"")
        });
        for (notice, _) in first {
            edits = edits.dismissing(notice);
        }
        let taken = over.rows().rows().get("rack").and_then(|rack| rack.get("taken"));
        let taken = taken.map_or(0, |taken| taken.as_number().unwrap().safe_count().unwrap());
        let rack = ObjectBuilder::new().json("taken", Json::Number(Number::count(taken + 1)));
        edits.with_row("rack", rack.object())
    }

    fn renamed_row(
        &self,
        _product: &ProductName,
        renamed: &RenamedRecord,
        row_key: &str,
        value: &Json,
    ) -> KeptRow {
        let from = renamed.from().id().text().unwrap();
        let to = renamed.to().id().text().unwrap();
        if self.gathers {
            return KeptRow::new(Some(&format!("picture:{to}")), value.clone());
        }

        KeptRow::new(Some(&row_key.replace(&*from, &to)), value.clone())
    }

    fn landed_row(
        &self,
        _product: &ProductName,
        _row_key: &str,
        kept: &Json,
        moved: &Json,
    ) -> Json {
        Json::Array(Box::new([kept.clone(), moved.clone()]))
    }
}

fn tallied(tally: &Tally) -> Replica {
    let probe = Replica::new(load_probe_registry().unwrap());
    probe.with_hooks(tally.hooks()).unwrap()
}

fn cards(orders: std::ops::RangeInclusive<u64>) -> String {
    let entries = orders.map(|order| {
        format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"ready","commitOrder":{order},
                 "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/probe","gestureId":"g{order}",
                           "d":[{{"t":"card","id":"card{order:04}","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                                 "f":{{"title":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    });
    entries.collect::<Vec<String>>().join(",")
}

// John Doe's replica, with these entries and these device rows of the probe's.
fn johns(entries: &str, rows: &str) -> Json {
    json(&format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{entries}],"device":{{"probe":{rows}}}}}]}}"#
    ))
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

fn pushed(mono: u64) -> StepCall {
    StepCall::push(&json("{}"), starting_actor(), at(mono))
}

fn answered(results: &[String], mono: u64) -> StepCall {
    let step = format!(
        r#"{{"response":{{"status":200,"body":{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":{},"results":[{}]}}}}}}"#,
        results.len(),
        results.join(",")
    );
    StepCall::push_response(&json(&step), starting_actor(), at(mono), &[], &[], &[0; 8])
}

fn taken(n: u64) -> String {
    format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#)
}

fn first_replica(host: &MemoryHost<'_>) -> Json {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    device.get("replicas").unwrap().as_array().unwrap()[0].clone()
}

fn device_rows(host: &MemoryHost<'_>) -> String {
    let replica = first_replica(host);
    Canonical::new(replica.get("device").unwrap()).into_string()
}

// Forty results are three turns, and the process ends after the second. Each turn asks once of all it takes, each result is heard over the row the one before it left, and the row lands with its result: the tally is right to the last, though part of the answer was said twice.
#[test]
fn a_product_hears_every_result_once_over_what_the_one_before_it_left() {
    let tally = Arc::new(Tally::default());
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally.clone());
    host.request(&StepCall::seed_device(&johns(&cards(1..=40), "{}"))).unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let results: Vec<String> = (1..=40).map(taken).collect();
    for _ in 0..3 {
        host.decide_step(&answered(&results, 2), None).unwrap();
    }
    assert_eq!(device_rows(&host), r#"{"probe":{"rack":{"taken":32}}}"#);

    let mut next = MemoryHost::reopened(&probe, host.store().clone()).with_products(tally.clone());
    next.decide_step(&pushed(3), None).unwrap();
    while next.decide_step(&answered(&results, 4), None).unwrap().next().again() {}
    assert_eq!(device_rows(&next), r#"{"probe":{"rack":{"taken":40}}}"#);

    let asked_at_once = tally.asked_at_once.lock().unwrap().clone();
    let mut expected = vec![16; 32];
    expected.extend([8; 8]);
    assert_eq!(asked_at_once, expected);
}

// A refusal leaves a notice, so what follows it is asked about after it: the product takes the notice back with the next result, and the person sees none.
#[test]
fn a_product_dismisses_the_notice_a_result_of_the_same_answer_left() {
    let tally = Arc::new(Tally::default());
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally.clone());
    host.request(&StepCall::seed_device(&johns(&cards(1..=3), "{}"))).unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let results = [
        r#"{"n":1,"s":"refused","code":"invalid"}"#.to_string(),
        taken(2),
        taken(3),
    ];
    while host.decide_step(&answered(&results, 2), None).unwrap().next().again() {}

    let replica = first_replica(&host);
    let notices = replica.get("notices").unwrap().as_array().unwrap().iter();
    let dismissed: Vec<(&str, bool)> = notices
        .map(|notice| {
            let is_dismissed = notice.get("dismissed").is_some_and(|it| *it == Json::Bool(true));
            (notice.get("id").unwrap().as_str().unwrap(), is_dismissed)
        })
        .collect();
    assert_eq!(dismissed, [("notice:g1/0", true)]);
    assert_eq!(device_rows(&host), r#"{"probe":{"rack":{"taken":2}}}"#);
    assert_eq!(*tally.asked_at_once.lock().unwrap(), [1, 2, 2]);
}

// The server knew the run John Doe started by another id, and a picture was kept under each. They come under one key, and the product makes them one row.
#[test]
fn two_rows_a_rename_brings_under_one_key_become_what_their_product_makes_of_them() {
    let tally = Arc::new(Tally::default());
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally);
    let start = r#"{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,
                    "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                    "intent":{"scope":"self/probe","gestureId":"g1",
                              "cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000,"join":true}}},
                    "predict":[{"t":"run","id":"run00009","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"]}]}"#;
    let pictures = r#"{"picture:run00001":"Old picture","picture:run00005":"Other picture","picture:run00009":"New picture"}"#;
    host.request(&StepCall::seed_device(&johns(start, pictures))).unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let joined = r#"{"n":1,"s":"ok","seq":2,"write":[{"t":"run","id":"run00001","from":"run00009","born":"1300:0:srv"}]}"#;
    while host.decide_step(&answered(&[joined.to_string()], 2), None).unwrap().next().again() {}

    assert_eq!(
        device_rows(&host),
        r#"{"probe":{"picture:run00001":["Old picture","New picture"],"picture:run00005":"Other picture","rack":{"taken":1}}}"#
    );
}

// The process hears a card taken, one refused and the rest taken, in one turn. The product is asked anew after the refusal, over the tally it left before it, and of no more results than the turn still takes: what it said of others would be asked for again.
#[test]
fn a_product_asked_twice_in_a_turn_is_asked_over_its_own_rows_and_of_the_rest_of_the_turn_alone() {
    let tally = Arc::new(Tally::default());
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally.clone());
    host.request(&StepCall::seed_device(&johns(&cards(1..=20), "{}"))).unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let mut results: Vec<String> = (1..=20).map(taken).collect();
    results[1] = r#"{"n":2,"s":"refused","code":"invalid"}"#.to_string();
    while host.decide_step(&answered(&results, 2), None).unwrap().next().again() {}

    assert_eq!(device_rows(&host), r#"{"probe":{"rack":{"taken":19}}}"#);
    let mut expected = vec![2; 2];
    expected.extend([14; 14]);
    expected.extend([4; 4]);
    assert_eq!(*tally.asked_at_once.lock().unwrap(), expected);
}

// A product gathers all its pictures under the run the server knows. Those that move come there in the order of their old keys, after the one that stood there.
#[test]
fn rows_a_rename_moves_under_one_key_land_there_in_the_order_of_their_old_keys() {
    let tally = Arc::new(Tally {
        gathers: true,
        ..Tally::default()
    });
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally);
    let start = r#"{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,
                    "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                    "intent":{"scope":"self/probe","gestureId":"g1",
                              "cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000,"join":true}}}}"#;
    let pictures = r#"{"picture:run00005":"First picture","picture:run00007":"Second picture","picture:run00009":"Third picture"}"#;
    host.request(&StepCall::seed_device(&johns(start, pictures))).unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let joined = r#"{"n":1,"s":"ok","seq":2,"write":[{"t":"run","id":"run00001","from":"run00009","born":"1300:0:srv"}]}"#;
    while host.decide_step(&answered(&[joined.to_string()], 2), None).unwrap().next().again() {}

    assert_eq!(
        device_rows(&host),
        r#"{"probe":{"picture:run00001":[["First picture","Second picture"],"Third picture"],"rack":{"taken":1}}}"#
    );
}

// The server resolves the run to one it had, and after a restore to another. The picture moved with it once, and moves again.
#[test]
fn a_row_follows_a_record_the_server_resolves_to_another_the_second_time() {
    let tally = Arc::new(Tally::default());
    let probe = tallied(&tally);
    let mut host = MemoryHost::new(&probe).with_products(tally);
    let start = r#"{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,
                    "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                    "writeTargets":[{"t":"run","from":"run00009","id":"run00001","born":"1300:0:srv"}],
                    "intent":{"scope":"self/probe","gestureId":"g1",
                              "cmd":{"name":"probe.start","args":{"id":"run00009","startedAt":1000,"join":true}}}}"#;
    host.request(&StepCall::seed_device(&johns(
        start,
        r#"{"picture:run00001":"Old picture"}"#,
    )))
    .unwrap();
    host.decide_step(&pushed(1), None).unwrap();

    let other = r#"{"n":1,"s":"ok","seq":2,"write":[{"t":"run","id":"run00005","from":"run00009","born":"1400:0:srv"}]}"#;
    while host.decide_step(&answered(&[other.to_string()], 2), None).unwrap().next().again() {}

    assert_eq!(
        device_rows(&host),
        r#"{"probe":{"picture:run00005":"Old picture","rack":{"taken":1}}}"#
    );
}

// A product that writes a row under a key it declares none for, or takes back a notice nobody was told of, answers what cannot be done. Its turn leaves nothing, and what was sent stays sent.
#[test]
fn an_answer_of_a_products_that_cannot_be_applied_ends_its_turn_with_nothing_written() {
    let astray = Tally {
        astray: Some("shelf"),
        ..Tally::default()
    };
    let of_another_kind = Tally {
        astray: Some("picture:card0001"),
        ..Tally::default()
    };
    let unknown = Tally {
        unknown: Some("notice:g9/0"),
        ..Tally::default()
    };

    for tally in [astray, of_another_kind, unknown].map(Arc::new) {
        let probe = tallied(&tally);
        let mut host = MemoryHost::new(&probe).with_products(tally);
        host.request(&StepCall::seed_device(&johns(&cards(1..=2), "{}"))).unwrap();
        host.decide_step(&pushed(1), None).unwrap();
        let checked = host.decide_step(&answered(&[taken(1), taken(2)], 2), None).unwrap();
        assert!(checked.next().again());
        let before = host.query(&StepCall::device()).unwrap();

        let refused = host.decide_step(&answered(&[taken(1), taken(2)], 2), None).unwrap_err();
        assert!(
            matches!(
                refused,
                HostError::Refused(Refusal::Misanswered(Hook::PushResults))
            ),
            "{refused}"
        );
        assert_eq!(host.query(&StepCall::device()).unwrap(), before);
    }
}

// A host in another language is asked in frames: each result with the command its entry carried, over the rows and the notices as they are.
#[test]
fn the_results_a_product_hears_cross_the_door_in_a_frame() {
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let door = door.with_hooks(br#"{"pushResults":{"probe":["rack"]}}"#).unwrap();
    let mut host = DoorHost::new(&door);
    let device = johns(
        &cards(1..=2),
        r#"{"rack":{"taken":7},"picture:card0001":"Unread"}"#,
    );
    host.request(&StepCall::seed_device(&device)).unwrap();
    host.request(&pushed(1)).unwrap();
    let results = [taken(1), taken(2)];
    host.decide(host.crossing(&answered(&results, 2))).unwrap();

    let mut call = host.crossing(&answered(&results, 2));
    let directory = loop {
        let outcome = door.decide(&call.frames());
        let read = DoorOutcome::new(&outcome).unwrap();
        if read.question().unwrap().is_some() {
            break outcome.frames().unwrap().iter().map(|frame| frame.to_vec()).collect::<Vec<_>>();
        }
        for (selection, asked) in read.rows().unwrap() {
            call.load(selection, &host.store().load(&asked));
        }
    };

    let said: Vec<&str> =
        directory.iter().map(|frame| str::from_utf8(frame).unwrap()).take(2).collect();
    assert_eq!(
        said,
        [
            r#"{"outcome":"lacks","question":{"asked":1,"hook":"pushResults"},"rows":[]}"#,
            r#"{"probe":{"notices":{},"results":[{"command":null,"epoch":"ep-1","result":{"n":1,"s":"ok","seq":1}},{"command":null,"epoch":"ep-1","result":{"n":2,"s":"ok","seq":2}}],"rows":{"rack":{"taken":7}}}}"#,
        ]
    );
}
