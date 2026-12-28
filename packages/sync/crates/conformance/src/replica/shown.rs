use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use sync_core::id::ScopeRef;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};

// One thing the active replica shows whoever observes it: a record a scope draws, a device row, an entry of the queue, or a notice.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    // A record by its scope, its type and the canonical text of its id.
    Record {
        scope: String,
        type_name: String,
        id: String,
    },
    Row {
        product: String,
        key: String,
    },
    Entry {
        local_id: String,
    },
    Notice {
        scope: String,
        id: String,
    },
    // Which replica is the active one, by the id it has now.
    ActiveReplica {
        replica: String,
    },
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Record {
                scope,
                type_name,
                id,
            } => write!(formatter, "the record {type_name} {id} drawn in {scope}"),
            Self::Row { product, key } => write!(formatter, "the device row {key} of {product}"),
            Self::Entry { local_id } => write!(formatter, "the entry {local_id}"),
            Self::Notice { scope, id } => write!(formatter, "the notice {id} of {scope}"),
            Self::ActiveReplica { replica } => write!(formatter, "the active replica {replica}"),
        }
    }
}

// What the active replica shows whoever observes it, as the queries answer it: each scope's drawn records, its device rows, its queue and its notices. The runner reads it before and after a step, and holds the step's change to what moved between the two.
#[derive(Debug)]
pub struct Shown {
    // The active replica's id and the handle it was made under; null in a store that names none.
    replica: Json,
    handle: Json,
    places: BTreeMap<Place, Json>,
}

impl Shown {
    // The active replica of a device in the corpus's form; none of a device that names none.
    pub fn active_replica(device: &Json) -> Option<&Json> {
        let active = device.get("active").filter(|active| **active != Json::Null)?;
        let replicas = device.get("replicas").and_then(Json::as_array)?;

        replicas.iter().find(|replica| {
            replica.get("meta").and_then(|meta| meta.get("replica")) == Some(active)
        })
    }

    // The scopes the active replica of a device may draw a record in: those it holds rows or a cursor of, and those its queue writes or predicts in.
    pub fn scopes(device: &Json) -> Vec<ScopeRef> {
        let Some(replica) = Self::active_replica(device) else {
            return Vec::new();
        };
        let keys = |member: &str| {
            let members = replica.get(member).and_then(Json::as_object).map(Object::members);
            members.unwrap_or_default().iter().map(|(scope, _)| &**scope)
        };
        let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
        let written = outbox.iter().filter_map(|entry| entry.get("scope"));
        let predictions = outbox.iter().filter_map(|entry| entry.get("predictions"));
        let predicted = predictions.filter_map(Json::as_array).flatten();
        let predicted = predicted.filter_map(|prediction| prediction.get("scope"));

        let scopes = keys("confirmed")
            .chain(keys("cursors"))
            .chain(written.chain(predicted).filter_map(Json::as_str));
        let scopes: BTreeSet<&str> = scopes.collect();
        scopes.into_iter().filter_map(|scope| ScopeRef::new(scope).ok()).collect()
    }

    // What a device's active replica shows, from the device, the replica's binding and the drawn view of each of its scopes, each as its query answered.
    pub fn new(device: &Json, binding: &Json, views: &[(ScopeRef, Json)]) -> Self {
        let mut places = BTreeMap::new();
        let text = |value: &Json, member: &str| {
            value.get(member).and_then(Json::as_str).unwrap_or_default().to_owned()
        };

        // A record is shown as its view answers it, and with whether the view shows it at all.
        for (scope, view) in views {
            let visible = view.get("visible").and_then(Json::as_array).unwrap_or_default();
            let records = view.get("records").and_then(Json::as_array).unwrap_or_default();
            for record in records {
                let id = record.get("id").cloned().unwrap_or(Json::Null);
                let name = Json::Array(Box::new([
                    Json::String(text(record, "t").into()),
                    id.clone(),
                ]));
                let place = Place::Record {
                    scope: scope.to_string(),
                    type_name: text(record, "t"),
                    id: Canonical::new(&id).into_string(),
                };
                let shown = [record.clone(), Json::Bool(visible.contains(&name))];
                places.insert(place, Json::Array(Box::new(shown)));
            }
        }

        let replica = Self::active_replica(device);
        let member = |member: &str| replica.and_then(|replica| replica.get(member));

        let products = member("device").and_then(Json::as_object).map(Object::members);
        for (product, rows) in products.unwrap_or_default() {
            let rows = rows.as_object().map(Object::members).unwrap_or_default();
            for (key, value) in rows {
                let place = Place::Row {
                    product: product.to_string(),
                    key: key.to_string(),
                };
                places.insert(place, value.clone());
            }
        }

        for entry in member("outbox").and_then(Json::as_array).unwrap_or_default() {
            let place = Place::Entry {
                local_id: text(entry, "localId"),
            };
            places.insert(place, entry.clone());
        }

        for notice in member("notices").and_then(Json::as_array).unwrap_or_default() {
            let place = Place::Notice {
                scope: text(notice, "scope"),
                id: text(notice, "id"),
            };
            places.insert(place, notice.clone());
        }

        Self {
            replica: device.get("active").cloned().unwrap_or(Json::Null),
            handle: binding.get("handle").cloned().unwrap_or(Json::Null),
            places,
        }
    }

    // What moved from this to a later reading that nothing told between the two names as it must; none where all of it is named. An active replica of another id is named by an event of the two ids. Where it is another replica, and not the same one re-identified, every view shows other records and the event says so for all of them. What the same replica shows is named by the changes. A record, a device row and a notice are named where they are. An entry that stands is named among the entries and not among the ended, and one that left the queue among the ended and not among the entries; a step of several turns has a change for each, and the last that names the entry says how it is left.
    pub fn unnamed(&self, later: &Self, changes: &[Json], events: &[Json]) -> Vec<Place> {
        let announced = events.iter().any(|event| {
            event.get("event").and_then(Json::as_str) == Some("activeReplicaChanged")
                && event.get("previous") == Some(&self.replica)
                && event.get("replica") == Some(&later.replica)
        });
        if self.replica != later.replica && !announced {
            let replica = later.replica.as_str().unwrap_or("of no id").to_owned();
            return vec![Place::ActiveReplica { replica }];
        }
        if self.handle != later.handle {
            return Vec::new();
        }

        let named = |list: &str| {
            let lists = changes.iter().filter_map(|change| change.get(list)?.as_array());
            lists.flatten().collect::<Vec<&Json>>()
        };
        let text = |text: &str| Json::String(text.into());

        let places: BTreeSet<&Place> = self.places.keys().chain(later.places.keys()).collect();
        let moved =
            places.into_iter().filter(|place| self.places.get(*place) != later.places.get(*place));

        let unnamed = moved.filter(|place| match place {
            Place::Record {
                scope,
                type_name,
                id,
            } => !named("scopes").into_iter().any(|named| {
                // A scope named without its records is named whole: a boot shows other rows of it under every name.
                let whole = named.get("records").is_none();
                let records = named.get("records").and_then(Json::as_array).unwrap_or_default();
                let names = whole
                    || records.iter().any(|record| {
                        let record_id = record.get("id").map(|id| Canonical::new(id).into_string());
                        record.get("t") == Some(&text(type_name)) && record_id.as_ref() == Some(id)
                    });
                named.get("scope") == Some(&text(scope)) && names
            }),
            Place::Row { product, key } => !named("rows").into_iter().any(|named| {
                let keys = named.get("keys").and_then(Json::as_array).unwrap_or_default();
                named.get("product") == Some(&text(product)) && keys.contains(&text(key))
            }),
            Place::Entry { local_id } => {
                let local_id = text(local_id);
                let names = changes.iter().rev().map(|change| {
                    let listed = |list: &str| change.get(list).and_then(Json::as_array);
                    let mut entries = listed("entries").unwrap_or_default().iter();
                    let stands = entries.any(|entry| *entry == local_id);
                    let mut ended = listed("ended").unwrap_or_default().iter();
                    let ended = ended.any(|ended| ended.get("localId") == Some(&local_id));
                    (stands, ended)
                });
                let last_named = names.into_iter().find(|(stands, ended)| *stands || *ended);

                match later.places.contains_key(*place) {
                    true => last_named != Some((true, false)),
                    false => last_named != Some((false, true)),
                }
            }
            Place::Notice { scope, .. } => {
                let scope = text(scope);
                !named("notices").into_iter().any(|named| *named == scope)
            }
            Place::ActiveReplica { .. } => unreachable!("no reading lists its replica as a place"),
        });
        unnamed.cloned().collect()
    }
}
