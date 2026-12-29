use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::slice;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::names::CorpusPath;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::call::Query;
use sync_replica::door::Door;
use sync_replica::model::references::RecordName;
use sync_replica::outcome::{Answer, Reading};
use sync_replica::queries::arguments::{ScopeNames, ScopePart};
use sync_replica::queries::view::ViewQuery;
use sync_replica::replica::Replica;
use sync_replica::store::key::{Key, Table};
use sync_replica::store::selection::KeySet;
use sync_replica::store::slice::Slice;
use sync_replica::views::view::ViewKind;

use crate::corpus_devices::CorpusDevices;

// The ledger's runner holds the calls to the corpus's views; this holds the door to the calls, over every scope a device of the corpora names.
#[test]
fn over_every_corpus_device_each_scope_it_names_is_viewed_through_the_door_as_the_calls_view_it() {
    let mut viewed = 0;
    let mut records = 0;
    let mut corrupt: BTreeSet<(&str, String)> = BTreeSet::new();
    let mut forgotten: BTreeSet<String> = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            for scope in device.named_scopes() {
                for kind in [ViewKind::Drawn, ViewKind::Stored] {
                    let asked = by_calls.query(&StepCall::view(&scope, kind));
                    let answered = through_the_door.query(&StepCall::view(&scope, kind));
                    viewed += 1;

                    match (asked, answered) {
                        (Ok(asked), Ok(answered)) => {
                            assert_eq!(answered, asked, "{} · {scope}", device.place());
                            let view = Json::parse(asked.as_str().as_bytes()).unwrap();
                            records += view.get("records").and_then(Json::as_array).unwrap().len();
                        }
                        // A body that does not decode: the door tells its table, and the calls the error that names it.
                        (Err(HostError::Corrupt(error)), Err(HostError::DoorCorrupt { table })) => {
                            assert_eq!(table, error.table().name(), "{}", device.place());
                            corrupt.insert((error.table().name(), device.place().to_string()));
                        }
                        (Err(HostError::Forgets(asked)), Err(HostError::Forgets(answered))) => {
                            assert_eq!(answered, asked, "{}", device.place());
                            forgotten.insert(device.place().to_string());
                        }
                        (asked, answered) => panic!(
                            "{} · {scope}: the calls answer {asked:?} and the door {answered:?}",
                            device.place()
                        ),
                    }
                }
            }
        }
    }

    let corrupt_tables: Vec<(&str, usize)> = Table::ALL
        .into_iter()
        .map(|table| {
            let places = corrupt.iter().filter(|(found, _)| *found == table.name());
            (table.name(), places.count())
        })
        .filter(|(_, places)| *places > 0)
        .collect();
    assert_eq!((viewed, records), (3478, 8040));
    assert_eq!(corrupt_tables, [("ReplicaMeta", 2)]);
    assert_eq!(forgotten.len(), 3);
}

// No vector asks a record by its name, and no decision loads a scope whole. So the reading by name is held to the whole view over every scope a device of the corpora names: each record alone, all of them at once, and the names the view holds no record of.
#[test]
fn over_every_corpus_device_each_record_read_by_its_name_is_the_record_its_whole_view_holds() {
    let mut read_alone = 0;
    let name = |record: &Json| {
        let named = ["t", "id"].map(|member| record.get(member).unwrap().clone());
        Json::Array(Box::new(named))
    };
    let view = |records: Vec<Json>, visible: Vec<Json>| {
        let view = ObjectBuilder::new()
            .json("records", Json::Array(records.into()))
            .json("visible", Json::Array(visible.into()));
        Canonical::new(&view.object())
    };

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            // Each scope's whole views. One a body that does not decode ends is the test above's.
            let mut wholes = Vec::new();
            for scope in device.named_scopes() {
                for kind in [ViewKind::Drawn, ViewKind::Stored] {
                    let Ok(whole) = by_calls.query(&StepCall::view(&scope, kind)) else {
                        continue;
                    };
                    let whole = Json::parse(whole.as_str().as_bytes()).unwrap();
                    wholes.push((scope.clone(), kind, whole));
                }
            }
            let every_record = wholes.iter().flat_map(|(_, _, whole)| {
                whole.get("records").and_then(Json::as_array).unwrap().iter().map(name)
            });
            let every_name: BTreeSet<Canonical> =
                every_record.map(|name| Canonical::new(&name)).collect();

            for (scope, kind, whole) in &wholes {
                let place = format!("{} · {scope} · {kind:?}", device.place());
                let records = whole.get("records").and_then(Json::as_array).unwrap();
                let visible = whole.get("visible").and_then(Json::as_array).unwrap();
                let names: Vec<Json> = records.iter().map(name).collect();

                for (record, name) in records.iter().zip(&names) {
                    let shown = visible.iter().filter(|shown| *shown == name).cloned();
                    let alone = view(vec![record.clone()], shown.collect());

                    let asked = StepCall::named_records(scope, *kind, slice::from_ref(name));
                    assert_eq!(by_calls.query(&asked).unwrap(), alone, "{place}");
                    assert_eq!(through_the_door.query(&asked).unwrap(), alone, "{place}");
                    read_alone += 1;
                }

                let all_at_once = StepCall::named_records(scope, *kind, &names);
                let as_a_whole = Canonical::new(whole);
                assert_eq!(by_calls.query(&all_at_once).unwrap(), as_a_whole, "{place}");
                assert_eq!(
                    through_the_door.query(&all_at_once).unwrap(),
                    as_a_whole,
                    "{place}"
                );

                // What another scope of the device holds and this view does not, and a record nothing holds, are no record of it.
                let held: BTreeSet<Canonical> = names.iter().map(Canonical::new).collect();
                let elsewhere = every_name.difference(&held);
                let elsewhere =
                    elsewhere.map(|name| Json::parse(name.as_str().as_bytes()).unwrap());
                let nothing_holds = Json::parse(br#"["card","no such record"]"#).unwrap();
                let not_held: Vec<Json> = elsewhere.chain([nothing_holds]).collect();

                let asked = StepCall::named_records(scope, *kind, &not_held);
                let no_record = view(Vec::new(), Vec::new());
                assert_eq!(by_calls.query(&asked).unwrap(), no_record, "{place}");
                assert_eq!(
                    through_the_door.query(&asked).unwrap(),
                    no_record,
                    "{place}"
                );

                // A list of no name asks for no record, and never for the scope.
                let no_name = StepCall::named_records(scope, *kind, &[]);
                assert_eq!(by_calls.query(&no_name).unwrap(), no_record, "{place}");
                assert_eq!(
                    through_the_door.query(&no_name).unwrap(),
                    no_record,
                    "{place}"
                );
            }
        }
    }

    // Every record the test above counts in its views, each read alone.
    assert_eq!(read_alone, 8040);
}

// A view's levels, each one round: the replicas' metas, then the scope's cursor and what the queue's ranges meet, then its rows and the other half of each entry met. Read by name, the ranges are those of the records named and the rows are their keys: the scope is not loaded.
#[test]
fn a_view_is_answered_in_three_rounds_and_by_name_it_loads_the_records_named_and_no_scope() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let file = corpus.read(&CorpusPath::new("view/drawn.json")).unwrap();
    let vectors = file.vectors().unwrap();
    let vector = vectors
        .iter()
        .find(|vector| {
            vector.name().as_str()
                == "held predictions overlay serials in commit order and hide predicted deaths"
        })
        .unwrap();

    let given = vector.input().get("replica").unwrap();
    let active = given.get("meta").unwrap().get("replica").unwrap();
    let device = ObjectBuilder::new()
        .json("active", active.clone())
        .json("replicas", Json::Array(Box::new([given.clone()])));
    let device = device.object();
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device)).unwrap();

    // One query read to its answer over a host's store: what each round lacked, the view, and how many bodies of each table the rounds loaded.
    let read = |host: &MemoryHost, query: &Query| {
        let mut loaded = Slice::default();
        let mut lacked = Vec::new();
        let answer = loop {
            match replica.read(query, &loaded) {
                Reading::Answered(answer) => break answer,
                Reading::Lacks(lacks) => {
                    let asked = lacks.rows().iter().map(|selection| match selection.key_set() {
                        KeySet::Keys(keys) => {
                            format!(
                                "{} of {} by key",
                                keys.len(),
                                keys.first().unwrap().table().name()
                            )
                        }
                        KeySet::KeyRange { table, .. } => format!("a range of {}", table.name()),
                        KeySet::SearchRange { table, .. } => {
                            format!("a search of {}", table.name())
                        }
                    });
                    lacked.push(asked.collect::<Vec<String>>());
                    let answered =
                        lacks.rows().iter().map(|selection| host.store().load(selection));
                    loaded = loaded.with(answered.collect::<Result<_, _>>().unwrap());
                }
                Reading::Refused(refusal) => panic!("{refusal}"),
                Reading::ActRefused(refusal) => panic!("{refusal:?}"),
                Reading::Forgets(unread) => panic!("{}", unread.canonical().as_str()),
                Reading::Corrupt(error) => panic!("{error}"),
            }
        };
        let Answer::View(view) = answer else {
            panic!("a query for a view is answered the view");
        };

        let bodies = loaded.answered().iter().flat_map(|answered| answered.bodies());
        let keys: BTreeSet<&Key> = bodies.map(|body| body.key()).collect();
        let held = |table: Table| keys.iter().filter(|key| key.table() == table).count();
        (
            lacked,
            view,
            [held(Table::ConfirmedRow), held(Table::OutboxEntry)],
        )
    };

    let scope = ScopeRef::new("self/probe").unwrap();
    let whole = Query::View(ViewQuery::new(
        ScopePart::Whole(scope.clone()),
        ViewKind::Drawn,
    ));
    let (lacked, view, loaded) = read(&host, &whole);

    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of OutboxEntry", "1 of CursorRec by key"],
            vec!["a range of ConfirmedRow", "3 of OutboxEntry by key"],
        ]
    );
    assert_eq!(view.records().len(), 6);
    // The scope's five rows, and both halves of its three entries.
    assert_eq!(loaded, [5, 6]);

    // A card nothing is queued for, and a lap that two of the three entries predict and no row confirms.
    let named = [("card", "card0002"), ("lap", "lap00002")].map(|(type_name, id)| {
        RecordName::new(type_name, RecordId::new(&Json::String(id.into())).unwrap())
    });
    let named = ScopeNames::new(scope.clone(), named.into_iter().collect());
    let by_name = ViewQuery::new(ScopePart::Named(named), ViewKind::Drawn);
    let (lacked, named_view, loaded) = read(&host, &Query::View(by_name));

    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec![
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "1 of CursorRec by key"
            ],
            vec!["2 of ConfirmedRow by key", "2 of OutboxEntry by key"],
        ]
    );
    assert_eq!(
        named_view.records(),
        [view.records()[1].clone(), view.records()[4].clone()]
    );
    // The card's row, and both halves of the two entries that predict the lap.
    assert_eq!(loaded, [1, 4]);

    // Every tree has a record of this name, and an entry that writes another tree's is none of this tree's: it is not loaded.
    let titled = |gesture: &str, tree: &str, title: &str| {
        format!(
            r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"John Doe","scope":"tree/{tree}","state":"ready",
                "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"tree/{tree}","gestureId":"{gesture}",
                           "d":[{{"t":"meta","id":"meta","f":{{"title":["{title}","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let two_trees = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":5000,"counter":0}},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                     "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
            "outbox":[{},{}]}}]}}"#,
        titled("g1", "b_00000001", "Big tree"),
        titled("g2", "b_00000002", "Small tree")
    );
    let mut trees = MemoryHost::new(&replica);
    let two_trees = Json::parse(two_trees.as_bytes()).unwrap();
    trees.request(&StepCall::seed_device(&two_trees)).unwrap();

    let meta = RecordName::new("meta", RecordId::new(&Json::String("meta".into())).unwrap());
    let big_tree = ScopeRef::new("tree/b_00000001").unwrap();
    let big_trees_meta = ScopeNames::new(big_tree, BTreeSet::from([meta]));
    let big_trees_meta = ViewQuery::new(ScopePart::Named(big_trees_meta), ViewKind::Drawn);
    let (_, big_tree, loaded) = read(&trees, &Query::View(big_trees_meta));

    assert_eq!(
        big_tree.canonical().as_str(),
        r#"{"records":[{"f":{"title":["Big tree","5000:0:r_aaaaaaaaaaaa"]},"id":"meta","t":"meta"}],"visible":[["meta","meta"]]}"#
    );
    assert_eq!(loaded, [0, 2]);

    // The door's registry is the same file, and a view through it is the same bytes.
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();
    assert_eq!(
        through_the_door.query(&StepCall::view(&scope, ViewKind::Drawn)).unwrap(),
        host.query(&StepCall::view(&scope, ViewKind::Drawn)).unwrap()
    );
}
