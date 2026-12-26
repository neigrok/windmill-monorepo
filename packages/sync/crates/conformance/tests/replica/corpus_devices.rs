use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use sync_conformance::corpus::Corpus;
use sync_conformance::probe::{CONTRACT, load_registry};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_replica::door::Door;
use sync_replica::model::cancellation_receipt::CancellationReceipt;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::CursorRec;
use sync_replica::model::device::Device;
use sync_replica::model::inverse_request::InverseRequest;
use sync_replica::model::outbox_entry::{LocalId, OutboxEntry};
use sync_replica::model::replica_tables::ReplicaTables;
use sync_replica::model::reversible_act::ReversibleAct;
use sync_replica::model::scope_records::{KnownScope, SpentId};
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, Key, RowSet};

// One device a corpus vector starts from or expects, named by where it stands.
pub struct CorpusDevice {
    place: String,
    device: Json,
    // A device a vector starts from was written by hand, in no order; one it expects stands as the README orders it.
    starts: bool,
}

impl CorpusDevice {
    pub fn place(&self) -> &str {
        &self.place
    }

    // The device as its vector gives it.
    pub fn device(&self) -> &Json {
        &self.device
    }

    // The device as it reads back where no state names an active replica: the corpus's form without its `active`.
    pub fn naming_none(&self) -> Canonical {
        let stated = Json::parse(self.canonical().as_str().as_bytes()).unwrap();
        let members = stated.as_object().unwrap().members().iter().cloned();
        let naming_none = members.filter(|(name, _)| &**name != "active").collect();
        Canonical::new(&Json::Object(Object::new(naming_none)))
    }

    // The device as the corpus's README orders and trims it: replicas by id, records by type and id, Undo records by theirs, no empty part.
    pub fn canonical(&self) -> Canonical {
        let object = |members: BTreeMap<Box<str>, Json>| Json::Object(Object::new(members));
        let members = |part: &Json| -> BTreeMap<Box<str>, Json> {
            part.as_object().unwrap().members().iter().cloned().collect()
        };
        let holds_something = |part: &Json| match part {
            Json::Object(object) => !object.members().is_empty(),
            Json::Array(items) => !items.is_empty(),
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => true,
        };
        let ordered = |records: &Json| {
            let mut records = records.as_array().unwrap().to_vec();
            if self.starts {
                let type_name =
                    |record: &Json| record.get("t").and_then(Json::as_str).map(String::from);
                records.sort_by_key(|record| {
                    (type_name(record), record.get("id").map(Canonical::new))
                });
            }
            Json::Array(records.into())
        };

        let mut replicas = Vec::new();
        for replica in self.device.get("replicas").and_then(Json::as_array).unwrap() {
            let mut parts = members(replica);

            for by_scope in ["confirmed", "spentIds"] {
                let Some(scopes) = parts.get(by_scope) else {
                    continue;
                };
                let mut scopes = members(scopes);
                scopes.values_mut().for_each(|records| *records = ordered(records));
                scopes.retain(|_, records| holds_something(records));
                parts.insert(by_scope.into(), object(scopes));
            }

            if let Some(staging) = parts.get("staging") {
                let mut sets = members(staging);
                for set in sets.values_mut() {
                    let mut staged = members(set);
                    let rows = ordered(&staged["rows"]);
                    staged.insert("rows".into(), rows);
                    *set = object(staged);
                }
                parts.insert("staging".into(), object(sets));
            }

            let undo_tables = [
                ("journal", "actId"),
                ("inverses", "requestId"),
                ("cancellations", "inverseActId"),
            ];
            for (table, id) in undo_tables {
                let Some(records) = parts.get(table).filter(|_| self.starts) else {
                    continue;
                };
                let mut records = records.as_array().unwrap().to_vec();
                records
                    .sort_by_key(|record| record.get(id).and_then(Json::as_str).map(String::from));
                parts.insert(table.into(), Json::Array(records.into()));
            }

            parts.retain(|_, part| holds_something(part));
            replicas.push(object(parts));
        }
        if self.starts {
            let id = |replica: &Json| {
                let id = replica.get("meta").and_then(|meta| meta.get("replica"));
                id.and_then(Json::as_str).map(String::from)
            };
            replicas.sort_by_key(id);
        }

        let mut device = members(&self.device);
        device.retain(|_, part| holds_something(part));
        device.insert("replicas".into(), Json::Array(replicas.into()));
        Canonical::new(&object(device))
    }

    // Each replica of the raw device under the handle a seeded store keeps it by, in the order of their ids.
    pub fn replicas(&self) -> Vec<(Handle, &Json)> {
        let replicas = self.device.get("replicas").and_then(Json::as_array).unwrap();
        let mut replicas: Vec<(&str, &Json)> = replicas
            .iter()
            .map(|replica| {
                (
                    replica.get("meta").unwrap().get("replica").unwrap().as_str().unwrap(),
                    replica,
                )
            })
            .collect();
        replicas.sort_by_key(|(id, _)| *id);

        let handle = |id: &str| Handle::new(&ReplicaId::new(id).unwrap());
        replicas.into_iter().map(|(id, replica)| (handle(id), replica)).collect()
    }

    // The keys of the bodies a seeded store keeps as the device gives them, their types reading none of them.
    pub fn unread(&self, registry: &Registry) -> BTreeSet<Key> {
        let device = Device::decode(&self.device, registry).unwrap();
        let unread = device.replicas().iter().flat_map(ReplicaTables::unread);
        unread.map(|kept| kept.key().clone()).collect()
    }

    // Each replica as `replicas` gives it, less the records a seeded store keeps unread: a walk of search keys passes over those.
    pub fn read_replicas(&self, registry: &Registry) -> Vec<(Handle, Json)> {
        let unread = self.unread(registry);
        let object = |members: BTreeMap<Box<str>, Json>| Json::Object(Object::new(members));
        let members = |part: &Json| -> BTreeMap<Box<str>, Json> {
            part.as_object().unwrap().members().iter().cloned().collect()
        };
        let text = |record: &Json, member: &str| -> String {
            record.get(member).and_then(Json::as_str).unwrap().to_string()
        };
        let read = |records: &Json, key: &dyn Fn(&Json) -> Key| {
            let records = records.as_array().unwrap().iter();
            let read = records.filter(|record| !unread.contains(&key(record)));
            Json::Array(read.cloned().collect())
        };

        let replicas = self.replicas().into_iter().map(|(handle, replica)| {
            let mut parts = members(replica);
            let scope = |scope: &str| ScopeRef::new(scope).unwrap();
            let id = |record: &Json| RecordId::new(record.get("id").unwrap()).unwrap();
            let gesture = |record: &Json, member: &str| GestureId::new(&text(record, member));

            // A scope's rows, staged or not, and its spent ids are told apart by their type and id.
            let rows = |scope_text: &str, generation: u64, rows: &Json| {
                let row_set = RowSet::new(handle.clone(), scope(scope_text), generation);
                read(rows, &|row| {
                    ConfirmedRow::key(&row_set, &text(row, "t"), &id(row))
                })
            };
            if let Some(confirmed) = parts.get("confirmed") {
                let mut scopes = members(confirmed);
                scopes.iter_mut().for_each(|(scope, set)| *set = rows(scope, 0, set));
                parts.insert("confirmed".into(), object(scopes));
            }
            if let Some(staging) = parts.get("staging") {
                let mut scopes = members(staging);
                for (scope, set) in &mut scopes {
                    let mut staged = members(set);
                    let read = rows(scope, 1, &staged["rows"]);
                    staged.insert("rows".into(), read);
                    *set = object(staged);
                }
                parts.insert("staging".into(), object(scopes));
            }
            if let Some(spent) = parts.get("spentIds") {
                let mut scopes = members(spent);
                for (scope_text, ids) in &mut scopes {
                    *ids = read(ids, &|spent| {
                        SpentId::key(&handle, &scope(scope_text), &text(spent, "t"), &id(spent))
                    });
                }
                parts.insert("spentIds".into(), object(scopes));
            }

            // A cursor's record and a known scope stand alone under their scope.
            if let Some(cursors) = parts.get("cursors") {
                let mut scopes = members(cursors);
                scopes.retain(|name, _| !unread.contains(&CursorRec::key(&handle, &scope(name))));
                parts.insert("cursors".into(), object(scopes));
            }
            if let Some(known) = parts.get("known") {
                let mut scopes = members(known);
                scopes.retain(|name, _| !unread.contains(&KnownScope::key(&handle, &scope(name))));
                parts.insert("known".into(), object(scopes));
            }

            // An entry and an Undo record are told apart by the id their gesture gave them.
            if let Some(outbox) = parts.get("outbox") {
                let entries = read(outbox, &|entry| {
                    let local_id = LocalId::parse(&text(entry, "localId")).unwrap();
                    let [_, writing] = OutboxEntry::keys(&handle, &local_id);
                    writing
                });
                parts.insert("outbox".into(), entries);
            }
            if let Some(journal) = parts.get("journal") {
                let acts = read(journal, &|act| {
                    ReversibleAct::key(&handle, &gesture(act, "actId"))
                });
                parts.insert("journal".into(), acts);
            }
            if let Some(inverses) = parts.get("inverses") {
                let requests = read(inverses, &|request| {
                    InverseRequest::key(&handle, &gesture(request, "requestId"))
                });
                parts.insert("inverses".into(), requests);
            }
            if let Some(cancellations) = parts.get("cancellations") {
                let receipts = read(cancellations, &|receipt| {
                    CancellationReceipt::key(&handle, &gesture(receipt, "inverseActId"))
                });
                parts.insert("cancellations".into(), receipts);
            }

            (handle, object(parts))
        });
        replicas.collect()
    }

    // Every scope a replica of the device pulled, confirmed a row of, or queued a write or a projection for, by its name.
    pub fn named_scopes(&self) -> Vec<ScopeRef> {
        let mut scopes: BTreeSet<&str> = BTreeSet::new();
        for (_, replica) in self.replicas() {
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

        // A name that is no scope is one no view is asked of.
        scopes.into_iter().filter_map(|scope| ScopeRef::new(scope).ok()).collect()
    }

    // A host whose store holds the device, seeded as a vector's input is: through `decide`.
    pub fn seeded<'r>(&self, replica: &'r Replica) -> MemoryHost<'r> {
        let device = Device::decode(&self.device, replica.registry()).unwrap();

        let mut host = MemoryHost::new(replica);
        host.seed(device).unwrap();
        host
    }
}

// Every device of one corpus, with the replica its vectors run under and the door to a replica of the same registry.
pub struct CorpusDevices {
    replica: Replica,
    door: Door,
    devices: Vec<CorpusDevice>,
}

impl CorpusDevices {
    // The library's corpus and each product's, which a product's registry reads.
    pub fn all() -> Vec<Self> {
        let corpora = [
            ("sync", "probe"),
            ("roadmap/sync", "roadmap"),
            ("journal/sync", "journal"),
        ];

        let devices = corpora.map(|(folder, registry)| {
            let root = Path::new(CONTRACT).join(folder);
            let registry_file = root.join(format!("{registry}.registry.json"));
            let registry = load_registry(&registry_file).unwrap();
            let door = Door::new(&fs::read(&registry_file).unwrap()).unwrap();
            let corpus = Corpus::new(root.join("corpus"));

            let mut devices = Vec::new();
            for path in corpus.files().unwrap() {
                let file = corpus.read(&path).unwrap();
                // A file of constants or a transcript holds no vector, and so no device.
                let Ok(vectors) = file.vectors() else {
                    continue;
                };

                for vector in vectors {
                    for (side, part) in [("input", vector.input()), ("expect", vector.expect())] {
                        let Some(device) =
                            part.get("device").filter(|device| device.get("replicas").is_some())
                        else {
                            continue;
                        };
                        let name = vector.name().as_str();
                        let place = format!("{folder}/{} · {name} · {side}", path.as_str());
                        let device = device.clone();
                        let starts = side == "input";
                        devices.push(CorpusDevice {
                            place,
                            device,
                            starts,
                        });
                    }
                }
            }

            let replica = Replica::new(registry);
            Self {
                replica,
                door,
                devices,
            }
        });
        devices.into()
    }

    pub fn replica(&self) -> &Replica {
        &self.replica
    }

    pub fn door(&self) -> &Door {
        &self.door
    }

    pub fn registry(&self) -> &Registry {
        self.replica.registry()
    }

    pub fn devices(&self) -> &[CorpusDevice] {
        &self.devices
    }
}
