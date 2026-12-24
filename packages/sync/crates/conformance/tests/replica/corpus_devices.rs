use std::collections::BTreeMap;
use std::path::Path;

use sync_conformance::corpus::Corpus;
use sync_conformance::probe::{CONTRACT, load_registry};
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_replica::errors::DeviceError;
use sync_replica::model::device::Device;
use sync_replica::store::batch::Batch;
use sync_replica::store::key::Handle;
use sync_replica::store::slice::Slice;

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

    // The device as the corpus's README orders and trims it: replicas by id, records by type and id, no empty part.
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

    // A memory store seeded with the device through its entities and one batch.
    pub fn seeded(&self, registry: &Registry) -> Result<MemoryStore, DeviceError> {
        let device = Device::decode(&self.device, registry)?;
        let mut batch = Batch::new();
        device.seed(&mut batch);

        let mut store = MemoryStore::new();
        store.apply(&batch.into_writes(&Slice::default()));
        Ok(store)
    }
}

// Every device of one corpus, with the registry its vectors run under.
pub struct CorpusDevices {
    registry: Registry,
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
            let registry = load_registry(&root.join(format!("{registry}.registry.json"))).unwrap();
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

            Self { registry, devices }
        });
        devices.into()
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn devices(&self) -> &[CorpusDevice] {
        &self.devices
    }
}
