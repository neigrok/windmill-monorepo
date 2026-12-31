use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry, load_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::cursor::{Cursor, CursorMode};
use sync_core::declarations::identity::Identity;
use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::order_key::{DrawnList, ListMember, OrderKey, StoredList};
use sync_core::stamp::Actor;
use sync_replica::call::Query;
use sync_replica::door::Door;
use sync_replica::errors::FrameFault;
use sync_replica::given::Given;
use sync_replica::instance::actor::EngineActor;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::model::references::RecordName;
use sync_replica::outcome::Reading;
use sync_replica::queries::anchor_place::AnchorPlaceQuery;
use sync_replica::queries::arguments::{ScopeNames, ScopePart, ScopeType};
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::last_place::LastPlaceQuery;
use sync_replica::queries::record_id::RecordIdQuery;
use sync_replica::queries::records::RecordsQuery;
use sync_replica::queries::referring::ReferringQuery;
use sync_replica::queries::room::RoomQuery;
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, RowSet};
use sync_replica::store::selection::KeySet;
use sync_replica::store::slice::Slice;
use sync_replica::views::view::ViewKind;

use crate::corpus_devices::CorpusDevices;

// What a product's function reads through. No vector asks any of it, so each reader is held to what the corpora's devices hold: a scope's whole views, which the ledger's runner holds to the corpus, and the raw device. The rest is by hand: what each loads and in how many rounds, an id that is taken, and the arguments each refuses.

// The replica a raw device names as active.
fn active_replica(device: &Json) -> Option<&Json> {
    let active = device.get("active").and_then(Json::as_str)?;
    let replicas = device.get("replicas").and_then(Json::as_array)?;

    replicas.iter().find(|replica| {
        let id = replica.get("meta").and_then(|meta| meta.get("replica"));
        id.and_then(Json::as_str) == Some(active)
    })
}

// A record's name as a call says it.
fn name(record: &Json) -> Json {
    let named = ["t", "id"].map(|member| record.get(member).unwrap().clone());
    Json::Array(Box::new(named))
}

// John Doe's replica of the probe, with the parts of a replica a test gives it.
fn device(parts: &str) -> Json {
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}{parts}}}]}}"#
    );
    Json::parse(device.as_bytes()).unwrap()
}

// The rows a scope holds confirmed, as a part of the device, under the digest that sums them.
fn confirmed(registry: &Registry, scope: &str, rows: &[String]) -> String {
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new(scope).unwrap(), 0);
    let mut tally = Tally::new(0);
    for row in rows {
        let row = Json::parse(row.as_bytes()).unwrap();
        let row = ConfirmedRow::new(row_set.clone(), registry, &row).unwrap();
        tally = tally.confirmed(None, Some(&row));
    }

    format!(
        r#","confirmed":{{"{scope}":[{}]}},"cursors":{{"{scope}":{{"cursor":null,"digest":"{}","booted":true}}}}"#,
        rows.join(","),
        tally.digest()
    )
}

// A card of the probe as a row confirms it.
fn card(id: &str, title: &str) -> String {
    format!(
        r#"{{"t":"card","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
    )
}

// A held entry of the probe's own scope that creates a card.
fn held_create(gesture: &str, id: &str) -> String {
    format!(
        r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"John Doe","scope":"self/probe","state":"held",
            "commitOrder":1,"releaseAt":9000,"stamp":"5000:0:r_aaaaaaaaaaaa",
            "intent":{{"scope":"self/probe","gestureId":"{gesture}",
                       "d":[{{"t":"card","id":"{id}","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],
                              "f":{{"title":["Small task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
    )
}

// What each round of one query lacked over a host's store, by table and by how it asked, and its answer.
fn rounds(
    replica: &Replica,
    host: &MemoryHost<'_>,
    query: &Query,
) -> (Vec<Vec<String>>, Canonical) {
    let mut loaded = Slice::default();
    let mut lacked = Vec::new();

    loop {
        match replica.read(query, &loaded) {
            Reading::Answered(answer) => return (lacked, answer.canonical()),
            Reading::Lacks(lacks) => {
                let asked = lacks.rows().iter().map(|selection| match selection.key_set() {
                    KeySet::Keys(keys) => {
                        let tables: BTreeSet<&str> =
                            keys.iter().map(|key| key.table().name()).collect();
                        let tables: Vec<&str> = tables.into_iter().collect();
                        format!("{} by key of {}", keys.len(), tables.join(" and "))
                    }
                    KeySet::KeyRange { table, .. } => format!("a range of {}", table.name()),
                    KeySet::SearchRange { table, .. } => format!("a search of {}", table.name()),
                });
                lacked.push(asked.collect::<Vec<String>>());

                let answered = lacks.rows().iter().map(|selection| host.store().load(selection));
                loaded = loaded.with(answered.collect::<Result<_, _>>().unwrap());
            }
            Reading::Refused(refusal) => panic!("{refusal}"),
            Reading::ActRefused(refusal) => panic!("{refusal:?}"),
            Reading::Forgets(unread) => panic!("{}", unread.canonical().as_str()),
            Reading::Corrupt(error) => panic!("{error}"),
        }
    }
}

#[test]
fn over_every_corpus_device_the_records_named_and_those_of_a_type_are_what_its_whole_views_and_its_rows_hold()
 {
    let mut by_name = 0;
    let mut pending = 0;
    let mut by_type = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();
            let active = active_replica(device.device());

            for scope in device.named_scopes() {
                // A view that a body which does not decode ends is the views' own test's.
                let wholes = [ViewKind::Drawn, ViewKind::Stored]
                    .map(|kind| by_calls.query(&StepCall::view(&scope, kind)));
                let [Ok(drawn), Ok(stored)] = wholes else {
                    continue;
                };
                let wholes = [drawn, stored].map(|whole| Json::parse(whole.as_str().as_bytes()));
                let [drawn, stored] = wholes.map(Result::unwrap);
                let place = format!("{} · {scope}", device.place());

                let records_of = |whole: &Json| -> Vec<Json> {
                    whole.get("records").and_then(Json::as_array).unwrap().to_vec()
                };
                let keyed = |records: &[Json]| -> BTreeMap<Canonical, Json> {
                    let records = records.iter();
                    records.map(|record| (Canonical::new(&name(record)), record.clone())).collect()
                };
                let drawn_records = records_of(&drawn);
                let stored_records = keyed(&records_of(&stored));

                // The scope's rows as the raw device confirms them, and the records its queue names there.
                let scope_text = scope.to_string();
                let rows = active.and_then(|replica| replica.get("confirmed")?.get(&scope_text));
                let rows = keyed(rows.and_then(Json::as_array).unwrap_or_default());
                let outbox = active.and_then(|replica| replica.get("outbox")?.as_array());
                let mut queued: BTreeSet<Canonical> = BTreeSet::new();
                for entry in outbox.unwrap_or_default() {
                    // An entry that is no entry names no record: a store keeps it as it came, and no view folds it.
                    let Some(intent) = entry.get("intent") else {
                        continue;
                    };
                    let own = [intent.get("d"), entry.get("predict")];
                    let own = own.into_iter().flatten().map(|deltas| (intent.get("scope"), deltas));
                    let predictions = entry.get("predictions").and_then(Json::as_array);
                    let predicted = predictions.unwrap_or_default().iter();
                    let predicted = predicted.filter_map(|prediction| {
                        Some((prediction.get("scope"), prediction.get("d")?))
                    });

                    for (written_in, deltas) in own.chain(predicted) {
                        if written_in.and_then(Json::as_str) != Some(&scope_text) {
                            continue;
                        }
                        let deltas = deltas.as_array().unwrap_or_default().iter();
                        queued.extend(deltas.map(|delta| Canonical::new(&name(delta))));
                    }
                }

                // A row as a view starts from it: its parts without the server's order and times of it, and each text plain. Of a type the registry declares a part that holds nothing is left out; a row of another type is kept as it came.
                let view_form = |row: &Json| {
                    let type_name = row.get("t").and_then(Json::as_str).unwrap();
                    let is_declared = registry.type_decl(type_name).is_some();
                    let holds = |part: &Json| {
                        !is_declared
                            || part.as_object().is_none_or(|part| !part.members().is_empty())
                    };

                    let mut form = BTreeMap::new();
                    for part in ["born", "f", "id", "life", "t", "v"] {
                        let held = row.get(part).filter(|held| holds(held));
                        form.extend(held.map(|held| (Box::from(part), held.clone())));
                    }

                    if let Some(heads) = row.get("x").and_then(Json::as_object) {
                        let texts = heads.members().iter().filter_map(|(text, head)| {
                            let plain = head.get("text").and_then(Json::as_str)?;
                            Some((text.clone(), Json::String(plain.into())))
                        });
                        let texts = Json::Object(Object::new(texts.collect()));
                        form.extend(Some(texts).filter(holds).map(|texts| (Box::from("x"), texts)));
                    }
                    Json::Object(Object::new(form))
                };

                let mut expected = Vec::new();
                for record in &drawn_records {
                    let named = Canonical::new(&name(record));
                    let mut entry = BTreeMap::from([(Box::from("drawn"), record.clone())]);
                    if let Some(stored) = stored_records.get(&named) {
                        entry.insert("stored".into(), stored.clone());
                    }

                    if let Some(row) = rows.get(&named) {
                        entry.insert("confirmed".into(), view_form(row));

                        // The server's order and times of a row, and the rev of each text, are read under a type the registry declares.
                        let type_name = row.get("t").and_then(Json::as_str).unwrap();
                        if let Some(type_decl) = registry.type_decl(type_name) {
                            for part in ["rc", "ru", "seq"] {
                                entry.insert(part.into(), row.get(part).unwrap().clone());
                            }

                            let heads = row.get("x").and_then(Json::as_object).map(Object::members);
                            let declared = heads.unwrap_or_default().iter();
                            let declared =
                                declared.filter(|(text, _)| type_decl.field(text).is_some());
                            let revs: BTreeMap<Box<str>, Json> = declared
                                .map(|(text, head)| {
                                    (text.clone(), head.get("rev").unwrap().clone())
                                })
                                .collect();
                            if !revs.is_empty() {
                                entry.insert("rev".into(), Json::Object(Object::new(revs)));
                            }
                        }
                    }
                    expected.push(entry);
                }

                // Every record of the scope at once, with what another scope may hold and what nothing holds: those are no record of this reading.
                let mut names: Vec<Json> = drawn_records.iter().map(name).collect();
                names.push(Json::parse(br#"["card","no such record"]"#).unwrap());
                let asked = StepCall::records(&scope, &names);
                let answered = by_calls.query(&asked).unwrap();
                assert_eq!(through_the_door.query(&asked).unwrap(), answered, "{place}");

                // The same reading of the whole scope, and of each type it holds.
                let asked = StepCall::records_of(&scope, None);
                assert_eq!(by_calls.query(&asked).unwrap(), answered, "{place}");
                assert_eq!(through_the_door.query(&asked).unwrap(), answered, "{place}");
                let answered = Json::parse(answered.as_str().as_bytes()).unwrap();
                for type_decl in registry.types() {
                    if Some(type_decl.scope()) != registry.scope_kind(&scope) {
                        continue;
                    }
                    let entries = answered.get("records").and_then(Json::as_array).unwrap().iter();
                    let of_type = entries.filter(|entry| {
                        let drawn = entry.get("drawn").unwrap();
                        drawn.get("t").and_then(Json::as_str) == Some(type_decl.name())
                    });
                    let of_type = Json::Array(of_type.cloned().collect());
                    let of_type = ObjectBuilder::new().json("records", of_type).object();

                    let asked = StepCall::records_of(&scope, Some(type_decl.name()));
                    let read = by_calls.query(&asked).unwrap();
                    assert_eq!(read, Canonical::new(&of_type), "{place}");
                }

                let answered = answered.get("records").and_then(Json::as_array).unwrap();
                assert_eq!(answered.len(), expected.len(), "{place}");
                let mut pending_names = Vec::new();
                for (entry, mut expected) in answered.iter().zip(expected) {
                    let is_pending = entry.get("pending").and_then(Json::as_bool).unwrap();
                    expected.insert("pending".into(), Json::Bool(is_pending));
                    let expected = Json::Object(Object::new(expected));
                    assert_eq!(Canonical::new(entry), Canonical::new(&expected), "{place}");

                    // A record nothing is queued for is in each view as its row confirmed it, and one that is pending is named by an entry of the queue.
                    let named = Canonical::new(&name(entry.get("drawn").unwrap()));
                    if is_pending {
                        assert!(queued.contains(&named), "{place} · {}", named.as_str());
                        pending_names.push(name(entry.get("drawn").unwrap()));
                        pending += 1;
                    } else {
                        let forms = ["confirmed", "drawn", "stored"].map(|form| entry.get(form));
                        assert_eq!(forms[1], forms[0], "{place} · {}", named.as_str());
                        assert_eq!(forms[2], forms[0], "{place} · {}", named.as_str());
                    }
                    by_name += 1;
                }

                // The names of those pending are told of the queue alone.
                let pending_names = Canonical::new(&Json::Array(pending_names.into()));
                let asked = StepCall::pending_records(&scope);
                assert_eq!(by_calls.query(&asked).unwrap(), pending_names, "{place}");
                assert_eq!(
                    through_the_door.query(&asked).unwrap(),
                    pending_names,
                    "{place}"
                );

                // The records of each type the scope holds, as either view holds them.
                let held = registry
                    .types()
                    .iter()
                    .filter(|type_decl| Some(type_decl.scope()) == registry.scope_kind(&scope));
                for type_decl in held {
                    let type_name = Some(type_decl.name());

                    for (kind, whole) in [(ViewKind::Drawn, &drawn), (ViewKind::Stored, &stored)] {
                        let members =
                            |part: &str| whole.get(part).and_then(Json::as_array).unwrap();
                        let records = members("records").iter();
                        let records = records
                            .filter(|record| record.get("t").and_then(Json::as_str) == type_name);
                        let visible = members("visible").iter().filter(|shown| {
                            let named = shown.as_array().and_then(<[Json]>::first);
                            named.and_then(Json::as_str) == type_name
                        });
                        let view = ObjectBuilder::new()
                            .json("records", Json::Array(records.cloned().collect()))
                            .json("visible", Json::Array(visible.cloned().collect()));
                        let view = Canonical::new(&view.object());

                        let asked = StepCall::typed_records(&scope, kind, type_decl.name());
                        assert_eq!(by_calls.query(&asked).unwrap(), view, "{place}");
                        assert_eq!(through_the_door.query(&asked).unwrap(), view, "{place}");
                        by_type += 1;
                    }
                }
            }
        }
    }

    assert_eq!((by_name, pending, by_type), (4021, 815, 16948));
}

#[test]
fn over_every_corpus_device_the_spent_ids_and_the_device_rows_asked_for_are_those_its_active_replica_holds()
 {
    let mut spent_ids = 0;
    let mut undecoded = 0;
    let mut rows_by_key = 0;
    let mut rows_by_kind = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let Some(active) = active_replica(device.device()) else {
                continue;
            };
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();
            let members = |part: &str| {
                let held = active.get(part).and_then(Json::as_object).map(Object::members);
                held.unwrap_or_default()
            };

            // Each scope's spent ids, asked for by their names with one that is not spent, come back in the order of the names.
            for (scope_text, ids) in members("spentIds") {
                let Ok(scope) = ScopeRef::new(scope_text) else {
                    continue;
                };
                let mut ids = ids.as_array().unwrap().to_vec();
                ids.sort_by_key(|spent| {
                    let type_name = spent.get("t").and_then(Json::as_str).map(String::from);
                    (type_name, spent.get("id").map(Canonical::new))
                });
                let mut names: Vec<Json> = ids.iter().map(name).collect();
                names.push(Json::parse(br#"["card","no such record"]"#).unwrap());
                let held = ids.len();

                let expected = ObjectBuilder::new().json("spent", Json::Array(ids.into()));
                let expected = Canonical::new(&expected.object());
                let asked = StepCall::spent(&scope, &names);
                let place = format!("{} · {scope}", device.place());
                match (by_calls.query(&asked), through_the_door.query(&asked)) {
                    (Ok(by_calls), Ok(through_the_door)) => {
                        assert_eq!(by_calls, expected, "{place}");
                        assert_eq!(through_the_door, expected, "{place}");
                        spent_ids += held;
                    }
                    // A spent id that does not decode has its scope forgotten first, through the door as through the calls.
                    (
                        Err(HostError::Forgets(unread)),
                        Err(HostError::Forgets(through_the_door)),
                    ) => {
                        assert_eq!(through_the_door, unread, "{place}");
                        undecoded += 1;
                    }
                    (by_calls, through_the_door) => {
                        panic!("{place}: {by_calls:?} and through the door {through_the_door:?}")
                    }
                }
            }

            // Each product's rows under the keys its registry declares, asked for by their keys, and then kind by kind.
            for (product, rows) in members("device") {
                let declared = registry.product_id(product).map(|id| registry.product(id));
                let (Some(declared), Ok(scope)) =
                    (declared, ScopeRef::new(&format!("self/{product}")))
                else {
                    continue;
                };
                let place = format!("{} · {product}", device.place());

                let mut kinds: BTreeMap<&str, BTreeMap<Box<str>, Json>> = BTreeMap::new();
                for (key, value) in rows.as_object().unwrap().members() {
                    if let Some(kind) = declared.device_row(key) {
                        kinds.entry(kind.name()).or_default().insert(key.clone(), value.clone());
                    }
                }

                let every_row = kinds.values().flatten();
                let every_row: BTreeMap<Box<str>, Json> =
                    every_row.map(|(key, value)| (key.clone(), value.clone())).collect();
                let keys: Vec<&str> = every_row.keys().map(|key| &**key).collect();
                rows_by_key += keys.len();
                let asked = StepCall::device_rows(&scope, &keys);
                let expected = Canonical::new(&Json::Object(Object::new(every_row.clone())));
                assert_eq!(by_calls.query(&asked).unwrap(), expected, "{place}");
                assert_eq!(through_the_door.query(&asked).unwrap(), expected, "{place}");

                for (kind, of_kind) in kinds {
                    rows_by_kind += of_kind.len();
                    let asked = StepCall::device_rows_of_kind(&scope, kind);
                    let expected = Canonical::new(&Json::Object(Object::new(of_kind)));
                    assert_eq!(
                        by_calls.query(&asked).unwrap(),
                        expected,
                        "{place} · {kind}"
                    );
                    assert_eq!(
                        through_the_door.query(&asked).unwrap(),
                        expected,
                        "{place} · {kind}"
                    );
                }
            }
        }
    }

    assert_eq!(
        (spent_ids, undecoded, rows_by_key, rows_by_kind),
        (66, 1, 114, 114)
    );
}

// Each reader names what it lacks in no more rounds than a view does: the replicas' metas, then all that their handle keys, then what the cursor's row set and the entries met name. A kind of device row is one range, which loads no row of another kind, and 5,000 names are asked in the same three rounds as two.
#[test]
fn a_reader_lacks_in_a_views_three_rounds_at_most_and_loads_what_it_was_asked_and_no_more() {
    let registry = load_probe_registry().unwrap();
    let rows = [card("card0001", "Big task"), card("card0002", "Small task")];
    let held_board = r#"{"localId":"g_second/0","gestureId":"g_second","lineage":"John Doe","scope":"self/probe","state":"held",
        "commitOrder":2,"releaseAt":9000,"stamp":"5000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/probe","gestureId":"g_second",
                  "d":[{"t":"board","id":"b_00000001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]}}"#;
    let parts = format!(
        r#"{},"outbox":[{},{held_board}],"spentIds":{{"self/probe":[{{"t":"card","id":"card0009","born":"800:0:r_aaaaaaaaaaaa"}}]}},
            "device":{{"probe":{{"rack":{{"bar":20}},"picture:pictAAAA0001":"Big picture","picture:pictAAAA0002":"Small picture"}}}}"#,
        confirmed(&registry, "self/probe", &rows),
        held_create("g_first", "card0003"),
    );
    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let scope = ScopeRef::new("self/probe").unwrap();

    let read = |call: &StepCall| {
        let given = Given::new(None, None, None, call.draws().map(<[u8]>::to_vec));
        let query = Query::decode(replica.registry(), call.name(), call.args(), given).unwrap();
        rounds(&replica, &host, &query)
    };
    let names = |ids: &[&str]| -> Vec<Json> {
        let named = ids.iter().map(|id| format!(r#"["card","{id}"]"#));
        named.map(|name| Json::parse(name.as_bytes()).unwrap()).collect()
    };

    // A confirmed card, the card a held entry creates, and a card nothing holds: their rows by key, and the entry whole.
    let (lacked, records) = read(&StepCall::records(
        &scope,
        &names(&["card0001", "card0003", "card0007"]),
    ));
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec![
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "1 by key of CursorRec"
            ],
            vec!["3 by key of ConfirmedRow", "1 by key of OutboxEntry"],
        ]
    );
    let big_task = concat!(
        r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"#,
        r#""id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"t":"card"}"#,
    );
    let small_task = concat!(
        r#"{"born":"5000:0:r_aaaaaaaaaaaa","f":{"title":["Small task","5000:0:r_aaaaaaaaaaaa"]},"#,
        r#""id":"card0003","life":["alive","5000:0:r_aaaaaaaaaaaa"],"t":"card"}"#,
    );
    assert_eq!(
        records.as_str(),
        format!(
            r#"{{"records":[{{"confirmed":{big_task},"drawn":{big_task},"pending":false,"rc":1000,"ru":1000,"seq":1,"stored":{big_task}}},{{"drawn":{small_task},"pending":true}}]}}"#
        )
    );

    // The cards alone: the one range their rows are, and the one entry of the queue that touches a card.
    let (lacked, cards) = read(&StepCall::typed_records(&scope, ViewKind::Stored, "card"));
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of OutboxEntry", "1 by key of CursorRec"],
            vec!["a range of ConfirmedRow", "1 by key of OutboxEntry"],
        ]
    );
    assert_eq!(
        cards.as_str(),
        format!(
            r#"{{"records":[{big_task},{}],"visible":[["card","card0001"],["card","card0002"]]}}"#,
            big_task.replace("card0001", "card0002").replace("Big task", "Small task")
        )
    );

    // A spent id and a name that is not spent, by their keys.
    let (lacked, spent) = read(&StepCall::spent(&scope, &names(&["card0001", "card0009"])));
    assert_eq!(
        lacked,
        [vec!["a range of ReplicaMeta"], vec!["2 by key of SpentId"]]
    );
    assert_eq!(
        spent.as_str(),
        r#"{"spent":[{"born":"800:0:r_aaaaaaaaaaaa","id":"card0009","t":"card"}]}"#
    );

    // The pictures by their kind: one range of the index, which meets neither the rack nor a picture's key that holds no row.
    let (lacked, pictures) = read(&StepCall::device_rows_of_kind(&scope, "picture"));
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec!["a search of DeviceRow"]
        ]
    );
    assert_eq!(
        pictures.as_str(),
        r#"{"picture:pictAAAA0001":"Big picture","picture:pictAAAA0002":"Small picture"}"#
    );
    let (lacked, by_key) = read(&StepCall::device_rows(
        &scope,
        &["rack", "picture:pictAAAA0009"],
    ));
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec!["2 by key of DeviceRow"]
        ]
    );
    assert_eq!(by_key.as_str(), r#"{"rack":{"bar":20}}"#);

    // An id of a new card, minted of the bytes given: its spent id, its row and what is queued for it, by its name.
    let (lacked, _) = read(&StepCall::record_id(&scope, "card", &[], &[36; 64]));
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec![
                "a search of OutboxEntry",
                "2 by key of CursorRec and SpentId"
            ],
            vec!["1 by key of ConfirmedRow"],
        ]
    );

    // Names by the thousand are asked as two are: one range of the queue each, and their rows as one selection of keys.
    let many: BTreeSet<RecordName> = (0..5000)
        .map(|n| RecordName::new("card", RecordId::named(&format!("card{n:04}"))))
        .collect();
    let many = Query::Records(RecordsQuery::new(ScopePart::Named(ScopeNames::new(
        scope, many,
    ))));
    let (lacked, records) = rounds(&replica, &host, &many);
    let asked: Vec<usize> = lacked.iter().map(Vec::len).collect();
    assert_eq!(asked, [1, 5001, 2]);
    assert_eq!(
        lacked[2],
        ["5000 by key of ConfirmedRow", "1 by key of OutboxEntry"]
    );
    let records = Json::parse(records.as_str().as_bytes()).unwrap();
    assert_eq!(
        records.get("records").and_then(Json::as_array).unwrap().len(),
        3
    );
}

// What the work of a reading costs as its names grow: the evaluations alone, without the store's loads, which are the host's. Run by hand, it says the time of 500 names, of 5,000 and of 50,000 over a scope of 5,000 confirmed cards, the last of which names 45,000 that nothing holds.
#[test]
#[ignore = "measures a reading of 5,000 names beside one of 500 and one of 50,000: run by hand"]
fn a_reading_of_5000_names_is_measured_beside_one_of_500_and_one_of_50000() {
    let registry = load_probe_registry().unwrap();
    let rows: Vec<String> = (0..5000).map(|n| card(&format!("card{n:04}"), "Big task")).collect();
    let parts = confirmed(&registry, "self/probe", &rows);
    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let scope = ScopeRef::new("self/probe").unwrap();

    for asked in [500, 5000, 50000] {
        let names: BTreeSet<RecordName> = (0..asked)
            .map(|n| RecordName::new("card", RecordId::named(&format!("card{n:04}"))))
            .collect();
        let query = Query::Records(RecordsQuery::new(ScopePart::Named(ScopeNames::new(
            scope.clone(),
            names,
        ))));

        let mut loaded = Slice::default();
        let mut evaluating = Duration::ZERO;
        let answer = loop {
            let began = Instant::now();
            let reading = replica.read(&query, &loaded);
            evaluating += began.elapsed();

            match reading {
                Reading::Answered(answer) => break answer.canonical(),
                Reading::Lacks(lacks) => {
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

        let records = Json::parse(answer.as_str().as_bytes()).unwrap();
        let records = records.get("records").and_then(Json::as_array).unwrap();
        assert_eq!(records.len(), asked.min(5000));
        eprintln!("{asked} names: {evaluating:?} in evaluations");
    }
}

// An id is the first the type's recipe mints of the bytes given that nothing has taken: the ids its function was given before, a record its scope draws, a dead one and one a held entry creates among them, and an id its scope spent. One that is taken is minted again of the bytes that follow, and bytes that run out are asked for.
#[test]
fn an_id_for_a_new_record_is_one_its_scope_neither_draws_nor_spent_and_its_function_was_not_given()
{
    let registry = load_probe_registry().unwrap();
    let card_type = registry.type_decl("card").unwrap().clone();
    let Identity::Minted { mint, .. } = card_type.identity() else {
        panic!("the probe mints its cards' ids");
    };
    // Bytes for three ids, each byte choosing one symbol, and the ids they mint.
    let drawn: Vec<u8> = (0..mint.length() * 3).map(|byte| byte as u8).collect();
    let mut bytes = drawn.iter();
    let [first, second, third] = [(); 3].map(|()| mint.mint(&mut bytes).unwrap());
    let for_one = drawn.len() / 3;
    let scope = ScopeRef::new("self/probe").unwrap();

    let dead = card(&second, "Big task").replace("alive", "dead");
    let rows = [card(&first, "Big task")];
    let parts = [
        String::new(),
        confirmed(&registry, "self/probe", &rows),
        confirmed(&registry, "self/probe", &[dead]),
        format!(r#","outbox":[{}]"#, held_create("g_first", &first)),
        format!(
            r#","spentIds":{{"self/probe":[{{"t":"card","id":"{first}","born":"800:0:r_aaaaaaaaaaaa"}}]}}"#
        ),
    ];
    let replica = Replica::new(registry);
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    let asked = |parts: &str, taken: &[&str], drawn: &[u8]| {
        let call = StepCall::record_id(&scope, "card", taken, drawn);
        let mut by_calls = MemoryHost::new(&replica);
        let mut through_the_door = DoorHost::new(&door);
        let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

        let answers = hosts.map(|host| {
            host.request(&StepCall::seed_device(&device(parts))).unwrap();
            host.query(&call).map(|id| id.into_string())
        });
        let [by_calls, through_the_door] = answers;
        assert_eq!(through_the_door, by_calls);
        by_calls
    };
    let id = |id: &str| Ok(format!(r#""{id}""#));

    // Nothing holds the first id; its function was given it; a row confirms it; a held entry creates it; its scope spent it.
    assert_eq!(asked(&parts[0], &[], &drawn), id(&first));
    assert_eq!(asked(&parts[0], &[&first], &drawn), id(&second));
    assert_eq!(asked(&parts[1], &[], &drawn), id(&second));
    assert_eq!(asked(&parts[3], &[], &drawn), id(&second));
    assert_eq!(asked(&parts[4], &[], &drawn), id(&second));
    // A dead record keeps its id, and an id given and one drawn are both passed over.
    assert_eq!(asked(&parts[2], &[&first], &drawn), id(&third));

    // No byte, and bytes for one id that is taken: as many more as one id takes are asked for.
    let lacks = |draws: usize| {
        Err(HostError::LacksDraws {
            call: "recordId",
            draws,
        })
    };
    assert_eq!(asked(&parts[0], &[], &[]), lacks(mint.draws()));
    assert_eq!(
        asked(&parts[1], &[], &drawn[..for_one]),
        lacks(for_one + mint.draws())
    );
}

// A reader's arguments are held to the registry where they are read: a type its scope does not hold, a kind or a key its product does not declare and a type that mints no id are faults of the call, each at its place, through the calls and through the door.
#[test]
fn a_reader_refuses_a_type_a_kind_or_a_key_its_registry_does_not_declare_at_the_place_that_says_it()
{
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let by_calls = MemoryHost::new(&replica);
    let through_the_door = DoorHost::new(&door);
    let own = ScopeRef::new("self/probe").unwrap();
    let tree = ScopeRef::new("tree/b_00000001").unwrap();

    let refused = |call: StepCall, place: &'static str, expected: &'static str| {
        assert_eq!(
            by_calls.query(&call),
            Err(HostError::Arguments(FrameFault::shape(place, expected)))
        );
        assert_eq!(
            through_the_door.query(&call),
            Err(HostError::DoorUnreadable {
                frame: 0,
                fault: "shape".into(),
                place: Some(place.into()),
            })
        );
    };
    let a_type = "a type its scope holds";

    // A card is the probe's own scope's, and no type is named `task`.
    refused(
        StepCall::typed_records(&tree, ViewKind::Drawn, "card"),
        "args.type",
        a_type,
    );
    refused(
        StepCall::typed_records(&own, ViewKind::Drawn, "task"),
        "args.type",
        a_type,
    );
    refused(
        StepCall::record_id(&tree, "card", &[], &[]),
        "args.type",
        a_type,
    );
    // A day is keyed: its id is its product's to say.
    refused(
        StepCall::record_id(&own, "day", &[], &[]),
        "args.type",
        "a type whose records are born",
    );

    refused(
        StepCall::device_rows_of_kind(&own, "draft"),
        "args.kind",
        "a kind of row its product declares",
    );
    refused(
        StepCall::device_rows(&own, &["rack", "draft"]),
        "args.keys",
        "each a key a row of its product takes, each once",
    );
    refused(
        StepCall::device_rows(&own, &["rack", "rack"]),
        "args.keys",
        "each a key a row of its product takes, each once",
    );

    // A run has no cap, a card's title names no record and orders no list.
    let first_run = Json::String("run00001".into());
    refused(
        StepCall::room(&own, "run"),
        "args.type",
        "a type its registry caps",
    );
    refused(
        StepCall::referring(&own, ViewKind::Drawn, "card", "title", &first_run),
        "args.via",
        "a field of its type that names a record",
    );
    refused(
        StepCall::last_place(&own, "card", "title"),
        "args.field",
        "a field its type's records are in the order of",
    );
    let first_card = RecordId::new(&Json::String("card0001".into())).unwrap();
    refused(
        StepCall::anchor_place(&own, "card", "title", &first_card, None),
        "args.field",
        "a field its type's records are in the order of",
    );

    let twice = Json::parse(br#"[["card","card0001"],["card","card0001"]]"#).unwrap();
    let twice = twice.as_array().unwrap();
    let each_once = "each a type and an id, each once";
    refused(StepCall::records(&own, twice), "args.names", each_once);
    refused(StepCall::spent(&own, twice), "args.names", each_once);
}

// A host in Rust decodes no call: it makes a reader by its constructor. What it gives is held to the registry there, so it is told the fault a call is told, at the same place, and checks nothing again. A call's decoder makes its query by the same constructor, so what each makes of arguments that are right is every other test's.
#[test]
fn a_reader_made_by_its_constructor_is_refused_as_the_call_that_names_the_same_is() {
    let registry = load_probe_registry().unwrap();
    let own = ScopeRef::new("self/probe").unwrap();
    let tree = ScopeRef::new("tree/b_00000001").unwrap();
    let of_type =
        |scope: &ScopeRef, type_name: &str| ScopeType::new(&registry, scope.clone(), type_name);

    // A card is the probe's own scope's, and no type is named `task`.
    let types = [of_type(&tree, "card").err(), of_type(&own, "task").err()];

    // A day is keyed and a run has no cap. A card's title names no record and orders no list.
    let first_run = RecordId::new(&Json::String("run00001".into())).unwrap();
    let first_card = RecordId::new(&Json::String("card0001".into())).unwrap();
    let day = of_type(&own, "day").unwrap();
    let run = of_type(&own, "run").unwrap();
    let card = || of_type(&own, "card").unwrap();
    let readers = [
        RecordIdQuery::new(day, BTreeSet::new(), Vec::new()).err(),
        RoomQuery::new(run).err(),
        ReferringQuery::new(card(), "title", first_run, ViewKind::Drawn).err(),
        LastPlaceQuery::new(card(), "title").err(),
        AnchorPlaceQuery::new(card(), "title", first_card, None).err(),
    ];

    // No product is named `other`. The probe declares no kind `draft`, and no row of it takes that key.
    let elsewhere = ScopeRef::new("self/other").unwrap();
    let keys = |keys: &[&str]| DeviceRowsPart::Keys(keys.iter().map(|key| (*key).into()).collect());
    let rows =
        |scope: &ScopeRef, part: DeviceRowsPart| DeviceRowsQuery::new(&registry, scope, part).err();
    let device_rows = [
        rows(&elsewhere, keys(&["rack"])),
        rows(&own, DeviceRowsPart::Kind("draft".into())),
        rows(&own, keys(&["rack", "draft"])),
    ];

    let fault = |place, expected| Some(FrameFault::shape(place, expected));
    assert_eq!(
        types,
        [
            fault("args.type", "a type its scope holds"),
            fault("args.type", "a type its scope holds"),
        ]
    );
    assert_eq!(
        readers,
        [
            fault("args.type", "a type whose records are born"),
            fault("args.type", "a type its registry caps"),
            fault("args.via", "a field of its type that names a record"),
            fault(
                "args.field",
                "a field its type's records are in the order of"
            ),
            fault(
                "args.field",
                "a field its type's records are in the order of"
            ),
        ]
    );
    assert_eq!(
        device_rows,
        [
            fault("args.scope", "a scope its registry holds"),
            fault("args.kind", "a kind of row its product declares"),
            fault(
                "args.keys",
                "each a key a row of its product takes, each once"
            ),
        ]
    );
}

#[test]
fn over_every_corpus_device_the_records_that_name_one_a_types_room_and_a_lists_places_are_what_its_whole_views_hold()
 {
    let mut referring = 0;
    let mut rooms = 0;
    let mut lists = 0;
    let mut places = 0;

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            for scope in device.named_scopes() {
                let wholes = [ViewKind::Drawn, ViewKind::Stored]
                    .map(|kind| by_calls.query(&StepCall::view(&scope, kind)));
                let [Ok(drawn), Ok(stored)] = wholes else {
                    continue;
                };
                let wholes = [drawn, stored].map(|whole| Json::parse(whole.as_str().as_bytes()));
                let [drawn, stored] = wholes.map(Result::unwrap);
                let place = format!("{} · {scope}", device.place());

                // The records a whole view holds of one type, those of them it shows, and the value one holds in a field.
                let held = |whole: &Json, type_name: &str| -> Vec<Json> {
                    let records = whole.get("records").and_then(Json::as_array).unwrap().iter();
                    let of_type = records
                        .filter(|record| record.get("t").and_then(Json::as_str) == Some(type_name));
                    of_type.cloned().collect()
                };
                let shown = |whole: &Json, type_name: &str| -> Vec<Json> {
                    let visible = whole.get("visible").and_then(Json::as_array).unwrap();
                    let visible: BTreeSet<Canonical> = visible.iter().map(Canonical::new).collect();

                    let held = held(whole, type_name).into_iter();
                    held.filter(|record| visible.contains(&Canonical::new(&name(record)))).collect()
                };
                let value = |record: &Json, field: &str| -> Option<Json> {
                    record.get("f")?.get(field)?.as_array()?.first().cloned()
                };

                let of_scope = registry
                    .types()
                    .iter()
                    .filter(|type_decl| Some(type_decl.scope()) == registry.scope_kind(&scope));
                for type_decl in of_scope {
                    let type_name = type_decl.name();
                    let stored_shown = shown(&stored, type_name);

                    // The holders of every id a record the view holds names in a field that names records, shown or not, and of one that none names: those of them the view shows.
                    let naming = type_decl.fields().iter().filter(|field| field.names_records());
                    for via in naming {
                        for (kind, whole) in
                            [(ViewKind::Drawn, &drawn), (ViewKind::Stored, &stored)]
                        {
                            let shown = shown(whole, type_name);
                            let held = held(whole, type_name);
                            let named = held.iter().filter_map(|record| value(record, via.name()));
                            let named = named.filter(|named| RecordId::new(named).is_ok());
                            let mut targets: BTreeSet<Canonical> =
                                named.map(|named| Canonical::new(&named)).collect();
                            targets.insert(Canonical::new(&Json::String("no such record".into())));

                            for target in targets {
                                let holders = shown.iter().filter(|record| {
                                    let named = value(record, via.name());
                                    named.is_some_and(|named| Canonical::new(&named) == target)
                                });
                                let holders: Vec<Json> = holders.cloned().collect();
                                let names: Vec<Json> = holders.iter().map(name).collect();
                                let expected = ObjectBuilder::new()
                                    .json("records", Json::Array(holders.into()))
                                    .json("visible", Json::Array(names.into()));
                                let expected = Canonical::new(&expected.object());

                                let id = Json::parse(target.as_str().as_bytes()).unwrap();
                                let asked =
                                    StepCall::referring(&scope, kind, type_name, via.name(), &id);
                                let place = format!("{place} · {type_name}.{}", via.name());
                                assert_eq!(by_calls.query(&asked).unwrap(), expected, "{place}");
                                assert_eq!(
                                    through_the_door.query(&asked).unwrap(),
                                    expected,
                                    "{place}"
                                );
                                referring += 1;
                            }
                        }
                    }

                    // A capped type's room: the records of it that what is stored shows, beside its cap.
                    if let Some(cap) = type_decl.cap() {
                        let expected = format!(r#"{{"cap":{cap},"used":{}}}"#, stored_shown.len());
                        let asked = StepCall::room(&scope, type_name);
                        let place = format!("{place} · {type_name}");
                        assert_eq!(
                            by_calls.query(&asked).unwrap().as_str(),
                            expected,
                            "{place}"
                        );
                        assert_eq!(
                            through_the_door.query(&asked).unwrap().as_str(),
                            expected,
                            "{place}"
                        );
                        rooms += 1;
                    }

                    // The last member of each list the type's records make: by key, and equal keys by id.
                    let ordering = type_decl.fields().iter().filter(|field| field.orders_records());
                    for field in ordering {
                        let members = stored_shown.iter().filter_map(|record| {
                            let key = value(record, field.name())?;
                            let key = OrderKey::new(key.as_str()?).ok()?;
                            Some((key, Canonical::new(record.get("id")?)))
                        });
                        let expected = match members.max() {
                            Some((key, id)) => {
                                format!(r#"{{"id":{},"key":"{}"}}"#, id.as_str(), key.as_str())
                            }
                            None => "null".to_string(),
                        };

                        let asked = StepCall::last_place(&scope, type_name, field.name());
                        let place = format!("{place} · {type_name}.{}", field.name());
                        assert_eq!(
                            by_calls.query(&asked).unwrap().as_str(),
                            expected,
                            "{place}"
                        );
                        assert_eq!(
                            through_the_door.query(&asked).unwrap().as_str(),
                            expected,
                            "{place}"
                        );
                        lists += 1;

                        // Where a drop into that list puts a record: a new one at the top and below each member that is drawn or stored, and the first member below each other.
                        let members = |shown: &[Json]| -> Vec<ListMember> {
                            let members = shown.iter().filter_map(|record| {
                                let key = OrderKey::new(value(record, field.name())?.as_str()?);
                                let id = RecordId::new(record.get("id")?).ok()?;
                                Some(ListMember::new(id, key.ok()?))
                            });
                            members.collect()
                        };
                        let stored_list = StoredList::new(members(&stored_shown));
                        let drawn_list = DrawnList::new(members(&shown(&drawn, type_name)));
                        let new = RecordId::named("no such record");
                        let listed = stored_list.members().iter().chain(drawn_list.members());
                        let anchors: BTreeSet<RecordId> =
                            listed.map(|member| member.id().clone()).collect();
                        let dropped = [Some(&new), anchors.first()].into_iter().flatten();
                        for dropped in dropped {
                            let below = anchors.iter().filter(|anchor| *anchor != dropped);
                            for below in [None, Some(&new)].into_iter().chain(below.map(Some)) {
                                let key =
                                    OrderKey::dropped(&stored_list, &drawn_list, dropped, below);
                                let expected = match key {
                                    Ok(key) => format!(r#""{}""#, key.as_str()),
                                    Err(_) => "null".to_string(),
                                };

                                let field = field.name();
                                let asked = StepCall::anchor_place(
                                    &scope, type_name, field, dropped, below,
                                );
                                let read = by_calls.query(&asked).unwrap();
                                assert_eq!(read.as_str(), expected, "{place} · {below:?}");
                                let read = through_the_door.query(&asked).unwrap();
                                assert_eq!(read.as_str(), expected, "{place} · {below:?}");
                                places += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    assert_eq!((referring, rooms, lists, places), (3464, 1370, 1271, 3640));
}

// A run of the probe as a row confirms it, and a lap of a run.
fn run(id: &str) -> String {
    format!(
        r#"{{"t":"run","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
    )
}

fn lap(id: &str, run: &str) -> String {
    format!(
        r#"{{"t":"lap","id":"{id}","life":["alive","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"runId":["{run}","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
    )
}

// A reader over a key's candidates loads the rows its key finds and the rows of the records the queue draws, and no other row of its type: a run's laps are not read for another run's, a list's end not for its beginning, and a type's room for no row the queue does not name. The names the queue draws are read off its index, so their rows are asked before any entry is whole, in a view's three rounds. A parent's children are named by rows and entries first, so what is queued for each of them is a round more.
#[test]
fn a_reader_over_a_keys_candidates_loads_no_other_row_of_its_type() {
    let registry = load_probe_registry().unwrap();
    let placed = |id: &str, ord: &str| {
        card(id, "Big task").replace(
            r#""f":{"#,
            &format!(r#""f":{{"ord":["{ord}","1000:0:r_aaaaaaaaaaaa"],"#),
        )
    };
    let cards = (1..=9).map(|n| placed(&format!("card000{n}"), &format!("a{n}")));
    let laps = [
        lap("lap00001", "run00001"),
        lap("lap00002", "run00001"),
        lap("lap00003", "run00002"),
    ];
    let runs = [run("run00001"), run("run00002")];
    let rows: Vec<String> = cards.chain(laps).chain(runs).collect();
    // A ready entry that deletes the first run's first lap and creates a fourth lap under that run.
    let laps_changed = concat!(
        r#"{"localId":"g_second/0","gestureId":"g_second","lineage":"John Doe","scope":"self/probe","state":"ready","#,
        r#""commitOrder":2,"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa","#,
        r#""intent":{"scope":"self/probe","gestureId":"g_second","d":["#,
        r#"{"t":"lap","id":"lap00001","life":["dead","5000:0:r_aaaaaaaaaaaa"]},"#,
        r#"{"t":"lap","id":"lap00004","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],"#,
        r#""f":{"runId":["run00001","5000:0:r_aaaaaaaaaaaa"]}}]}}"#,
    );
    let parts = format!(
        r#"{},"outbox":[{},{laps_changed}]"#,
        confirmed(&registry, "self/probe", &rows),
        held_create("g_first", "card0010"),
    );
    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();
    let scope = ScopeRef::new("self/probe").unwrap();

    let read = |call: &StepCall| {
        let given = Given::new(None, None, None, None);
        let query = Query::decode(replica.registry(), call.name(), call.args(), given).unwrap();
        rounds(&replica, &host, &query)
    };
    let candidates = |rows: &str| {
        [
            vec!["a range of ReplicaMeta".to_string()],
            vec![
                "a search of OutboxEntry".to_string(),
                "1 by key of CursorRec".to_string(),
            ],
            vec![rows.to_string()],
        ]
    };

    // Nine cards are confirmed and a held entry creates a tenth, which what is stored leaves out: the cursor counts the nine, and the tenth's row is asked with the entry's other half.
    let (lacked, room) = read(&StepCall::room(&scope, "card"));
    assert_eq!(
        lacked,
        candidates("2 by key of ConfirmedRow and OutboxEntry")
    );
    assert_eq!(room.as_str(), r#"{"cap":3,"used":9}"#);

    // The list's last four places and no other card's row.
    let (lacked, last) = read(&StepCall::last_place(&scope, "card", "ord"));
    assert_eq!(lacked[..2], candidates("")[..2]);
    assert_eq!(
        lacked[2],
        [
            "a search of ConfirmedRow",
            "2 by key of ConfirmedRow and OutboxEntry"
        ]
    );
    assert_eq!(last.as_str(), r#"{"id":"card0009","key":"a9"}"#);

    // The first run's laps: the rows that name the run and the entry that does, then whatever is queued for each of those laps, by their names, and the row of the one no row named. The other run's lap is not loaded, nor the entry that creates a card. The lap the entry deletes is no longer one of them, and the lap it creates is.
    let first_run = Json::String("run00001".into());
    let laps = StepCall::referring(&scope, ViewKind::Stored, "lap", "runId", &first_run);
    let (lacked, laps) = read(&laps);
    assert_eq!(
        lacked,
        [
            vec!["a range of ReplicaMeta"],
            vec![
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "1 by key of CursorRec",
            ],
            vec!["a search of ConfirmedRow", "1 by key of OutboxEntry"],
            vec![
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "a search of OutboxEntry",
                "1 by key of ConfirmedRow",
            ],
        ]
    );
    let laps = Json::parse(laps.as_str().as_bytes()).unwrap();
    assert_eq!(
        Canonical::new(laps.get("visible").unwrap()).as_str(),
        r#"[["lap","lap00002"],["lap","lap00004"]]"#
    );
    let held: Vec<&str> = laps
        .get("records")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .map(|lap| lap.get("id").and_then(Json::as_str).unwrap())
        .collect();
    assert_eq!(held, ["lap00002", "lap00004"]);

    // The other run's one lap, which nothing queued touches.
    let second_run = Json::String("run00002".into());
    let laps = StepCall::referring(&scope, ViewKind::Drawn, "lap", "runId", &second_run);
    let (_, laps) = read(&laps);
    let laps = Json::parse(laps.as_str().as_bytes()).unwrap();
    assert_eq!(
        Canonical::new(laps.get("visible").unwrap()).as_str(),
        r#"[["lap","lap00003"]]"#
    );
}

// The end of a list is where what is stored puts it, whatever the rows say: a queued move below the last member is the last, a queued delete of the last gives the place to the one before it, and a held entry changes nothing. Where the queue took every row a short range met from the end, a longer one is asked.
#[test]
fn a_lists_last_member_follows_what_is_queued_and_asks_a_longer_range_where_the_end_was_taken() {
    let registry = load_probe_registry().unwrap();
    let placed = |id: &str, ord: &str| {
        card(id, "Big task").replace(
            r#""f":{"#,
            &format!(r#""f":{{"ord":["{ord}","1000:0:r_aaaaaaaaaaaa"],"#),
        )
    };
    let nine: Vec<String> =
        (1..=9).map(|n| placed(&format!("card000{n}"), &format!("a{n}"))).collect();
    // A ready entry that writes cards: each a delta of the probe.
    let ready = |gesture: &str, order: u64, deltas: &[String]| {
        format!(
            r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"John Doe","scope":"self/probe","state":"ready",
                "commitOrder":{order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"{gesture}","d":[{}]}}}}"#,
            deltas.join(",")
        )
    };
    let moved = |id: &str, ord: &str| {
        format!(r#"{{"t":"card","id":"{id}","f":{{"ord":["{ord}","5000:0:r_aaaaaaaaaaaa"]}}}}"#)
    };
    let deleted =
        |id: &str| format!(r#"{{"t":"card","id":"{id}","life":["dead","5000:0:r_aaaaaaaaaaaa"]}}"#);

    let asked = |rows: &[String], outbox: &[String]| {
        let parts = format!(
            r#"{},"outbox":[{}]"#,
            confirmed(&registry, "self/probe", rows),
            outbox.join(",")
        );
        let replica = Replica::new(load_probe_registry().unwrap());
        let mut host = MemoryHost::new(&replica);
        host.request(&StepCall::seed_device(&device(&parts))).unwrap();

        let scope = ScopeRef::new("self/probe").unwrap();
        let call = StepCall::last_place(&scope, "card", "ord");
        let given = Given::new(None, None, None, None);
        let query = Query::decode(replica.registry(), call.name(), call.args(), given).unwrap();
        let (lacked, last) = rounds(&replica, &host, &query);
        (lacked.len(), last.into_string())
    };

    assert_eq!(
        asked(&nine, &[]),
        (3, r#"{"id":"card0009","key":"a9"}"#.to_string())
    );
    // The first card moved below the last.
    let below_the_last = [ready("g_first", 1, &[moved("card0001", "aA")])];
    assert_eq!(
        asked(&nine, &below_the_last),
        (3, r#"{"id":"card0001","key":"aA"}"#.to_string())
    );
    // The last card deleted, and held: what is stored still shows it.
    let last_deleted = [ready("g_first", 1, &[deleted("card0009")])];
    assert_eq!(
        asked(&nine, &last_deleted),
        (3, r#"{"id":"card0008","key":"a8"}"#.to_string())
    );
    let held = [ready("g_first", 1, &[deleted("card0009")]).replace("ready", "held")];
    assert_eq!(
        asked(&nine, &held),
        (3, r#"{"id":"card0009","key":"a9"}"#.to_string())
    );

    // The last three deleted: the range's own fourth row is the last, and nothing it left out stands behind that one.
    let last_three = ["card0007", "card0008", "card0009"].map(deleted);
    let end_shortened = [ready("g_first", 1, &last_three)];
    assert_eq!(
        asked(&nine, &end_shortened),
        (3, r#"{"id":"card0006","key":"a6"}"#.to_string())
    );

    // The last four cards deleted: the first range tells nothing below its fourth row, so a longer one is asked, once.
    let last_four = ["card0006", "card0007", "card0008", "card0009"].map(deleted);
    let end_taken = [ready("g_first", 1, &last_four)];
    assert_eq!(
        asked(&nine, &end_taken),
        (4, r#"{"id":"card0005","key":"a5"}"#.to_string())
    );
    // The last four moved to the top: each is found, before the range's fourth row, and none is the last.
    let to_the_top = ["card0006", "card0007", "card0008", "card0009"].map(|id| moved(id, "a0V"));
    let end_moved = [ready("g_first", 1, &to_the_top)];
    assert_eq!(
        asked(&nine, &end_moved),
        (4, r#"{"id":"card0005","key":"a5"}"#.to_string())
    );

    // Twenty cards whose last seventeen are deleted: the range is lengthened until it reaches past them.
    let twenty: Vec<String> =
        (10..30).map(|n| placed(&format!("card00{n}"), &format!("b{n}"))).collect();
    let last_seventeen: Vec<String> = (13..30).map(|n| deleted(&format!("card00{n}"))).collect();
    let far_end_taken = [ready("g_first", 1, &last_seventeen)];
    assert_eq!(
        asked(&twenty, &far_end_taken),
        (5, r#"{"id":"card0012","key":"b12"}"#.to_string())
    );

    // Six cards at one place behind a first: the range's fourth row is known by its id among them, so the last of them needs no longer range.
    let level: Vec<String> =
        (1..=7).map(|n| placed(&format!("card000{n}"), if n > 1 { "a9" } else { "a1" })).collect();
    assert_eq!(
        asked(&level, &[]),
        (3, r#"{"id":"card0007","key":"a9"}"#.to_string())
    );
    // The last four of them moved to the top and the first card moved to their place: the third card stands there behind it, and only a longer range tells.
    let mut moves =
        ["card0004", "card0005", "card0006", "card0007"].map(|id| moved(id, "a0V")).to_vec();
    moves.push(moved("card0001", "a9"));
    let level_end_moved = [ready("g_first", 1, &moves)];
    assert_eq!(
        asked(&level, &level_end_moved),
        (4, r#"{"id":"card0003","key":"a9"}"#.to_string())
    );
}

// A roadmap keeps its dead kinds, and each of its trees has kinds of its own. A dead kind the queue touches was counted by no cursor, so it takes nothing off the count; a pull that is still arriving is counted in rows nothing shows yet; and a kind queued in another tree is no candidate, so no row is asked for it.
#[test]
fn a_types_room_counts_no_dead_row_no_arriving_one_and_none_of_another_scope() {
    let roadmap = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../api-contract/roadmap/sync/roadmap.registry.json");
    let registry = load_registry(&roadmap).unwrap();
    let tree = "tree/t_0000000000000001";
    let kind = |id: &str, life: &str| {
        format!(
            r#"{{"t":"kind","id":"{id}","life":["{life}","1000:0:r_aaaaaaaaaaaa"],"born":"1000:0:r_aaaaaaaaaaaa","f":{{"label":["Big task","1000:0:r_aaaaaaaaaaaa"]}},"seq":1,"rc":1000,"ru":1000}}"#
        )
    };
    let relabelled = |order: u64, scope: &str, id: &str| {
        format!(
            r#"{{"localId":"g_{order}/0","gestureId":"g_{order}","lineage":"John Doe","scope":"{scope}","state":"ready",
                "commitOrder":{order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"{scope}","gestureId":"g_{order}",
                           "d":[{{"t":"kind","id":"{id}","f":{{"label":["Small task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };

    let rows = [
        kind("alpha", "alive"),
        kind("beta", "alive"),
        kind("gamma", "dead"),
    ];
    let arriving = [kind("alpha", "alive")];
    let arriving_digest = confirmed(&registry, tree, &arriving);
    let arriving_digest = arriving_digest.split(r#""digest":""#).nth(1).unwrap();
    let arriving_digest = arriving_digest.split('"').next().unwrap();
    let parts = format!(
        r#"{},"staging":{{"{tree}":{{"digest":"{arriving_digest}","rows":[{}]}}}},"outbox":[{},{}]"#,
        confirmed(&registry, tree, &rows),
        arriving.join(","),
        relabelled(1, tree, "gamma"),
        relabelled(2, "tree/t_0000000000000002", "delta"),
    );
    let replica = Replica::new(registry);
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&parts))).unwrap();

    let call = StepCall::room(&ScopeRef::new(tree).unwrap(), "kind");
    let given = Given::new(None, None, None, None);
    let query = Query::decode(replica.registry(), call.name(), call.args(), given).unwrap();
    let (lacked, room) = rounds(&replica, &host, &query);

    // The dead kind's row and the other half of each entry; no row of the other tree's.
    assert_eq!(lacked[2], ["3 by key of ConfirmedRow and OutboxEntry"]);
    assert_eq!(room.as_str(), r#"{"cap":6,"used":2}"#);
}

// The holders of a reference are read in the view that was asked for, a parent's children by their key and any other reference's by the type's rows: what a held entry writes is drawn, and is not yet stored.
#[test]
fn the_holders_of_a_reference_are_those_of_the_view_that_is_asked() {
    let held = |order: u64, scope: &str, delta: &str| {
        format!(
            r#"{{"localId":"g_{order}/0","gestureId":"g_{order}","lineage":"John Doe","scope":"{scope}","state":"held",
                "commitOrder":{order},"releaseAt":9000,"stamp":"5000:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"{scope}","gestureId":"g_{order}","d":[{delta}]}}}}"#
        )
    };
    let lap = r#"{"t":"lap","id":"lap00001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],"f":{"runId":["run00001","5000:0:r_aaaaaaaaaaaa"]}}"#;
    let mark = r#"{"t":"mark","id":"oak","f":{"done":[true,"5000:0:r_aaaaaaaaaaaa"],"opens":["b_00000002","5000:0:r_aaaaaaaaaaaa"]}}"#;
    let outbox = format!(
        r#","outbox":[{},{}]"#,
        held(1, "self/probe", lap),
        held(2, "self/overlay/b_00000001", mark),
    );
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    host.request(&StepCall::seed_device(&device(&outbox))).unwrap();

    let shown = |scope: &str, type_name: &str, via: &str, id: &str| {
        let scope = ScopeRef::new(scope).unwrap();
        let id = Json::String(id.into());
        [ViewKind::Drawn, ViewKind::Stored].map(|kind| {
            let holders = host.query(&StepCall::referring(&scope, kind, type_name, via, &id));
            let holders = Json::parse(holders.unwrap().as_str().as_bytes()).unwrap();
            Canonical::new(holders.get("visible").unwrap()).into_string()
        })
    };
    let laps = shown("self/probe", "lap", "runId", "run00001");
    let marks = shown("self/overlay/b_00000001", "mark", "opens", "b_00000002");

    assert_eq!(laps, [r#"[["lap","lap00001"]]"#, "[]"]);
    assert_eq!(marks, [r#"[["mark","oak"]]"#, "[]"]);
}

// A `ref` says what a field's ids name, so on a kind that holds no ids it names nothing: no reader is made that would find nothing for ever.
#[test]
fn a_text_that_declares_a_ref_is_no_field_to_find_records_by() {
    let registry = concat!(
        r#"{"registry":"small","version":1,"minVersion":1,"products":{"small":{"surfaces":["web"]}},"commands":[],"#,
        r#""types":[{"type":"note","scope":"product:small","identity":"keyed","idPattern":"^k[0-9]$","life":true,"#,
        r#""deadRows":"keep","origins":["replica"],"#,
        r#""fields":{"memo":{"kind":"text","writer":"client","unit":"chars","max":100,"ref":"note"}}}]}"#,
    );
    let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
    let scope = ScopeRef::new("self/small").unwrap();

    let notes = ScopeType::new(&registry, scope, "note").unwrap();
    let by_memo = ReferringQuery::new(notes, "memo", RecordId::named("k1"), ViewKind::Drawn);
    let names_no_record = FrameFault::shape("args.via", "a field of its type that names a record");
    assert_eq!(by_memo.err(), Some(names_no_record));
}

// A scope's own record in the raw device tells its checkpoint, and with what the replica follows whether its first pull is complete.
#[test]
fn over_every_corpus_device_what_a_scope_received_is_what_its_cursor_and_the_scopes_followed_say() {
    let mut told: BTreeMap<(bool, bool), usize> = BTreeMap::new();
    let mut undecoded = 0;
    let tab = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();
            let active = active_replica(device.device());
            let Ok(followed) = by_calls.query(&StepCall::subscriptions().with_tab(tab)) else {
                continue;
            };
            let followed = Json::parse(followed.as_str().as_bytes()).unwrap();
            let followed = followed.as_array().unwrap();

            for scope in device.named_scopes() {
                let scope_text = scope.to_string();
                let of_scope = |part: &str| active?.get(part)?.get(&scope_text);
                let epoch = active.and_then(|replica| replica.get("meta")?.get("serverEpoch"));
                let epoch = epoch.cloned().unwrap_or(Json::Null);

                let record = of_scope("cursors");
                let said = |member: &str| record.and_then(|record| record.get(member)).cloned();
                let cursor =
                    said("cursor").and_then(|cursor| Cursor::decode(cursor.as_str()?).ok());
                let clean = cursor.filter(|cursor| {
                    cursor.mode() == CursorMode::Live
                        && cursor.key().is_none()
                        && epoch.as_str() == Some(cursor.epoch())
                        && ["behind", "digestStop", "mismatchReset"].map(said) == [None, None, None]
                        && of_scope("staging").is_none()
                });
                let clean_seq =
                    clean.map_or("null".to_string(), |cursor| cursor.seq().get().to_string());

                let is_followed = followed.contains(&Json::String(scope_text.as_str().into()));
                let is_complete = !is_followed || said("booted") == Some(Json::Bool(true));
                let expected = format!(
                    r#"{{"checkpoint":{{"cleanSeq":{clean_seq},"epoch":{}}},"firstPullComplete":{is_complete},"pulledSinceStart":false}}"#,
                    Canonical::new(&epoch).as_str()
                );

                let asked = StepCall::pulled(&scope, tab);
                let place = format!("{} · {scope}", device.place());
                let read = by_calls.query(&asked);
                // A cursor's record that does not decode is told, and no scope is passed for one never pulled.
                if let Err(HostError::Forgets(unread)) = &read {
                    assert!(
                        unread.as_str().ends_with(r#""tables":["CursorRec"]}"#),
                        "{place}"
                    );
                    undecoded += 1;
                    continue;
                }
                assert_eq!(read.unwrap().as_str(), expected, "{place}");
                let read = through_the_door.query(&asked).unwrap();
                assert_eq!(read.as_str(), expected, "{place}");
                *told.entry((is_complete, clean_seq != "null")).or_default() += 1;
            }
        }
    }

    // No device of the corpora is whole through a seq before its first pull ended.
    let expected = [
        ((false, false), 153),
        ((true, false), 171),
        ((true, true), 1410),
    ];
    assert_eq!((told, undecoded), (BTreeMap::from(expected), 1));
}

// What no device of the corpora holds: a boot's cursor with nothing staged, a page cut in the midst of a seq and a cursor of the epoch before, none of which is whole through its seq, beside one that is. And a store of no replica, which follows nothing.
#[test]
fn a_scope_has_a_checkpoint_only_at_the_end_of_a_live_seq_of_the_servers_epoch() {
    let tab = EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let pulled = |host: &MemoryHost<'_>, scope: &str| {
        let scope = ScopeRef::new(scope).unwrap();
        host.query(&StepCall::pulled(&scope, tab)).unwrap().into_string()
    };

    let mut host = MemoryHost::new(&replica);
    let cursors = device(
        r#","cursors":{
            "self/probe":{"cursor":"eyJhIjoyLCJlIjoiZXAtMSIsIm0iOiJib290IiwicyI6Mn0","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true},
            "tree/b_00000001":{"cursor":"eyJlIjoiZXAtMSIsImsiOlsidGFnIiwib2FrIl0sIm0iOiJsaXZlIiwicyI6Mn0","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true},
            "tree/b_00000002":{"cursor":"eyJlIjoiZXAtMCIsIm0iOiJsaXZlIiwicyI6Mn0","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true},
            "tree/b_00000003":{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true}}"#,
    );
    host.request(&StepCall::seed_device(&cursors)).unwrap();
    let scopes = [
        "self/probe",
        "tree/b_00000001",
        "tree/b_00000002",
        "tree/b_00000003",
    ];
    let received = scopes.map(|scope| pulled(&host, scope));
    let of_no_replica = pulled(&MemoryHost::new(&replica), "self/probe");

    let clean_through = |seq: &str| {
        format!(
            r#"{{"checkpoint":{{"cleanSeq":{seq},"epoch":"ep-1"}},"firstPullComplete":true,"pulledSinceStart":false}}"#
        )
    };
    let [behind, clean] = ["null", "2"].map(clean_through);
    assert_eq!(
        received,
        [&behind, &behind, &behind, &clean].map(String::clone)
    );
    assert_eq!(
        of_no_replica,
        r#"{"checkpoint":{"cleanSeq":null,"epoch":null},"firstPullComplete":true,"pulledSinceStart":false}"#
    );
}
