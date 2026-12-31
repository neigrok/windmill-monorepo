use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use sync_conformance::errors::HostError;
use sync_conformance::probe::CONTRACT;
use sync_conformance::replica::byte_store::ByteRecord;
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::stamp::Actor;
use sync_replica::door::Door;
use sync_replica::errors::FrameFault;
use sync_replica::instance::actor::EngineActor;
use sync_replica::model::device_meta::DeviceMeta;
use sync_replica::replica::Replica;
use sync_replica::store::entity::StoredRecord;
use sync_replica::store::key::{Key, KeyPart, SearchKey, Table};

// The probe's registry as three builds declare it. An older one's card has no order field and no cap; a newer one's has another order field and a type of its own.
struct Builds {
    older: Json,
    todays: Json,
    newer: Json,
}

impl Builds {
    fn new() -> Self {
        let probe = fs::read(Path::new(CONTRACT).join("sync/probe.registry.json")).unwrap();
        let todays = Json::parse(&probe).unwrap();
        let types = || todays.get("types").and_then(Json::as_array).unwrap().iter();

        let older_types = types().map(|declared| Self::card_with(declared, None));
        let newer_types = types().map(|declared| Self::card_with(declared, Some("rank")));
        let later =
            types().find(|declared| declared.get("type").and_then(Json::as_str) == Some("day"));
        let later = Self::with(later.unwrap(), "type", Json::String("later".into()));

        let older = Self::with(&todays, "types", Json::Array(older_types.collect()));
        let newer = Self::with(
            &todays,
            "types",
            Json::Array(newer_types.chain([later]).collect()),
        );
        Self {
            older: Self::with(&older, "version", Json::parse(b"5").unwrap()),
            newer: Self::with(&newer, "version", Json::parse(b"7").unwrap()),
            todays,
        }
    }

    fn with(document: &Json, name: &str, value: Json) -> Json {
        let members = document.as_object().unwrap().members().iter().cloned();
        let mut members: BTreeMap<Box<str>, Json> = members.collect();
        members.insert(name.into(), value);
        Json::Object(Object::new(members))
    }

    // A card whose order field goes by another name, or that has none, and without its cap; any other type as it is declared.
    fn card_with(declared: &Json, order: Option<&str>) -> Json {
        if declared.get("type").and_then(Json::as_str) != Some("card") {
            return declared.clone();
        }

        let fields = declared.get("fields").and_then(Json::as_object).unwrap().members();
        let fields = fields.iter().filter_map(|(name, field)| match (&**name, order) {
            ("ord", Some(order)) => Some((order.into(), field.clone())),
            ("ord", None) => None,
            _ => Some((name.clone(), field.clone())),
        });
        let fields = Json::Object(Object::new(fields.collect()));
        let members = declared.as_object().unwrap().members().iter();
        let uncapped = members.filter(|(name, _)| &**name != "cap").cloned().collect();
        Self::with(&Json::Object(Object::new(uncapped)), "fields", fields)
    }

    fn replica(document: &Json) -> Replica {
        Replica::new(Registry::load(document).unwrap())
    }

    fn door(document: &Json) -> Door {
        Door::new(Canonical::new(document).as_str().as_bytes()).unwrap()
    }
}

// John Doe's replica, with one more confirmed row, one more entry and one more device row than a slice holds of each. Its scope is being read anew, so it holds staged rows too, and among its rows is one of the type only the newer build declares.
fn johns_device() -> Json {
    let fields = |ms: u64| {
        format!(
            r#""f":{{"title":["Big task","{ms}:0:r_aaaaaaaaaaaa"],"ord":["a0","{ms}:0:r_aaaaaaaaaaaa"],"rank":["a1","{ms}:0:r_aaaaaaaaaaaa"]}}"#
        )
    };
    let card = |id: String, seq: u64| {
        let fields = fields(1000);
        format!(
            r#"{{"t":"card","id":"{id}","seq":{seq},"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                 "life":["alive","1000:0:r_aaaaaaaaaaaa"],{fields}}}"#
        )
    };
    let entry = |place: u64| {
        let ms = 5000 + place;
        let fields = fields(ms);
        format!(
            r#"{{"localId":"g{place:04}/0","gestureId":"g{place:04}","scope":"self/probe","state":"ready",
                 "commitOrder":{place},"lineage":"John Doe","releaseAt":0,"stamp":"{ms}:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/probe","gestureId":"g{place:04}",
                            "d":[{{"t":"card","id":"card{place:04}",{fields}}}]}}}}"#
        )
    };

    let later = r#"{"t":"later","id":"2025-01-31","seq":1001,"rc":1000,"ru":1000,"life":["alive","1000:0:r_aaaaaaaaaaaa"],
                    "f":{"score":[3,"1000:0:r_aaaaaaaaaaaa"]}}"#;
    let cards = (1..=1000).map(|place| card(format!("card{place:04}"), place));
    let confirmed: Vec<String> = cards.chain([later.into()]).collect();
    let staged: Vec<String> = (1..=2).map(|place| card(format!("card{place:04}"), place)).collect();
    let digest = |rows: &[String]| {
        let hashes = rows
            .iter()
            .map(|row| RowHash::new(&Canonical::new(&Json::parse(row.as_bytes()).unwrap())));
        hashes.fold(Digest::ZERO, Digest::add_hash)
    };
    let lap = r#"{"localId":"g0101/0","gestureId":"g0101","scope":"self/probe","state":"ready","commitOrder":101,
                  "lineage":"John Doe","releaseAt":0,"stamp":"5101:0:r_aaaaaaaaaaaa",
                  "intent":{"scope":"self/probe","gestureId":"g0101",
                            "d":[{"t":"lap","id":"lap00001","born":"5101:0:r_aaaaaaaaaaaa","life":["alive","5101:0:r_aaaaaaaaaaaa"],
                                  "f":{"runId":["run00001","5101:0:r_aaaaaaaaaaaa"]}}]}}"#;
    let entries: Vec<String> = (1..=100).map(entry).chain([lap.into()]).collect();
    let pictures: Vec<String> =
        (1..=17).map(|place| format!(r#""picture:card{place:04}":"Picture {place}""#)).collect();
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":9000,"counter":0}},"hlcHigh":"9000:0:r_aaaaaaaaaaaa","admittedHigh":"1000:0:srv",
                     "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
            "cursors":{{"self/probe":{{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","booted":true,
                "digest":"{confirmed_digest}"}}}},
            "confirmed":{{"self/probe":[{confirmed}]}},
            "staging":{{"self/probe":{{"rows":[{staged}],
                "digest":"{staged_digest}"}}}},
            "outbox":[{entries}],
            "device":{{"probe":{{"rack":{{"width":100}},{pictures}}}}}}}]}}"#,
        confirmed_digest = digest(&confirmed),
        staged_digest = digest(&staged),
        confirmed = confirmed.join(","),
        staged = staged.join(","),
        entries = entries.join(","),
        pictures = pictures.join(","),
    );
    Json::parse(device.as_bytes()).unwrap()
}

// The start of a process with somebody before it, whose host keeps no copy of the store's guard.
fn start() -> StepCall {
    let step = Json::parse(br#"{"op":"engineStart"}"#).unwrap();
    let actor = EngineActor::new(Actor::new("r_cccccccccccc").unwrap()).unwrap();
    StepCall::engine_start(&step, &[], &[actor], &[])
}

// A store as a build that keyed it leaves it: every record with the keys and the counts that build gives it.
fn kept_by(replica: &Replica) -> MemoryStore {
    let mut host = MemoryHost::new(replica);
    host.request(&StepCall::seed_device(&johns_device())).unwrap();
    host.request(&start()).unwrap();
    host.store().clone()
}

fn records(store: &MemoryStore) -> Vec<StoredRecord> {
    store.records().into_iter().cloned().collect()
}

// The store's record of itself.
fn mark(store: &MemoryStore) -> Vec<String> {
    let bodies = store.bodies().into_iter();
    let marks = bodies.filter(|body| body.key().table() == Table::DeviceMeta);
    marks.map(|body| String::from_utf8(body.bytes().to_vec()).unwrap()).collect()
}

// Runs a start's first turns and no more, as a process killed after them leaves its store. Answers how many of them there were, which are fewer where the start was done.
fn cut_after(host: &mut MemoryHost<'_>, turns: usize) -> usize {
    let mut keyed_through = None;
    for turn in 1..=turns {
        let decided = host.decide_step(&start(), keyed_through).unwrap();
        keyed_through = decided.next().keyed_through().cloned();
        if keyed_through.is_none() {
            assert!(decided.instance().is_some());
            return turn;
        }
        assert_eq!((decided.instance(), decided.answer()), (None, None));
    }
    turns
}

#[test]
fn a_store_an_older_or_a_newer_build_keyed_is_the_one_todays_would_have_made_once_a_start_is_done()
{
    let builds = Builds::new();
    let todays = Builds::replica(&builds.todays);
    let made_today = kept_by(&todays);

    for other in [&builds.older, &builds.newer] {
        let kept = kept_by(&Builds::replica(other));
        assert_ne!(records(&kept), records(&made_today));

        let mut host = MemoryHost::reopened(&todays, kept);
        assert_eq!(cut_after(&mut host, 9), 4);
        assert!(records(host.store()) == records(&made_today));

        // The next process finds a store of its own, which it starts in one turn.
        let mut next = MemoryHost::reopened(&todays, host.store().clone());
        assert_eq!(cut_after(&mut next, 9), 1);
        assert!(records(next.store()) == records(&made_today));
    }
}

#[test]
fn a_store_keyed_in_part_is_keyed_for_nobody_and_whichever_build_starts_next_begins_again() {
    let builds = Builds::new();
    let todays = Builds::replica(&builds.todays);
    let made_today = kept_by(&todays);

    for other in [&builds.older, &builds.newer] {
        let other = Builds::replica(other);
        let kept = kept_by(&other);

        for turns in 1..4 {
            let mut cut = MemoryHost::reopened(&todays, kept.clone());
            cut_after(&mut cut, turns);
            assert_eq!(mark(cut.store()), ["{}"]);

            let mut again = MemoryHost::reopened(&todays, cut.store().clone());
            again.request(&start()).unwrap();
            assert!(records(again.store()) == records(&made_today));

            let mut returned = MemoryHost::reopened(&other, cut.store().clone());
            returned.request(&start()).unwrap();
            assert!(records(returned.store()) == records(&kept));
        }
    }
}

// A build before the form of its keys had a number found an entry by one key for each record it touches, whether it draws the record or refers to it. The registry is the same, so the number alone tells its store from one of this build's. Wherever a start over it was cut, in its first part, in a middle one or before its last, the next one makes the store this build would have made.
#[test]
fn a_store_whose_keys_have_the_first_form_is_keyed_again_wherever_a_start_over_it_was_cut() {
    let door = Builds::door(&Builds::new().todays);
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&johns_device())).unwrap();
    let made_today = host.store().clone();

    let mut host = DoorHost::new(&door);
    let mut split_keys = BTreeSet::new();
    for (table, record) in made_today.records() {
        let table = Table::named(table).unwrap();
        let body = match table == Table::DeviceMeta {
            true => br#"{"keyedFor":6}"#,
            false => record.body(),
        };
        let search_keys = record.search_keys().iter().map(|search_key| {
            let search_key = SearchKey::read(table, search_key).unwrap();
            let mut parts = search_key.parts();
            for split in ["drawn", "referred"] {
                if parts[0] == KeyPart::text(split) {
                    split_keys.insert(split);
                    parts[0] = KeyPart::text("touched");
                }
            }
            Key::new(table, &parts).bytes().to_vec()
        });
        let search_keys = search_keys.collect();
        host.hold(
            table,
            ByteRecord::new(record.key().to_vec(), body.to_vec(), search_keys),
        );
    }
    let kept = host.store().clone();
    assert_eq!(split_keys, BTreeSet::from(["drawn", "referred"]));

    for turns in 1..=4 {
        let mut cut = DoorHost::reopened(&door, kept.clone());
        let mut keyed_through: Option<Vec<u8>> = None;
        for _ in 0..turns {
            let call = cut.crossing(&start());
            let call = match &keyed_through {
                Some(keyed_through) => call.with_keyed_through(keyed_through),
                None => call,
            };
            keyed_through = cut.decide(call).unwrap().keyed_through().unwrap();
        }
        assert_eq!(keyed_through.is_none(), turns == 4);

        let mut again = DoorHost::reopened(&door, cut.store().clone());
        again.request(&start()).unwrap();
        assert!(again.store().records() == made_today.records());
    }
}

// The build that wrote the row placed it in a list by a field of its own. This one does not read the row, whose old place would lead a list to it, so it is kept word for word and stands in none.
#[test]
fn a_row_todays_build_does_not_read_is_kept_as_it_is_and_leaves_the_lists_it_stood_in() {
    let builds = Builds::new();
    let newer = Builds::replica(&builds.newer);
    let todays = Builds::replica(&builds.todays);
    let row = r#"{"f":{"ord":[7,"1000:0:r_aaaaaaaaaaaa"],"rank":["a1","1000:0:r_aaaaaaaaaaaa"]},"id":"card0001","rc":1000,"ru":1000,"seq":1,"t":"card"}"#;
    let digest = Digest::ZERO.add_hash(RowHash::new(&Canonical::new(
        &Json::parse(row.as_bytes()).unwrap(),
    )));
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":9000,"counter":0}},"hlcHigh":"9000:0:r_aaaaaaaaaaaa","admittedHigh":"1000:0:srv",
                     "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
            "cursors":{{"self/probe":{{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","booted":true,"digest":"{digest}"}}}},
            "confirmed":{{"self/probe":[{row}]}}}}]}}"#
    );
    let mut host = MemoryHost::new(&newer);
    let device = Json::parse(device.as_bytes()).unwrap();
    host.request(&StepCall::seed_device(&device)).unwrap();
    let rows = |store: &MemoryStore| {
        let records = records(store).into_iter();
        let rows = records.filter(|record| record.body().key().table() == Table::ConfirmedRow);
        let rows = rows.map(|row| (row.body().bytes().to_vec(), row.search_keys().len()));
        rows.collect::<Vec<(Vec<u8>, usize)>>()
    };
    let bytes = row.as_bytes().to_vec();
    assert_eq!(rows(host.store()), [(bytes.clone(), 1)]);

    let mut host = MemoryHost::reopened(&todays, host.store().clone());
    host.request(&start()).unwrap();

    assert_eq!(rows(host.store()), [(bytes, 0)]);
}

// The key a turn ended at crosses the door as a frame its host hands back unread, and one no turn ends at is no place to go on from.
#[test]
fn a_start_over_the_door_keys_its_store_as_one_over_the_calls_does() {
    let builds = Builds::new();
    let older = Builds::door(&builds.older);
    let todays = Builds::door(&builds.todays);
    let seeded = |door| {
        let mut host = DoorHost::new(door);
        host.request(&StepCall::seed_device(&johns_device())).unwrap();
        host.store().clone()
    };
    let made_today = seeded(&todays);

    let mut host = DoorHost::reopened(&todays, seeded(&older));
    let started = host.request(&start()).unwrap();
    assert_eq!(
        started.as_str(),
        r#"{"actor":"r_cccccccccccc","reidentified":false}"#
    );
    assert!(host.store().records() == made_today.records());

    let replica = Builds::replica(&builds.todays);
    let mut calls = MemoryHost::reopened(&replica, kept_by(&replica));
    let no_place: Key = DeviceMeta::key();
    let refused = calls.decide_step(&start(), Some(no_place)).unwrap_err();
    let fault = FrameFault::shape(
        "args.keyedThrough",
        "a key an engine start answered, which its store is keyed through",
    );
    assert_eq!(refused, HostError::Arguments(fault));
}
