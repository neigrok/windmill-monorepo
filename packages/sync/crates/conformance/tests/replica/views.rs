use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::HostError;
use sync_conformance::names::CorpusPath;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::ScopeRef;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::call::Query;
use sync_replica::door::Door;
use sync_replica::outcome::{Answer, Reading};
use sync_replica::queries::view::ViewQuery;
use sync_replica::replica::Replica;
use sync_replica::store::key::Table;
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

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            // Every scope a replica of the device pulled, confirmed a row of, or queued a write or a projection for.
            let mut scopes: BTreeSet<&str> = BTreeSet::new();
            for (_, replica) in device.replicas() {
                for by_scope in ["cursors", "confirmed"] {
                    let held = replica.get(by_scope).and_then(Json::as_object);
                    let held = held.into_iter().flat_map(|held| held.members());
                    scopes.extend(held.map(|(scope, _)| &**scope));
                }

                let queued = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                for entry in queued {
                    let projections = entry.get("predictions").and_then(Json::as_array);
                    let writers = [entry].into_iter().chain(projections.unwrap_or_default());
                    let named = writers.filter_map(|writer| writer.get("scope"));
                    scopes.extend(named.filter_map(Json::as_str));
                }
            }

            for scope in scopes {
                let Ok(scope) = ScopeRef::new(scope) else {
                    continue;
                };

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
    assert_eq!(
        corrupt_tables,
        [("ReplicaMeta", 2), ("ConfirmedRow", 2), ("CursorRec", 1)]
    );
}

// A view's three levels, each one round: the replicas' metas, then the scope's cursor and the queue's writings for it, then its rows and each writing's standing.
#[test]
fn a_view_is_answered_in_three_rounds_and_lacks_in_each_all_that_its_level_reads() {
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

    let scope = ScopeRef::new("self/probe").unwrap();
    let query = Query::View(ViewQuery::new(scope, ViewKind::Drawn));
    let mut loaded = Slice::default();
    let mut lacked = Vec::new();
    let answer = loop {
        match replica.read(&query, &loaded) {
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
                    KeySet::SearchRange { table, .. } => format!("a search of {}", table.name()),
                });
                lacked.push(asked.collect::<Vec<String>>());
                let answered = lacks.rows().iter().map(|selection| host.store().load(selection));
                loaded = loaded.with(answered.collect::<Result<_, _>>().unwrap());
            }
            Reading::Corrupt(error) => panic!("{error}"),
        }
    };

    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of OutboxEntry", "1 of CursorRec by key"],
            vec!["a range of ConfirmedRow", "3 of OutboxEntry by key"],
        ]
    );
    let Answer::View(view) = answer else {
        panic!("a query for a view is answered the view");
    };
    assert_eq!(view.records().len(), 6);

    // The door's registry is the same file, and a view through it is the same bytes.
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();
    let scope = ScopeRef::new("self/probe").unwrap();
    assert_eq!(
        through_the_door.query(&StepCall::view(&scope, ViewKind::Drawn)).unwrap(),
        host.query(&StepCall::view(&scope, ViewKind::Drawn)).unwrap()
    );
}
