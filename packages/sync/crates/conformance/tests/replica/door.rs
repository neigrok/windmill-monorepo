use std::collections::BTreeMap;
use std::fs;

use sync_conformance::differential::generator::Draws;
use sync_conformance::errors::HostError;
use sync_conformance::probe::PROBE_REGISTRY;
use sync_conformance::replica::byte_store::{ByteRecord, ByteStore, ByteWrite};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::{DoorCall, DoorHost, DoorOutcome};
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;
use sync_replica::door::{Door, Frames};
use sync_replica::errors::NothingNew;
use sync_replica::instance::actor::EngineActor;
use sync_replica::rounds::Rounds;
use sync_replica::store::key::{Handle, Key, KeyPart, SearchKey, Table};

use crate::corpus_devices::CorpusDevices;

// The door from its host's side: frames packed and handed over, frame 0 read, every key and body passed on unread.

fn probe_door() -> Door {
    Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap()
}

// A bound replica with its meta, a draft and one entry of its queue: records of four tables, the entry's found by search keys.
fn probe_device() -> Json {
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":100,"offsetSamples":[{"offset":100,"rtt":20}],
                "clockReading":{"wall":3000,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "device":{"probe":{"draft":"First draft"}},
        "outbox":[{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":1,"releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa","n":1,
                   "digest":"562c21bf7410c7b983e230b69fc927db6b9877b602e4a3bc09b3c990df04de36",
                   "intent":{"scope":"self/probe","cmd":{"name":"probe.capture","args":{}},"gestureId":"g1","n":1},
                   "predictions":[{"scope":"self/probe","d":[],"resultSeq":10}]}]}]}"#;
    Json::parse(device).unwrap()
}

fn seed_of(device: &Json) -> DoorCall {
    DoorCall::request(
        "seedDevice",
        ObjectBuilder::new().json("device", device.clone()).object(),
    )
}

// Which of the door's two calls a list of frames is for.
#[derive(Clone, Copy)]
enum Through {
    Decide,
    Read,
}

impl Through {
    fn cross(self, door: &Door, call: &Frames) -> Frames {
        match self {
            Self::Decide => door.decide(call),
            Self::Read => door.read(call),
        }
    }
}

// One transaction by hand, as `DoorHost` runs it and without its writes: each call that crossed, and what the door answered it.
fn crossed(
    door: &Door,
    through: Through,
    store: &ByteStore,
    mut call: DoorCall,
) -> Vec<(Frames, Frames)> {
    let mut crossed = Vec::new();
    loop {
        let frames = call.frames();
        let answered = through.cross(door, &frames);
        crossed.push((frames, answered.clone()));

        let outcome = DoorOutcome::new(&answered).unwrap();
        if outcome.text("outcome") != Ok("lacks") {
            return crossed;
        }
        for (selection, asked) in outcome.rows().unwrap() {
            call.load(selection, &store.load(&asked));
        }
    }
}

// What a `device` query answers over a store that holds these records and no others: frame 0 of its last outcome.
fn read_of(door: &Door, records: Vec<(&str, ByteRecord)>) -> String {
    let puts = records.into_iter().map(|(table, record)| ByteWrite::Put {
        table: table.into(),
        record,
    });
    let mut store = ByteStore::new();
    store.apply(puts.collect());

    let query = DoorCall::query("device", ObjectBuilder::new().object());
    let read = crossed(door, Through::Read, &store, query);
    let (_, answered) = read.last().unwrap();
    String::from_utf8(answered.frames().unwrap()[0].to_vec()).unwrap()
}

// What an outcome says, as its host reads it: the word of its kind, and the fault's where the door could not read its call.
fn said(answered: &Frames) -> String {
    let frames = answered.frames().unwrap();
    let directory = Canonical::parse(frames[0]).unwrap();
    let directory = Json::parse(directory.as_str().as_bytes()).unwrap();

    let outcome = directory.get("outcome").and_then(Json::as_str).unwrap();
    match directory.get("fault").and_then(Json::as_str) {
        Some(fault) => format!("{outcome}: {fault}"),
        None => outcome.to_string(),
    }
}

#[test]
fn every_corpus_device_seeded_and_read_back_through_the_door_is_what_the_calls_themselves_leave() {
    let mut seeded = 0;
    let mut records = 0;
    let mut most_rounds = BTreeMap::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            // The same records under the same bytes, whichever form of the call wrote them.
            let written = by_calls.store().records();
            let written = written.iter().map(|record| {
                let key = record.body().key();
                let table = key.table();
                let search_keys =
                    record.search_keys().iter().map(|search_key| search_key.bytes(table));
                (
                    table.name(),
                    ByteRecord::new(
                        key.bytes().to_vec(),
                        record.body().bytes().to_vec(),
                        search_keys.collect(),
                    ),
                )
            });
            let mut written: Vec<(&str, ByteRecord)> = written.collect();
            written
                .sort_by(|(a_table, a), (b_table, b)| (a_table, a.key()).cmp(&(b_table, b.key())));
            let held = through_the_door.store().records();
            let held: Vec<(&str, ByteRecord)> =
                held.into_iter().map(|(table, record)| (table, record.clone())).collect();
            assert_eq!(held, written, "{}", device.place());

            let read_back = through_the_door.query(&StepCall::device()).unwrap();
            assert_eq!(
                read_back,
                by_calls.device().unwrap().canonical(),
                "{}",
                device.place()
            );

            seeded += 1;
            records += held.len();
            most_rounds
                .extend(through_the_door.most_rounds().iter().map(|(call, most)| (*call, *most)));
        }
    }

    assert_eq!(seeded, 1370);
    assert_eq!(records, 10537);
    assert_eq!(most_rounds, BTreeMap::from([("seedDevice", 1)]));
}

#[test]
fn a_second_seed_through_the_door_is_refused_by_its_code_and_leaves_the_store_as_it_was() {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let seeded: Vec<ByteRecord> =
        host.store().records().into_iter().map(|(_, record)| record.clone()).collect();

    let second = host.request(&StepCall::seed_device(
        &Json::parse(br#"{"replicas":[]}"#).unwrap(),
    ));

    let left: Vec<ByteRecord> =
        host.store().records().into_iter().map(|(_, record)| record.clone()).collect();
    assert_eq!(
        second,
        Err(HostError::DoorRefused {
            code: "store-not-empty".into(),
            reason: None,
            change: None,
            segment: None,
        })
    );
    assert_eq!(left, seeded);
    assert_eq!(seeded.len(), 5);
}

// The design's page on the door gives these: what a host publishes, what it plans a write under, and what turns the write away once the replica changed hands.
#[test]
fn a_binding_is_answered_and_a_head_under_it_and_under_another_the_write_is_refused_each_held_to_the_byte()
 {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let answered = |call: DoorCall| {
        let read = crossed(&door, Through::Read, host.store(), call);
        let (_, answered) = read.last().unwrap();
        let frames = answered.frames().unwrap();
        let frames = frames.iter().map(|frame| String::from_utf8(frame.to_vec()).unwrap());
        frames.collect::<Vec<String>>()
    };

    let binding = answered(DoorCall::query("binding", ObjectBuilder::new().object()));
    assert_eq!(
        binding,
        [
            r#"{"answer":1,"outcome":"answered"}"#,
            r#"{"account":"John Doe","handle":"rp_00000000000000000000000000000001"}"#
        ]
    );

    // The device's clock stands at 5000 and the server's is 100 ahead of it. The actor is the instance's, which is not the one that queued the entry.
    let head = |planned: &str| {
        let args = format!(
            r#"{{"binding":{planned},"moment":{{"boot":"first boot","mono":1000,"wall":5000}}}}"#
        );
        let another_tab = br#"{"actor":"r_bbbbbbbbbbbb","open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
        let another_actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
        let head = DoorCall::query("head", Json::parse(args.as_bytes()).unwrap());
        answered(head.with_instance(another_actor, another_tab))
    };
    assert_eq!(
        head(&binding[1]),
        [
            r#"{"answer":1,"outcome":"answered"}"#,
            concat!(
                r#"{"actor":"r_bbbbbbbbbbbb","binding":{"account":"John Doe","handle":"rp_00000000000000000000000000000001"},"#,
                r#""now":5100,"replica":"rp_00000000000000000000000000000001"}"#
            )
        ]
    );

    // Planned while the replica was nobody's: John Doe signed in since.
    assert_eq!(
        head(r#"{"handle":"rp_00000000000000000000000000000001"}"#),
        [r#"{"code":"replica-changed","outcome":"refused"}"#]
    );
}

#[test]
fn answers_handed_back_in_another_order_read_the_same_and_an_answer_left_out_is_asked_for_again() {
    let door = probe_door();
    let device = probe_device();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&device)).unwrap();
    let query = || DoorCall::query("device", ObjectBuilder::new().object());

    let lacks = DoorOutcome::new(&door.read(&query().frames())).unwrap();
    let rows = lacks.rows().unwrap();

    let mut in_order = query();
    let mut turned_round = query();
    let mut one_left_out = query();
    for (selection, asked) in &rows {
        in_order.load(selection, &host.store().load(asked));
    }
    for (selection, asked) in rows.iter().rev() {
        turned_round.load(selection, &host.store().load(asked));
    }
    for (selection, asked) in &rows[1..] {
        one_left_out.load(selection, &host.store().load(asked));
    }

    let answered = door.read(&in_order.frames());
    assert_eq!(said(&answered), "answered");
    assert_eq!(door.read(&turned_round.frames()), answered);

    // The selection that came back with no answer is lacked again, alone, and a host's rounds end there.
    let again = DoorOutcome::new(&door.read(&one_left_out.frames())).unwrap();
    let lacked: Vec<Vec<u8>> = rows.iter().map(|(selection, _)| selection.to_vec()).collect();
    let lacked_again: Vec<Vec<u8>> =
        again.rows().unwrap().iter().map(|(selection, _)| selection.to_vec()).collect();
    assert_eq!(lacked.len(), 12);
    assert_eq!(lacked_again, [lacked[0].clone()]);

    let mut rounds = Rounds::new("device");
    assert_eq!(rounds.open(&lacked), Ok(()));
    assert_eq!(
        rounds.open(&lacked_again),
        Err(NothingNew::new("device", 2))
    );
}

#[test]
fn records_handed_back_under_another_selection_than_found_them_are_no_call() {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let query = || DoorCall::query("device", ObjectBuilder::new().object());

    let lacks = DoorOutcome::new(&door.read(&query().frames())).unwrap();
    let rows = lacks.rows().unwrap();

    // Two answers change places, as a host that loads side by side may hand them back: row 1 asks for the replica's meta, row 8 for its device rows.
    let mut changed_places = query();
    for (asked, (selection, _)) in rows.iter().enumerate() {
        let found_for = match asked {
            1 => 8,
            8 => 1,
            same => same,
        };
        let (_, found) = &rows[found_for];
        changed_places.load(selection, &host.store().load(found));
    }
    let answered = door.read(&changed_places.frames());

    // Frame 5 holds the first key that strayed: the device row's, behind the device's own record and the selection of the replica's meta.
    assert_eq!(
        String::from_utf8(answered.frames().unwrap()[0].to_vec()).unwrap(),
        r#"{"fault":"stray","frame":5,"outcome":"unreadable"}"#
    );
}

#[test]
fn a_body_that_is_no_json_is_judged_by_what_decodes_it_and_never_at_the_door() {
    let door = probe_door();
    let device = probe_device();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&device)).unwrap();

    let as_damaged = host.store().records().into_iter().map(|(table, record)| {
        let body = match table {
            "ReplicaMeta" => b"no json".to_vec(),
            _ => record.body().to_vec(),
        };
        ByteWrite::Put {
            table: table.into(),
            record: ByteRecord::new(record.key().to_vec(), body, record.search_keys().to_vec()),
        }
    });
    let mut damaged = ByteStore::new();
    damaged.apply(as_damaged.collect());

    // A seed asks only whether each table holds a record, so the damaged body crosses in its slice and is never read.
    let seeded_again = crossed(&door, Through::Decide, &damaged, seed_of(&device));
    let query = DoorCall::query("device", ObjectBuilder::new().object());
    let read = crossed(&door, Through::Read, &damaged, query);

    let last = |crossed: &[(Frames, Frames)]| {
        let (_, answered) = crossed.last().unwrap();
        String::from_utf8(answered.frames().unwrap()[0].to_vec()).unwrap()
    };
    assert_eq!(
        last(&seeded_again),
        r#"{"code":"store-not-empty","outcome":"refused"}"#
    );
    assert_eq!(
        last(&read),
        r#"{"outcome":"corrupt","table":"ReplicaMeta"}"#
    );
}

// A host makes its stores from the door's first answer, before it has a store to load from: a seed's first evaluation then asks each of them for its first record, in that order.
#[test]
fn the_tables_a_seed_first_asks_are_the_stores_the_door_told_its_host_to_make() {
    let stores = DoorOutcome::new(&Door::stores()).unwrap();
    let made = stores.items("tables").unwrap().iter().map(|table| table.as_str().unwrap());

    let door = probe_door();
    let lacks = DoorOutcome::new(&door.decide(&seed_of(&probe_device()).frames())).unwrap();
    let asked = lacks
        .items("rows")
        .unwrap()
        .iter()
        .map(|row| row.get("table").and_then(Json::as_str).unwrap());

    assert_eq!(stores.text("outcome").unwrap(), "stores");
    assert_eq!(made.collect::<Vec<&str>>(), asked.collect::<Vec<&str>>());
}

// A store no build of this layout wrote: the test composes the keys a host never builds, to hold the door to what it reads.
#[test]
fn a_record_under_a_key_its_table_does_not_write_is_corrupt_whatever_its_body_says() {
    let door = probe_door();
    let replica = "rp_00000000000000000000000000000001";
    let record = |table: Table, parts: &[&str], body: &str| {
        let parts: Vec<KeyPart<'_>> = parts.iter().map(|part| KeyPart::text(part)).collect();
        let key = Key::new(table, &parts);
        (
            table.name(),
            ByteRecord::new(key.bytes().to_vec(), body.as_bytes().to_vec(), Vec::new()),
        )
    };

    let draft = record(Table::DeviceRow, &[replica, "probe", "draft"], r#""First""#);
    let past_its_name = record(
        Table::DeviceRow,
        &[replica, "probe", "draft", "more"],
        r#""Second""#,
    );
    let unread_meta = record(Table::ReplicaMeta, &[replica], "{}");
    let unread_past_its_handle = record(Table::ReplicaMeta, &[replica, "x"], "{}");
    let under_no_replica = record(Table::DeviceRow, &["probe", "draft", "more"], r#""Third""#);
    let device_meta_named = record(Table::DeviceMeta, &["x"], "{}");

    assert_eq!(
        read_of(&door, vec![draft.clone()]),
        r#"{"answer":1,"outcome":"answered"}"#
    );
    assert_eq!(
        read_of(&door, vec![draft, past_its_name.clone()]),
        r#"{"outcome":"corrupt","table":"DeviceRow"}"#
    );
    assert_eq!(
        read_of(&door, vec![past_its_name]),
        r#"{"outcome":"corrupt","table":"DeviceRow"}"#
    );
    assert_eq!(
        read_of(&door, vec![unread_meta, unread_past_its_handle]),
        r#"{"outcome":"corrupt","table":"ReplicaMeta"}"#
    );
    assert_eq!(
        read_of(&door, vec![under_no_replica]),
        r#"{"outcome":"corrupt","table":"DeviceRow"}"#
    );
    assert_eq!(
        read_of(&door, vec![device_meta_named]),
        r#"{"outcome":"corrupt","table":"DeviceMeta"}"#
    );
}

// Each body of every corpus device in turn under the key of the next record of its table, which holds another body. Where a body names its record the reading is corrupt, or its scope is to be forgotten where the server holds the record too; the rest of the count is what a body does not say of its key.
#[test]
fn a_body_under_another_records_key_ends_the_reading_wherever_the_body_names_its_record() {
    let mut said: BTreeMap<(String, String), usize> = BTreeMap::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let mut host = DoorHost::new(corpus.door());
            host.request(&StepCall::seed_device(device.device())).unwrap();
            let records = host.store().records();

            for (at, (table, moved)) in records.iter().enumerate() {
                // An entry is two records, its standing and its writing: a half goes under the next entry's key of that half, and is counted by it.
                let key = Key::read(moved.key()).unwrap();
                let (kind, next) = match key.table() == Table::OutboxEntry {
                    true => (format!("{table}, a {}", key.parts()[2].name()), at + 2),
                    false => (table.to_string(), at + 1),
                };
                let Some((next_table, under)) = records.get(next) else {
                    continue;
                };
                if table != next_table || moved.body() == under.body() {
                    continue;
                }

                let mut misplaced: Vec<(&str, ByteRecord)> =
                    records.iter().map(|(table, record)| (*table, (*record).clone())).collect();
                let search_keys = under.search_keys().to_vec();
                misplaced[next].1 =
                    ByteRecord::new(under.key().to_vec(), moved.body().to_vec(), search_keys);

                let read = read_of(corpus.door(), misplaced);
                let outcome = Json::parse(read.as_bytes()).unwrap();
                let outcome = outcome.get("outcome").and_then(Json::as_str).unwrap().to_string();
                *said.entry((kind, outcome)).or_default() += 1;
            }
        }
    }

    let said: Vec<(&str, &str, usize)> = said
        .iter()
        .map(|((kind, outcome), count)| (kind.as_str(), outcome.as_str(), *count))
        .collect();
    assert_eq!(
        said,
        [
            ("ConfirmedRow", "answered", 28),
            ("ConfirmedRow", "forgets", 2516),
            ("CursorRec", "answered", 416),
            ("DeviceRow", "answered", 43),
            ("InverseRequest", "corrupt", 28),
            ("Notice", "corrupt", 27),
            ("OutboxEntry, a standing", "answered", 501),
            ("OutboxEntry, a writing", "answered", 66),
            ("OutboxEntry, a writing", "corrupt", 435),
            ("ReplicaMeta", "answered", 39),
            ("ReversibleAct", "corrupt", 94),
            ("SpentId", "forgets", 13),
        ]
    );
}

#[test]
fn a_range_of_keys_handed_back_against_its_walk_is_no_call() {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let query = || DoorCall::query("device", ObjectBuilder::new().object());

    let lacks = DoorOutcome::new(&door.read(&query().frames())).unwrap();
    let rows = lacks.rows().unwrap();

    // Row 6 asks for the queue, whose one entry is two records: its standing, then its writing.
    let [standing, writing] = host.store().load(&rows[6].1)[..] else {
        panic!("the probe's queue holds one entry");
    };
    let mut walked_back = query();
    for (asked, (selection, set)) in rows.iter().enumerate() {
        let mut found = host.store().load(set);
        if asked == 6 {
            found.reverse();
        }
        walked_back.load(selection, &found);
    }
    let handed_back = walked_back.frames();
    let answered = door.read(&handed_back);

    // The key that strayed is the standing's, met after the writing's.
    assert_eq!(handed_back.frames().unwrap()[12], writing.record().key());
    assert_eq!(handed_back.frames().unwrap()[14], standing.record().key());
    assert_eq!(
        String::from_utf8(answered.frames().unwrap()[0].to_vec()).unwrap(),
        r#"{"fault":"stray","frame":14,"outcome":"unreadable"}"#
    );
}

// A view is the first call to lack a range of search keys: in its second round, the queue's writings for its scope.
#[test]
fn what_a_store_of_bytes_met_under_a_range_of_search_keys_is_that_ranges_answer_and_no_others() {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let view = |scope: &str| {
        let args = ObjectBuilder::new().str("scope", scope).bool("withHeld", true);
        DoorCall::query("view", args.object())
    };

    // What the queue writes in a scope, as a view of the scope lacks it: the frame of its selection, and what its host asks the store for.
    let writings = |scope: &str| {
        let rounds = crossed(&door, Through::Read, host.store(), view(scope));
        let (_, second) = &rounds[1];
        let lacks = DoorOutcome::new(second).unwrap();
        let (selection, asked) = lacks.rows().unwrap().swap_remove(0);
        (selection.to_vec(), asked)
    };
    let (in_the_probe, asked_in_the_probe) = writings("self/probe");
    let (in_a_tree, asked_in_a_tree) = writings("tree/b_0000000a");

    // The probe's one entry writes the probe's own scope, and none a tree. The store hands its writing back with the search key its index holds it at.
    let met = host.store().load(&asked_in_the_probe);
    let none = host.store().load(&asked_in_a_tree);
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let written = SearchKey::written(&handle, &ScopeRef::new("self/probe").unwrap());
    let met_at: Vec<Option<&[u8]>> = met.iter().map(|met| met.search_key()).collect();
    assert_eq!(met_at, [Some(&written.bytes(Table::OutboxEntry)[..])]);
    assert_eq!(none, []);

    let mut each_its_own = view("self/probe");
    each_its_own.load(&in_the_probe, &met);
    each_its_own.load(&in_a_tree, &none);
    let mut changed_places = view("self/probe");
    changed_places.load(&in_the_probe, &none);
    changed_places.load(&in_a_tree, &met);

    // Each range's own answer is read, and the query goes on to what it lacks. The other range's is no answer, at the frame of the search key the entry was met at: frame 5, behind two selections, a key and a body.
    assert_eq!(said(&door.read(&each_its_own.frames())), "lacks");
    let answered = door.read(&changed_places.frames());
    assert_eq!(
        String::from_utf8(answered.frames().unwrap()[0].to_vec()).unwrap(),
        r#"{"fault":"stray","frame":5,"outcome":"unreadable"}"#
    );
}

#[test]
fn a_call_cut_anywhere_or_with_a_bit_flipped_is_answered_and_bytes_that_were_never_frames_are_too()
{
    let door = probe_door();
    let device = probe_device();
    let nothing = ByteStore::new();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&device)).unwrap();
    let query = DoorCall::query("device", ObjectBuilder::new().object());

    // Real frames: a seed into a store that holds nothing, the device read back, and a seed the store refuses, each in its two rounds.
    let seeded = crossed(&door, Through::Decide, &nothing, seed_of(&device));
    let read = crossed(&door, Through::Read, host.store(), query);
    let refused = crossed(&door, Through::Decide, host.store(), seed_of(&device));
    let decides = seeded.iter().chain(&refused).map(|(call, _)| (Through::Decide, call));
    let reads = read.iter().map(|(call, _)| (Through::Read, call));
    let calls: Vec<(Through, &Frames)> = decides.chain(reads).collect();
    let whole: Vec<String> =
        calls.iter().map(|(through, call)| said(&through.cross(&door, call))).collect();
    assert_eq!(
        whole,
        ["lacks", "decided", "lacks", "refused", "lacks", "answered"]
    );

    // A call that ends early is never taken for a shorter one: the door says where its frames stop.
    let mut cut_calls: BTreeMap<String, usize> = BTreeMap::new();
    for (through, call) in &calls {
        for kept in 0..call.bytes().len() {
            let cut = Frames::packed(call.bytes()[..kept].to_vec());
            *cut_calls.entry(said(&through.cross(&door, &cut))).or_default() += 1;
        }
    }

    // Every bit of every byte, one at a time: whatever the door then reads, it answers, and an answer is frames a host can read.
    let mut flipped_calls: BTreeMap<String, usize> = BTreeMap::new();
    for (through, call) in &calls {
        for at in 0..call.bytes().len() * 8 {
            let mut flipped = call.bytes().to_vec();
            flipped[at / 8] ^= 1 << (at % 8);
            *flipped_calls
                .entry(said(&through.cross(&door, &Frames::packed(flipped))))
                .or_default() += 1;
        }
    }

    // Three bits at once, drawn by a seed, and bytes that were never frames at all.
    let mut draws = Draws::new(1);
    let mut thrice_flipped: BTreeMap<String, usize> = BTreeMap::new();
    for (through, call) in calls.iter().cycle().take(6000) {
        let mut flipped = call.bytes().to_vec();
        for _ in 0..3 {
            let at = draws.below(flipped.len() as u64 * 8) as usize;
            flipped[at / 8] ^= 1 << (at % 8);
        }
        *thrice_flipped
            .entry(said(&through.cross(&door, &Frames::packed(flipped))))
            .or_default() += 1;
    }

    let mut never_frames: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..2000 {
        let length = draws.below(64);
        let bytes: Vec<u8> = (0..length).map(|_| draws.below(256) as u8).collect();
        let outcome = door.decide(&Frames::packed(bytes));
        *never_frames.entry(said(&outcome)).or_default() += 1;
    }

    let tally = |counted: &[(&str, usize)]| -> BTreeMap<String, usize> {
        counted.iter().map(|(said, count)| (said.to_string(), *count)).collect()
    };
    assert_eq!(
        cut_calls,
        tally(&[("unreadable: cut", 9718), ("unreadable: missing", 60)])
    );
    assert_eq!(
        never_frames,
        tally(&[("unreadable: cut", 1974), ("unreadable: missing", 26)])
    );

    // A flipped bit leaves a call the door still reads, or one it says it cannot: each is answered in the door's own words.
    let said_of_flipped: Vec<&str> = flipped_calls.keys().map(String::as_str).collect();
    let said_of_thrice_flipped: Vec<&str> = thrice_flipped.keys().map(String::as_str).collect();
    let the_doors_words = [
        "answered",
        "corrupt",
        "decided",
        "lacks",
        "refused",
        "unreadable: cut",
        "unreadable: device",
        "unreadable: json",
        "unreadable: key",
        "unreadable: missing",
        "unreadable: named-twice",
        "unreadable: shape",
        "unreadable: stray",
    ];
    assert_eq!(said_of_flipped, the_doors_words);
    assert_eq!(said_of_thrice_flipped, the_doors_words);
    assert_eq!(flipped_calls.values().sum::<usize>(), 9778 * 8);
    assert_eq!(thrice_flipped.values().sum::<usize>(), 6000);
}

// What a host reads of the sender's calls: a push is a frame it posts as it is, the answer's body a frame it hands back unread, and `next` says when it asks again.
#[test]
fn a_push_is_a_frame_to_post_and_its_answers_body_a_frame_handed_back_each_held_to_the_byte() {
    let door = probe_door();
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&probe_device())).unwrap();
    let tab = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
    let last = |call: DoorCall| {
        let decided = crossed(&door, Through::Decide, host.store(), call);
        let (_, answered) = decided.last().unwrap();
        let frames = answered.frames().unwrap();
        let frames = frames.iter().map(|frame| String::from_utf8_lossy(frame).into_owned());
        frames.collect::<Vec<String>>()
    };
    let args = |text: &str| Json::parse(text.as_bytes()).unwrap();

    let idle = r#""open":{"held":[],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"#;
    let rested = r#""wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#;
    let started = format!(r#"{{"actor":"r_aaaaaaaaaaaa",{idle}{rested}"#);
    let moment = r#""moment":{"boot":"first boot","mono":1000,"wall":5000}"#;
    let push = DoorCall::request("push", args(&format!(r#"{{"appVersion":"1.0",{moment}}}"#)));
    let pushed = last(push.with_instance(tab, started.as_bytes()));

    let answer = Json::parse(pushed[0].as_bytes()).unwrap();
    let frame = |member: &str| {
        let index = answer.get(member).unwrap().as_number().unwrap().safe_count().unwrap();
        pushed[usize::try_from(index).unwrap()].clone()
    };
    let out = r#""out":{"acked":[],"count":1,"firstN":1,"replica":"rp_00000000000000000000000000000001"},"#;
    assert_eq!(
        [frame("answer"), frame("instance")],
        [
            concat!(
                r#"{"account":"John Doe","ackThrough":0,"intents":[{"cmd":{"args":{},"name":"probe.capture"},"#,
                r#""gestureId":"g1","n":1,"scope":"self/probe"}],"replica":"rp_00000000000000000000000000000001"}"#
            )
            .to_string(),
            format!(r#"{{"actor":"r_aaaaaaaaaaaa",{idle}{out}{rested}"#),
        ]
    );
    assert_eq!(answer.get("next"), Some(&args(r#"{"send":[]}"#)));

    // The server is busy for two seconds.
    let reading = |mono: u64| {
        format!(
            r#"{{"boot":"first boot","mono":{mono},"wall":{}}}"#,
            4000 + mono
        )
    };
    let answered = |status: &str, live: &str| {
        let said = format!(
            r#"{{"appVersion":"1.0","live":{live},"recv":{},"send":{},"status":{status},{moment}}}"#,
            reading(1000),
            reading(900)
        );
        DoorCall::request("pushResponse", args(&said))
            .with_instance(tab, frame("instance").as_bytes())
    };
    let busy = br#"{"error":"busy","retryAfterMs":2000,"serverTime":5000}"#;
    let taken = last(answered("503", "true").with_body(busy).with_draws(&[0; 8]));
    let next = Json::parse(taken[0].as_bytes()).unwrap();
    assert_eq!(
        next.get("next"),
        Some(&args(r#"{"pushAt":3000,"send":[]}"#))
    );

    // A call that leaves out what an answer is read by is no call, and a body that is no answer refuses it by its code.
    let drawn = || answered("200", "true").with_draws(&[0; 8]);
    let refused = [
        last(drawn()),
        last(answered("\"200\"", "true").with_body(busy).with_draws(&[0; 8])),
        last(answered("200", "null").with_body(busy).with_draws(&[0; 8])),
        last(drawn().with_body(b"<html>")),
    ];
    assert_eq!(
        refused.map(|frames| frames[0].clone()),
        [
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.body"}"#,
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.status"}"#,
            r#"{"fault":"shape","frame":0,"outcome":"unreadable","place":"args.live"}"#,
            r#"{"code":"unread-answer","outcome":"refused"}"#,
        ]
    );
}
