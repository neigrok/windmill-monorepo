use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use sync_conformance::probe::{CONTRACT, load_probe_registry};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::digest::Digest;
use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::order_key::OrderKey;
use sync_core::row::Row;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::CursorRec;
use sync_replica::model::device::Device;
use sync_replica::model::outbox_entry::{EntryState, OutboxEntry};
use sync_replica::store::entity::{Entity, Stored, StoredRecord};
use sync_replica::store::key::{Handle, Key, KeyPart, RowSet, SearchKey, Table};
use sync_replica::store::selection::{Direction, KeySet, Selection};
use sync_replica::store::slice::{Answered, Found, Slice, SliceReader};

use crate::corpus_devices::CorpusDevices;

// Each question is asked of every corpus device twice, through its bodies' keys and by a walk of the raw device; the rest is by hand.

#[test]
fn a_list_and_the_member_next_above_an_anchor_are_found_by_their_places() {
    let mut lists = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();
        let order_fields = registry.types().iter().flat_map(|type_decl| {
            let ordered = type_decl.fields().iter().filter(|field| field.orders_records());
            ordered.map(move |field| (type_decl.name(), field.name()))
        });
        let order_fields: Vec<(&str, &str)> = order_fields.collect();

        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(registry) {
                let confirmed = replica.get("confirmed").and_then(Json::as_object);
                for (scope, rows) in confirmed.map(Object::members).unwrap_or_default() {
                    let row_set = RowSet::new(handle.clone(), ScopeRef::new(scope).unwrap(), 0);

                    for (type_name, field) in &order_fields {
                        let of_type =
                            rows.as_array().unwrap().iter().filter(|row| {
                                row.get("t").and_then(Json::as_str) == Some(type_name)
                            });
                        let placed = of_type.filter_map(|row| {
                            let place = row.get("f")?.get(field)?.as_array()?.first()?.as_str()?;
                            Some((place, Canonical::new(row.get("id")?)))
                        });
                        let mut walked: Vec<(&str, Canonical)> = placed.collect();
                        walked.sort();
                        let Some((top_place, _)) = walked.first() else {
                            continue;
                        };

                        let list = SearchKey::list(&row_set, type_name, field);
                        let whole = store
                            .load(&Selection::new(KeySet::list(
                                Table::ConfirmedRow,
                                list.clone(),
                                None,
                            )))
                            .unwrap();
                        let found =
                            whole.bodies().iter().map(|body| body.key().text(4, "an id").unwrap());
                        let walked_ids = walked.iter().map(|(_, id)| id.as_str());
                        assert_eq!(
                            found.collect::<Vec<_>>(),
                            walked_ids.collect::<Vec<_>>(),
                            "{}",
                            device.place()
                        );

                        let anchor = OrderKey::new(top_place).unwrap();
                        let above = KeySet::list(Table::ConfirmedRow, list, Some(&anchor));
                        let next =
                            store.load(&Selection::first(above, 1, Direction::Ascending)).unwrap();
                        let found =
                            next.bodies().iter().map(|body| body.key().text(4, "an id").unwrap());
                        let walked_next = walked
                            .iter()
                            .find(|(place, _)| place > top_place)
                            .map(|(_, id)| id.as_str());
                        assert_eq!(
                            found.collect::<Vec<_>>(),
                            Vec::from_iter(walked_next),
                            "{}",
                            device.place()
                        );

                        lists += 1;
                    }
                }
            }
        }
    }

    assert_eq!(lists, 258);
}

#[test]
fn the_children_of_a_parent_are_found_by_the_parent_they_name() {
    let mut parents = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(registry) {
                let confirmed = replica.get("confirmed").and_then(Json::as_object);
                for (scope, rows) in confirmed.map(Object::members).unwrap_or_default() {
                    let row_set = RowSet::new(handle.clone(), ScopeRef::new(scope).unwrap(), 0);

                    for type_decl in registry.types() {
                        let Some(parent_field) = type_decl.parent() else {
                            continue;
                        };

                        let mut walked: BTreeMap<Canonical, (RecordId, Vec<Canonical>)> =
                            BTreeMap::new();
                        for row in rows.as_array().unwrap() {
                            let named =
                                row.get("f").and_then(|fields| fields.get(parent_field.name()));
                            let named = named.and_then(Json::as_array).and_then(<[Json]>::first);
                            // A row of another type names no parent here, and neither does a null reference.
                            let Some(parent) = named.and_then(|parent| RecordId::new(parent).ok())
                            else {
                                continue;
                            };
                            if row.get("t").and_then(Json::as_str) != Some(type_decl.name()) {
                                continue;
                            }

                            let children = walked.entry(parent.canonical().clone());
                            let (_, children) = children.or_insert_with(|| (parent, Vec::new()));
                            children.push(Canonical::new(row.get("id").unwrap()));
                        }

                        for (parent, mut children) in walked.into_values() {
                            children.sort();

                            let found = store
                                .load(&Selection::new(KeySet::children(
                                    &row_set,
                                    type_decl.name(),
                                    &parent,
                                )))
                                .unwrap();
                            let found = found
                                .bodies()
                                .iter()
                                .map(|body| body.key().text(4, "an id").unwrap());
                            let walked_ids = children.iter().map(Canonical::as_str);
                            assert_eq!(
                                found.collect::<Vec<_>>(),
                                walked_ids.collect::<Vec<_>>(),
                                "{}",
                                device.place()
                            );

                            parents += 1;
                        }
                    }
                }
            }
        }
    }

    assert_eq!(parents, 8);
}

// A walk without the registry knows the records an entry names, and every id its JSON holds; what it refers to lies between. Those its deltas name it draws, and it is found by each of them as one it draws; by any other it touches it is found as one it refers to, and by none as both.
#[test]
fn an_entry_is_found_by_every_record_it_names_and_by_no_record_it_does_not_hold() {
    let mut names = 0;
    let mut drawn = 0;
    let mut referred = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(corpus.registry()) {
                let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                for entry in outbox {
                    let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
                    let writing = [handle.as_str(), local_id, "writing"].map(KeyPart::text);
                    let writing = Key::new(Table::OutboxEntry, &writing);
                    let records = store.records();
                    let record =
                        records.iter().find(|record| record.body().key() == &writing).unwrap();

                    let intent = entry.get("intent").unwrap();
                    let scope = intent.get("scope").and_then(Json::as_str).unwrap();
                    let lists = [
                        (intent.get("d"), true),
                        (intent.get("guard"), false),
                        (entry.get("predict"), true),
                    ];
                    let own = lists.into_iter().flat_map(|(list, draws)| {
                        let list = list.and_then(Json::as_array).unwrap_or_default();
                        list.iter()
                            .map(move |named| (scope, named.get("t"), named.get("id"), draws))
                    });

                    // A bound target names its record twice: by the id its command was called with, and the one it resolved to.
                    let targets =
                        entry.get("writeTargets").and_then(Json::as_array).unwrap_or_default();
                    let bound = targets.iter().flat_map(|target| {
                        let ids = [target.get("from"), target.get("id")].into_iter().flatten();
                        ids.map(move |id| (scope, target.get("t"), Some(id), false))
                    });

                    let predictions =
                        entry.get("predictions").and_then(Json::as_array).unwrap_or_default();
                    let scoped = predictions.iter().flat_map(|prediction| {
                        let scope = prediction.get("scope").and_then(Json::as_str).unwrap();
                        let deltas = prediction.get("d").and_then(Json::as_array).unwrap();
                        deltas
                            .iter()
                            .map(move |delta| (scope, delta.get("t"), delta.get("id"), true))
                    });

                    let mut own_deltas = BTreeSet::new();
                    for (scope, type_name, id, draws) in own.chain(bound).chain(scoped) {
                        let scope = ScopeRef::new(scope).unwrap();
                        let type_name = type_name.and_then(Json::as_str).unwrap();
                        let id = RecordId::new(id.unwrap()).unwrap();

                        let found = KeySet::touching(&handle, type_name, &id).map(|touching| {
                            let found = store.load(&Selection::new(touching)).unwrap();
                            found.bodies().iter().any(|body| body.key() == &writing)
                        });
                        let from_its_scope = [
                            SearchKey::drawn(&handle, type_name, &id, &scope),
                            SearchKey::referred(&handle, type_name, &id, &scope),
                        ];
                        let from_its_scope =
                            from_its_scope.map(|key| record.search_keys().contains(&key));
                        assert!(
                            found.contains(&true) && from_its_scope[0] != from_its_scope[1],
                            "{} · {local_id}",
                            device.place()
                        );
                        if draws {
                            assert!(from_its_scope[0], "{} · {local_id}", device.place());
                            own_deltas.insert(SearchKey::drawn(&handle, type_name, &id, &scope));
                        }

                        names += 1;
                    }

                    let mut held = BTreeSet::new();
                    let mut values = vec![entry];
                    while let Some(value) = values.pop() {
                        held.insert(Canonical::new(value));
                        match value {
                            Json::Array(items) => values.extend(items.iter()),
                            Json::Object(object) => {
                                values.extend(object.members().iter().map(|(_, value)| value))
                            }
                            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => {}
                        }
                    }

                    for search_key in record.search_keys() {
                        let [KeyPart::Text(kind), _, _, KeyPart::Text(id), _] =
                            &search_key.parts()[..]
                        else {
                            continue;
                        };
                        match &**kind {
                            "touched" => {
                                assert!(own_deltas.contains(search_key));
                                drawn += 1;
                            }
                            "referred" => referred += 1,
                            _ => continue,
                        }

                        let id = Canonical::new(&Json::parse(id.as_bytes()).unwrap());
                        assert!(held.contains(&id), "{} · {local_id}", device.place());
                    }
                }
            }
        }
    }

    assert_eq!(names, 1259);
    assert_eq!((drawn, referred), (1102, 241));
}

// The law's own vectors say what a record and a command refer to, and in which scope each lives; an entry that writes one is keyed by exactly those.
#[test]
fn an_entry_touches_the_records_the_laws_traversal_reads_in_what_it_writes() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let traversal = Path::new(CONTRACT).join("sync/corpus/refs/traversal.json");
    let vectors = Json::parse(&fs::read(traversal).unwrap()).unwrap();

    let mut read = 0;
    for vector in vectors.as_array().unwrap() {
        let name = vector.get("name").and_then(Json::as_str).unwrap();
        let input = vector.get("input").unwrap();
        let scope = input.get("scope").and_then(Json::as_str).unwrap();
        let written = match (input.get("record"), input.get("cmd")) {
            (Some(record), None) => format!(r#""d":[{}]"#, Canonical::new(record).as_str()),
            (None, Some(cmd)) => format!(r#""cmd":{}"#, Canonical::new(cmd).as_str()),
            (Some(_), Some(_)) | (None, None) => panic!("{name} reads a record or a command"),
        };
        let entry = format!(
            r#"{{"localId":"g1/0","gestureId":"g1","scope":"{scope}","state":"ready","commitOrder":1,"lineage":"anon",
                "releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa","intent":{{"scope":"{scope}","gestureId":"g1",{written}}}}}"#
        );
        let entry = Json::parse(entry.as_bytes()).unwrap();
        let entry = OutboxEntry::new(handle.clone(), &registry, &entry).unwrap();

        let records = entry.stored();
        let search_keys = records.iter().flat_map(StoredRecord::search_keys);
        let touched = search_keys.filter_map(|search_key| {
            let [
                KeyPart::Text(kind),
                _,
                KeyPart::Text(type_name),
                KeyPart::Text(id),
                KeyPart::Text(scope),
            ] = &search_key.parts()[..]
            else {
                return None;
            };
            let named = (scope.to_string(), type_name.to_string(), id.to_string());
            ["touched", "referred"].contains(&&**kind).then_some(named)
        });
        let touched: BTreeSet<(String, String, String)> = touched.collect();

        let references = vector.get("expect").and_then(|expect| expect.get("references"));
        let read_by_the_law =
            references.and_then(Json::as_array).unwrap().iter().map(|reference| {
                let scope = reference.get("scope").and_then(Json::as_str).unwrap();
                let type_name = reference.get("t").and_then(Json::as_str).unwrap();
                let id = Canonical::new(reference.get("id").unwrap());
                (
                    scope.to_string(),
                    type_name.to_string(),
                    id.as_str().to_string(),
                )
            });
        assert_eq!(
            touched,
            read_by_the_law.collect::<BTreeSet<(String, String, String)>>(),
            "{name}"
        );

        read += 1;
    }

    assert_eq!(read, 10);
}

#[test]
fn the_entries_that_write_a_scope_are_found_by_it_whatever_they_name_there() {
    let mut scopes = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(corpus.registry()) {
                let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();

                // An entry writes its own scope and each scope its command predicts in, with deltas or with none.
                let mut walked: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
                for entry in outbox {
                    let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
                    let own = entry.get("scope").and_then(Json::as_str).unwrap();
                    let predictions =
                        entry.get("predictions").and_then(Json::as_array).unwrap_or_default();
                    let predicted = predictions
                        .iter()
                        .map(|prediction| prediction.get("scope").and_then(Json::as_str).unwrap());

                    for scope in [own].into_iter().chain(predicted) {
                        walked.entry(scope).or_default().insert(local_id);
                    }
                }

                for (scope, local_ids) in &walked {
                    let scope = ScopeRef::new(scope).unwrap();
                    let found = store
                        .load(&Selection::new(KeySet::touching_scope(&handle, &scope)))
                        .unwrap();
                    let found = found
                        .bodies()
                        .iter()
                        .map(|body| body.key().text(1, "a local id").unwrap().into_owned());
                    let local_ids = local_ids.iter().map(|local_id| (*local_id).to_owned());
                    assert_eq!(
                        found.collect::<BTreeSet<String>>(),
                        local_ids.collect::<BTreeSet<String>>(),
                        "{}",
                        device.place()
                    );

                    scopes += 1;
                }
            }
        }
    }

    assert_eq!(scopes, 694);
}

// The law draws an entry's own deltas, those its command predicts in its scope and those it predicts in another.
#[test]
fn a_place_an_entry_writes_or_predicts_is_found_in_the_queue_of_its_list() {
    let mut places = 0;
    let mut predicted = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(registry) {
                let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                for entry in outbox {
                    let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
                    let intent = entry.get("intent").unwrap();
                    let own = intent.get("scope").and_then(Json::as_str).unwrap();

                    let mut drawn = vec![
                        (own, false, intent.get("d")),
                        (own, true, entry.get("predict")),
                    ];
                    let predictions =
                        entry.get("predictions").and_then(Json::as_array).unwrap_or_default();
                    for prediction in predictions {
                        let scope = prediction.get("scope").and_then(Json::as_str).unwrap();
                        drawn.push((scope, true, prediction.get("d")));
                    }

                    let mut walked: Vec<(&str, &str, &str, &str, bool)> = Vec::new();
                    for (scope, by_prediction, deltas) in drawn {
                        for delta in deltas.and_then(Json::as_array).unwrap_or_default() {
                            let type_name = delta.get("t").and_then(Json::as_str).unwrap();
                            // A type the registry does not declare has no list.
                            let Some(declared) = registry.type_decl(type_name) else {
                                continue;
                            };
                            let written = delta.get("f").and_then(Json::as_object);

                            for (field, register) in
                                written.map(Object::members).unwrap_or_default()
                            {
                                let declared_field = declared.field(field);
                                let ordered =
                                    declared_field.is_some_and(|field| field.orders_records());
                                let place = register
                                    .as_array()
                                    .and_then(<[Json]>::first)
                                    .and_then(Json::as_str);
                                if let Some(place) = place.filter(|_| ordered) {
                                    walked.push((scope, type_name, field, place, by_prediction));
                                }
                            }
                        }
                    }

                    for (scope, type_name, field, place, by_prediction) in &walked {
                        let scope_ref = ScopeRef::new(scope).unwrap();
                        let list = SearchKey::queued_list(&handle, &scope_ref, type_name, field);
                        let whole = store
                            .load(&Selection::new(KeySet::list(
                                Table::OutboxEntry,
                                list.clone(),
                                None,
                            )))
                            .unwrap();
                        let anchor = OrderKey::new(place).unwrap();
                        let above = store
                            .load(&Selection::new(KeySet::list(
                                Table::OutboxEntry,
                                list,
                                Some(&anchor),
                            )))
                            .unwrap();

                        let holds_entry = |answered: &Answered| {
                            let mut local_ids = answered
                                .bodies()
                                .iter()
                                .map(|body| body.key().text(1, "a local id"));
                            local_ids.any(|found| found.unwrap() == local_id)
                        };
                        let writes_above = walked.iter().any(|other| {
                            let (other_scope, other_type, other_field, other_place, _) = other;
                            (other_scope, other_type, other_field) == (scope, type_name, field)
                                && other_place > place
                        });
                        assert!(holds_entry(&whole), "{} · {local_id}", device.place());
                        assert_eq!(
                            holds_entry(&above),
                            writes_above,
                            "{} · {local_id}",
                            device.place()
                        );

                        places += 1;
                        predicted += usize::from(*by_prediction);
                    }
                }
            }
        }
    }

    assert_eq!(places, 56);
    assert_eq!(predicted, 36);
}

#[test]
fn the_queue_is_found_by_state_in_commit_order_and_its_holds_by_their_deadlines() {
    let mut queues = 0;
    let mut deadlines = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(corpus.registry()) {
                let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                let count = |entry: &Json, member: &str| {
                    entry
                        .get(member)
                        .and_then(Json::as_number)
                        .and_then(Number::safe_count)
                        .unwrap()
                };
                let local_id =
                    |entry: &Json| entry.get("localId").and_then(Json::as_str).unwrap().to_string();
                let in_state = |state: EntryState| {
                    outbox.iter().filter(move |entry| {
                        entry.get("state").and_then(Json::as_str) == Some(state.name())
                    })
                };

                for state in EntryState::ALL {
                    let mut walked: Vec<(u64, String)> = in_state(state)
                        .map(|entry| (count(entry, "commitOrder"), local_id(entry)))
                        .collect();
                    walked.sort();

                    let found = store
                        .load(&Selection::new(KeySet::standing(&handle, state.name())))
                        .unwrap();
                    let found =
                        found.bodies().iter().map(|body| body.key().text(1, "a local id").unwrap());
                    let walked_ids = walked.iter().map(|(_, local_id)| local_id.as_str());
                    assert_eq!(
                        found.collect::<Vec<_>>(),
                        walked_ids.collect::<Vec<_>>(),
                        "{}",
                        device.place()
                    );

                    queues += usize::from(!walked.is_empty());
                }

                let held: BTreeSet<(u64, String)> = in_state(EntryState::Held)
                    .map(|entry| (count(entry, "releaseAt"), local_id(entry)))
                    .collect();
                for (now, _) in &held {
                    let found = store.load(&Selection::new(KeySet::due(&handle, *now))).unwrap();
                    let found =
                        found.bodies().iter().map(|body| body.key().text(1, "a local id").unwrap());
                    let walked_due = held.iter().filter(|(release_at, _)| release_at <= now);
                    let walked_ids = walked_due.map(|(_, local_id)| local_id.as_str());
                    assert_eq!(
                        found.collect::<Vec<_>>(),
                        walked_ids.collect::<Vec<_>>(),
                        "{}",
                        device.place()
                    );

                    deadlines += 1;
                }
            }
        }
    }

    assert_eq!(queues, 601);
    assert_eq!(deadlines, 45);
}

#[test]
fn a_gesture_id_is_found_taken_in_whichever_replica_holds_it_and_free_where_none_does() {
    let mut gestures = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            let mut walked: BTreeMap<&str, BTreeSet<Key>> = BTreeMap::new();
            for (handle, replica) in device.replicas() {
                let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                for entry in outbox {
                    let gesture = entry.get("gestureId").and_then(Json::as_str).unwrap();
                    let local_id = entry.get("localId").and_then(Json::as_str).unwrap();
                    let writing = [handle.as_str(), local_id, "writing"].map(KeyPart::text);
                    walked
                        .entry(gesture)
                        .or_default()
                        .insert(Key::new(Table::OutboxEntry, &writing));
                }

                let notices = replica.get("notices").and_then(Json::as_array).unwrap_or_default();
                for notice in notices {
                    let id = notice.get("id").and_then(Json::as_str).unwrap();
                    let local_id = id.strip_prefix("notice:").unwrap();
                    let (gesture, _) = local_id.rsplit_once('/').unwrap();
                    let key = [handle.as_str(), id].map(KeyPart::text);
                    walked.entry(gesture).or_default().insert(Key::new(Table::Notice, &key));
                }

                // An Undo record is named by the first gesture id it took, and a request took a second for its inverse act.
                let undo_tables = [
                    ("journal", Table::ReversibleAct, &["actId"][..]),
                    (
                        "inverses",
                        Table::InverseRequest,
                        &["requestId", "inverseActId"][..],
                    ),
                    (
                        "cancellations",
                        Table::CancellationReceipt,
                        &["inverseActId"][..],
                    ),
                ];
                for (part, table, taken) in undo_tables {
                    let records = replica.get(part).and_then(Json::as_array).unwrap_or_default();
                    for record in records {
                        let taken =
                            taken.iter().map(|id| record.get(id).and_then(Json::as_str).unwrap());
                        let taken: Vec<&str> = taken.collect();
                        let key = [handle.as_str(), taken[0]].map(KeyPart::text);
                        let key = Key::new(table, &key);

                        for gesture in taken {
                            walked.entry(gesture).or_default().insert(key.clone());
                        }
                    }
                }
            }

            let holding = [
                Table::OutboxEntry,
                Table::Notice,
                Table::ReversibleAct,
                Table::InverseRequest,
                Table::CancellationReceipt,
            ];
            for (gesture, holders) in &walked {
                let gesture = GestureId::new(gesture);
                let mut found = BTreeSet::new();
                for table in holding {
                    let held =
                        store.load(&Selection::new(KeySet::gesture(table, &gesture))).unwrap();
                    found.extend(held.bodies().iter().map(|body| body.key().clone()));
                }
                assert_eq!(&found, holders, "{}", device.place());

                gestures += 1;
            }

            let never_taken = GestureId::new("a gesture no device holds");
            let entries = store
                .load(&Selection::new(KeySet::gesture(
                    Table::OutboxEntry,
                    &never_taken,
                )))
                .unwrap();
            assert_eq!(entries.bodies(), []);
        }
    }

    assert_eq!(gestures, 1350);
}

// A receipt moves the preimages of the records it names, so an act is found by each record a preimage of it read, in that scope.
#[test]
fn the_acts_that_read_a_record_before_they_wrote_it_are_found_by_that_record_in_its_scope() {
    let mut records = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(corpus.registry()) {
                let journal = replica.get("journal").and_then(Json::as_array).unwrap_or_default();

                let mut walked: BTreeMap<(&str, &str, Canonical), BTreeSet<&str>> = BTreeMap::new();
                for act in journal {
                    let act_id = act.get("actId").and_then(Json::as_str).unwrap();
                    let sources = act.get("sourceEntries").and_then(Json::as_array).unwrap();
                    let preimages = sources.iter().flat_map(|source| {
                        source.get("preimages").and_then(Json::as_array).unwrap()
                    });

                    for preimage in preimages {
                        let target = preimage.get("target").unwrap();
                        let scope = target.get("scope").and_then(Json::as_str).unwrap();
                        let type_name = target.get("t").and_then(Json::as_str).unwrap();
                        let id = Canonical::new(target.get("id").unwrap());
                        walked.entry((scope, type_name, id)).or_default().insert(act_id);
                    }
                }

                for ((scope, type_name, id), act_ids) in &walked {
                    let scope = ScopeRef::new(scope).unwrap();
                    let id = RecordId::new(&Json::parse(id.as_str().as_bytes()).unwrap()).unwrap();
                    let read_before =
                        Selection::new(KeySet::preimages(&handle, &scope, type_name, &id));
                    let found = store.load(&read_before).unwrap();
                    let found = found
                        .bodies()
                        .iter()
                        .map(|body| body.key().text(1, "an act's id").unwrap().into_owned());
                    let act_ids = act_ids.iter().map(|act_id| (*act_id).to_owned());
                    assert_eq!(
                        found.collect::<BTreeSet<String>>(),
                        act_ids.collect::<BTreeSet<String>>(),
                        "{}",
                        device.place()
                    );

                    records += 1;
                }

                let scope = ScopeRef::new("self/probe").unwrap();
                let never_read = RecordId::named("a record no act read");
                let read_before =
                    Selection::new(KeySet::preimages(&handle, &scope, "card", &never_read));
                assert_eq!(store.load(&read_before).unwrap().bodies(), []);
            }
        }
    }

    assert_eq!(records, 112);
}

#[test]
fn the_count_under_a_cap_is_kept_as_a_walk_of_the_scope_counts_it_and_a_staging_set_has_its_own() {
    let mut counted = 0;
    let mut staged = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();
        let capped = registry.types().iter().filter(|type_decl| type_decl.cap().is_some());
        let capped: Vec<&str> = capped.map(|type_decl| type_decl.name()).collect();

        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, replica) in device.read_replicas(registry) {
                let cursors = replica.get("cursors").and_then(Json::as_object);
                for (scope, _) in cursors.map(Object::members).unwrap_or_default() {
                    let key = CursorRec::key(&handle, &ScopeRef::new(scope).unwrap());
                    let named = Selection::new(KeySet::keys(BTreeSet::from([key])));
                    let loaded = store.load(&named).unwrap();
                    let cursor = CursorRec::read(&loaded.bodies()[0], &[], registry).unwrap();

                    let confirmed =
                        replica.get("confirmed").and_then(|confirmed| confirmed.get(scope));
                    let staging = replica.get("staging").and_then(|staging| staging.get(scope));
                    let row_sets = [
                        (Some(cursor.current()), confirmed, false),
                        (
                            cursor.staging(),
                            staging.and_then(|set| set.get("rows")),
                            true,
                        ),
                    ];
                    for (tally, rows, in_staging) in row_sets {
                        let rows = rows.and_then(Json::as_array).unwrap_or_default();
                        assert_eq!(tally.is_none(), staging.is_none() && in_staging);

                        for type_name in &capped {
                            let of_type = rows.iter().filter(|row| {
                                row.get("t").and_then(Json::as_str) == Some(type_name)
                            });
                            let visible = of_type.filter(|row| {
                                Row::decode(registry, row).unwrap().record().is_visible()
                            });
                            let walked = visible.count() as u64;

                            let kept = tally.map_or(0, |tally| tally.count(type_name));
                            assert_eq!(kept, walked, "{}", device.place());

                            counted += usize::from(walked > 0 && !in_staging);
                            staged += usize::from(walked > 0 && in_staging);
                        }
                    }
                }
            }
        }
    }

    assert_eq!(counted, 877);
    assert_eq!(staged, 1);
}

// The corpora stage one count, so every pulled scope is staged whole here: a boot that holds every row and has swapped none.
#[test]
fn a_scope_staged_whole_keeps_its_counts_with_its_staging_set_and_none_with_its_own_rows() {
    let members = |part: &Json| -> BTreeMap<Box<str>, Json> {
        part.as_object().unwrap().members().iter().cloned().collect()
    };
    let object = |members: BTreeMap<Box<str>, Json>| Json::Object(Object::new(members));
    let mut staged = 0;
    let mut none_to_stage = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();
        let capped = registry.types().iter().filter(|type_decl| type_decl.cap().is_some());
        let capped: Vec<&str> = capped.map(|type_decl| type_decl.name()).collect();

        for device in corpus.devices() {
            // A row or a cursor its type does not read leaves a digest that no rows sum to: such a device is none to stage whole.
            let unsummed = [Table::ConfirmedRow, Table::CursorRec];
            if device.unread(registry).iter().any(|key| unsummed.contains(&key.table())) {
                none_to_stage += 1;
                continue;
            }

            for (handle, replica) in device.read_replicas(registry) {
                let mut parts = members(&replica);
                let Some(confirmed) = parts.remove("confirmed") else {
                    continue;
                };
                let Some(cursors) = parts.get("cursors") else {
                    continue;
                };

                // Each scope's rows go to its staging set under their digest, and its cursor is left with the digest of no row.
                let mut cursors = members(cursors);
                let mut staging = BTreeMap::new();
                for (scope, rows) in confirmed.as_object().unwrap().members() {
                    let Some(cursor) = cursors.get(scope) else {
                        continue;
                    };
                    let mut cursor = members(cursor);

                    let staged_set = BTreeMap::from([
                        (Box::from("digest"), cursor["digest"].clone()),
                        (Box::from("rows"), rows.clone()),
                    ]);
                    staging.insert(scope.clone(), object(staged_set));

                    let of_no_row = Json::String(Digest::ZERO.to_string().into());
                    cursor.insert("digest".into(), of_no_row);
                    cursors.insert(scope.clone(), object(cursor));
                }
                parts.insert("cursors".into(), object(cursors));
                parts.insert("staging".into(), object(staging.clone()));

                // The replica alone makes a device, which names it active unless it is dormant.
                let id = parts["meta"].get("replica").unwrap().clone();
                let dormant = parts["meta"].get("state").and_then(Json::as_str) == Some("dormant");
                let replicas = Json::Array(vec![object(parts)].into());
                let mut staged_device = BTreeMap::from([(Box::from("replicas"), replicas)]);
                if !dormant {
                    staged_device.insert("active".into(), id);
                }

                let staged_device = Device::decode(&object(staged_device), registry).unwrap();
                let mut host = MemoryHost::new(corpus.replica());
                host.seed(staged_device).unwrap();
                let store = host.store();

                for (scope, staged_set) in &staging {
                    let key = CursorRec::key(&handle, &ScopeRef::new(scope).unwrap());
                    let named = Selection::new(KeySet::keys(BTreeSet::from([key])));
                    let loaded = store.load(&named).unwrap();
                    let cursor = CursorRec::read(&loaded.bodies()[0], &[], registry).unwrap();
                    let rows = staged_set.get("rows").and_then(Json::as_array).unwrap();

                    for type_name in &capped {
                        let of_type = rows
                            .iter()
                            .filter(|row| row.get("t").and_then(Json::as_str) == Some(type_name));
                        let visible = of_type.filter(|row| {
                            Row::decode(registry, row).unwrap().record().is_visible()
                        });
                        let walked = visible.count() as u64;

                        let kept = cursor.staging().map_or(0, |tally| tally.count(type_name));
                        assert_eq!(kept, walked, "{}", device.place());
                        assert_eq!(cursor.current().count(type_name), 0, "{}", device.place());

                        staged += usize::from(walked > 0);
                    }
                }
            }
        }
    }

    assert_eq!(staged, 873);
    assert_eq!(none_to_stage, 4);
}

// A limit ends an answer where the walk stopped, so a stored key past that end is not loaded: it is never taken for absent.
#[test]
fn a_stored_key_a_limited_walk_did_not_reach_is_not_loaded_from_either_end_of_any_table() {
    let mut not_reached_upwards = 0;
    let mut not_reached_downwards = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let store = host.store();

            for (handle, _) in device.replicas() {
                for table in Table::ALL {
                    let of_replica = KeySet::replica(table, &handle);
                    let whole = store.load(&Selection::new(of_replica.clone())).unwrap();

                    for limit in 0..whole.bodies().len() {
                        for direction in [Direction::Ascending, Direction::Descending] {
                            let limited = Selection::first(of_replica.clone(), limit, direction);
                            let slice = Slice::new(vec![store.load(&limited).unwrap()]);
                            let mut reader = SliceReader::new(&slice);

                            let mut reached = 0;
                            let mut not_reached = 0;
                            for body in whole.bodies() {
                                let found = reader.find(body.key());
                                let place = device.place();
                                assert_ne!(found, Found::Absent, "{place} {table:?} {limit}");

                                reached += usize::from(found == Found::Body(body));
                                not_reached += usize::from(found == Found::Lacking);
                            }
                            assert_eq!(reached, limit, "{} {table:?}", device.place());

                            match direction {
                                Direction::Ascending => not_reached_upwards += not_reached,
                                Direction::Descending => not_reached_downwards += not_reached,
                            }
                        }
                    }
                }
            }
        }
    }

    assert_eq!(not_reached_upwards, 22603);
    assert_eq!(not_reached_downwards, 22603);
}

// Two members at one place keep the order of their ids, and neither is above the other.
#[test]
fn members_at_one_place_are_listed_by_their_ids_and_the_next_above_them_is_the_next_place() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
    let card = |id: &str, title: &str, place: &str| {
        let row = format!(
            r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                "life":["alive","1000:0:r_aaaaaaaaaaaa"],
                "f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"],"ord":["{place}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
        );
        ConfirmedRow::new(
            row_set.clone(),
            &registry,
            &Json::parse(row.as_bytes()).unwrap(),
        )
        .unwrap()
    };

    let cards = [
        card("cardAAAA0003", "Small task", "a0"),
        card("cardAAAA0002", "Original task", "a1"),
        card("cardAAAA0001", "Big task", "a0"),
    ];
    let store = MemoryStore::holding(cards.iter().flat_map(Stored::stored).collect());

    let list = SearchKey::list(&row_set, "card", "ord");
    let ids = |selection: Selection| {
        let found = store.load(&selection).unwrap();
        let ids =
            found.bodies().iter().map(|body| body.key().text(4, "an id").unwrap().to_string());
        ids.collect::<Vec<String>>()
    };
    let whole = KeySet::list(Table::ConfirmedRow, list.clone(), None);
    let shared_place = OrderKey::new("a0").unwrap();
    let above = KeySet::list(Table::ConfirmedRow, list, Some(&shared_place));

    assert_eq!(
        ids(Selection::new(whole.clone())),
        [
            r#""cardAAAA0001""#,
            r#""cardAAAA0003""#,
            r#""cardAAAA0002""#
        ]
    );
    assert_eq!(
        ids(Selection::first(above, 1, Direction::Ascending)),
        [r#""cardAAAA0002""#]
    );
    assert_eq!(
        ids(Selection::first(whole, 2, Direction::Descending)),
        [r#""cardAAAA0002""#, r#""cardAAAA0003""#]
    );
}

// What a store's index answers a limit by itself: its first entries, which are one record twice where that record holds two places of the list.
#[test]
fn an_entry_that_wrote_two_cards_of_a_list_is_met_at_both_places_and_a_limit_counts_both() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let scope = ScopeRef::new("self/probe").unwrap();
    let entry = |gesture: &str, commit_order: u64, cards: &[(&str, &str)]| {
        let deltas = cards.iter().map(|(id, place)| {
            format!(
                r#"{{"t":"card","id":"{id}","f":{{"ord":["{place}","5000:0:r_aaaaaaaaaaaa"]}}}}"#
            )
        });
        let deltas = deltas.collect::<Vec<String>>().join(",");
        let entry = format!(
            r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","scope":"self/probe","state":"ready",
                "commitOrder":{commit_order},"lineage":"anon","releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"{gesture}","d":[{deltas}]}}}}"#
        );
        OutboxEntry::new(
            handle.clone(),
            &registry,
            &Json::parse(entry.as_bytes()).unwrap(),
        )
        .unwrap()
    };

    let two_cards = entry("g1", 1, &[("cardAAAA0001", "a1"), ("cardAAAA0002", "a2")]);
    let third_card = entry("g2", 2, &[("cardAAAA0003", "a3")]);
    let store = MemoryStore::holding([two_cards.stored(), third_card.stored()].concat());

    let list = SearchKey::queued_list(&handle, &scope, "card", "ord");
    let cards = KeySet::list(Table::OutboxEntry, list, None);
    let met = |selection: Selection| {
        let found = store.load(&selection).unwrap();
        let entries =
            found.bodies().iter().map(|body| body.key().text(1, "a local id").unwrap().to_string());
        (entries.collect::<Vec<String>>(), found.stopped())
    };

    assert_eq!(
        met(Selection::new(cards.clone())),
        (vec!["g1/0".into(), "g1/0".into(), "g2/0".into()], false)
    );
    // The first two places are one entry's: read as one record, the list would end before the third card.
    assert_eq!(
        met(Selection::first(cards.clone(), 2, Direction::Ascending)),
        (vec!["g1/0".into(), "g1/0".into()], true)
    );
    assert_eq!(
        met(Selection::first(cards, 2, Direction::Descending)),
        (vec!["g2/0".into(), "g1/0".into()], true)
    );
}

// The corpora's bound targets name ids their entries name elsewhere, so here one is called with an id nothing else holds.
#[test]
fn a_command_called_with_one_id_and_bound_to_another_is_found_by_both() {
    let registry = load_probe_registry().unwrap();
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let entry = r#"{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"sent","lineage":"anon",
        "commitOrder":1,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/probe","gestureId":"g1","cmd":{"name":"probe.capture","args":{}}},
        "writeTargets":[{"t":"run","from":"runAAAA0001","id":"runAAAA0002","born":"5000:0:srv"}]}"#;
    let entry = OutboxEntry::new(
        handle.clone(),
        &registry,
        &Json::parse(entry.as_bytes()).unwrap(),
    )
    .unwrap();

    let store = MemoryStore::holding(entry.stored());

    let halves_found = |id: &str| {
        let id = RecordId::new(&Json::String(id.into())).unwrap();
        KeySet::touching(&handle, "run", &id).map(|touching| {
            let found = store.load(&Selection::new(touching)).unwrap();
            let halves = found.bodies().iter().map(|body| body.key().text(2, "a half").unwrap());
            halves.map(String::from).collect::<Vec<String>>()
        })
    };
    let only_referred = [vec![], vec!["writing".to_string()]];
    assert_eq!(halves_found("runAAAA0001"), only_referred);
    assert_eq!(halves_found("runAAAA0002"), only_referred);
    assert_eq!(
        halves_found("runAAAA0003"),
        [vec![], vec![]] as [Vec<String>; 2]
    );
}
