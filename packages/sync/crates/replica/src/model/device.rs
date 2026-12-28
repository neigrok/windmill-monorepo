use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;

use crate::errors::{BodyError, DeviceError};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaMeta, ReplicaStateName};
use crate::model::replica_tables::ReplicaTables;
use crate::model::unread::Unread;
use crate::store::batch::Batch;
use crate::store::body::Body;
use crate::store::entity::{Entity, Stored};
use crate::store::key::{Handle, Holder, Table};

// A whole local database in the corpus's canonical form, which the proof seeds a store from and reads one back into.
#[derive(Clone, Debug)]
pub struct Device {
    // None where the store's record is one its type does not read, which then stands as stored among the unread.
    meta: Option<DeviceMeta>,
    replicas: Vec<ReplicaTables>,
    unread: Vec<Unread>,
}

impl Device {
    // A canonical device as entities. A record its type does not read is kept as the device gives it, never refused. The entities are keyed and counted under the registry they are read by, which the device's record says of the store they are put in.
    pub fn decode(device: &Json, registry: &Registry) -> Result<Self, DeviceError> {
        let mut unread = Vec::new();
        let meta = match device.get("meta").map(|law| (law, DeviceMeta::new(law))) {
            Some((_, Ok(meta))) => Some(meta.with_keyed_for(registry.version())),
            Some((law, Err(error))) => {
                unread.push(Unread::new(DeviceMeta::key(), Canonical::new(law), error));
                None
            }
            None => Some(DeviceMeta::default().with_keyed_for(registry.version())),
        };

        let replicas = match device.get("replicas") {
            Some(Json::Array(replicas)) => replicas.as_ref(),
            Some(_) => return Err(DeviceError::shape("replicas", "a list")),
            None => &[],
        };
        let replicas = replicas.iter().map(|replica| ReplicaTables::decode(replica, registry));
        let replicas = replicas.collect::<Result<Vec<ReplicaTables>, DeviceError>>()?;

        let decoded = Self {
            meta,
            replicas,
            unread,
        };
        // The device names its active replica, and the law names it by a state: one a meta its type does not read never gives.
        let named = device.get("active").and_then(Json::as_str);
        let active = decoded.active();
        let every_state_reads = decoded.replicas.iter().all(|replica| replica.meta().is_some());
        if every_state_reads && named != active.map(ReplicaId::as_str) {
            let by_state = decoded.replicas.iter().position(|replica| {
                let replica = replica.meta().map(ReplicaMeta::replica);
                replica.is_some() && replica == active
            });
            return Err(DeviceError::Active { by_state });
        }

        // A store holds one record under a key, and a seed puts all the device holds: two records under one key would be seeded as one.
        let mut keys = BTreeSet::new();
        let mut places: BTreeMap<Table, usize> = BTreeMap::new();
        for entity in decoded.entities() {
            let records = entity.stored();
            let Some(first) = records.first() else {
                continue;
            };
            let table = first.body().key().table();
            let place = places.entry(table).or_default();

            let mut record_keys = records.iter().map(|record| record.body().key());
            if record_keys.any(|key| !keys.insert(key.clone())) {
                let place = *place;
                return Err(DeviceError::NamedTwice { table, place });
            }
            *place += 1;
        }

        Ok(decoded)
    }

    // A device from the bodies a store holds, and from nothing else: one its type does not read is kept as stored, where it is canonical text, and a notice whatever its bytes are.
    pub fn read(bodies: &[Body], registry: &Registry) -> Result<Self, BodyError> {
        let mut meta = Some(DeviceMeta::default());
        let mut unread = Vec::new();
        let mut by_handle: BTreeMap<Handle, Vec<Body>> = BTreeMap::new();

        for body in bodies {
            if body.key().table() != Table::DeviceMeta {
                by_handle.entry(body.key().handle()?).or_default().push(body.clone());
                continue;
            }

            meta = match DeviceMeta::read(body, &[], registry) {
                Ok(meta) => Some(meta),
                Err(error) => {
                    unread.push(Unread::kept(body, error)?);
                    None
                }
            };
        }

        let replicas = by_handle
            .into_iter()
            .map(|(handle, bodies)| ReplicaTables::read(handle, bodies, registry));
        let replicas = replicas.collect::<Result<Vec<ReplicaTables>, BodyError>>()?;

        Ok(Self {
            meta,
            replicas,
            unread,
        })
    }

    pub fn replicas(&self) -> &[ReplicaTables] {
        &self.replicas
    }

    // The active replica as the law names it, among those whose meta reads.
    pub fn active(&self) -> Option<&ReplicaId> {
        let metas: Vec<&ReplicaMeta> =
            self.replicas.iter().filter_map(ReplicaTables::meta).collect();
        ReplicaMeta::active(&metas).map(ReplicaMeta::replica)
    }

    // The law's name for the table of each body the device holds that its type does not read.
    pub fn unread_tables(&self) -> Vec<&'static str> {
        let own = self.unread.iter().map(|kept| kept.table().name());
        let of_replicas = self.replicas.iter().flat_map(ReplicaTables::unread_tables);
        own.chain(of_replicas).collect()
    }

    // Why a body the device holds does not decode, of those that hide more than themselves: one nothing else holds before one the server gives again.
    pub fn first_unread(&self) -> Option<&BodyError> {
        let of_replicas = self.replicas.iter().flat_map(ReplicaTables::unread);
        let errors: Vec<&BodyError> =
            self.unread.iter().chain(of_replicas).map(Unread::error).collect();

        let held_by =
            |holder: Holder| errors.iter().copied().find(|error| error.table().holder() == holder);
        held_by(Holder::Nothing).or_else(|| held_by(Holder::Server))
    }

    // All the device holds, each as what stores it and in the order a seed puts it; a body its type does not read, as it came. A device is held to its keys and seeded by this one list, so no record is put that was not held.
    fn entities(&self) -> Vec<&dyn Stored> {
        let meta = self.meta.iter().map(|meta| meta as &dyn Stored);
        let unread = self.unread.iter().map(|kept| kept as &dyn Stored);
        let of_replicas = self.replicas.iter().flat_map(ReplicaTables::entities);
        meta.chain(unread).chain(of_replicas).collect()
    }

    // Every record of the device, put as a decision would put it; a body its type does not read, as stored.
    pub(crate) fn seed(&self, batch: &mut Batch) {
        self.entities().into_iter().for_each(|entity| batch.put(entity));
    }

    // The corpus's form: the bodies without search keys and tallies, each entry's halves joined, absent parts left out.
    pub fn canonical(&self) -> Canonical {
        let mut device = ObjectWriter::new();
        // Named beside the metas, so one its type does not read counts here by what it says of itself.
        let named = |state: ReplicaStateName| {
            self.replicas.iter().find_map(|replica| replica.named_in(state))
        };
        if let Some(active) =
            named(ReplicaStateName::Bound).or_else(|| named(ReplicaStateName::Anon))
        {
            device.str("active", &active);
        }

        match (&self.meta, self.unread.first().and_then(Unread::text)) {
            (Some(meta), _) if !meta.is_empty() => device.canonical("meta", &meta.canonical()),
            (Some(_), _) | (None, None) => {}
            (None, Some(kept)) => device.canonical("meta", &kept),
        }

        // By the id each replica now has, and by its handle where no meta of it reads.
        let mut replicas: Vec<&ReplicaTables> = self.replicas.iter().collect();
        replicas.sort_by_key(|replica| match replica.meta() {
            Some(meta) => meta.replica().as_str(),
            None => replica.handle().as_str(),
        });
        let mut written = device.array("replicas");
        replicas.iter().for_each(|replica| written.canonical(&replica.canonical()));
        drop(written);

        device.finish()
    }
}

#[cfg(test)]
mod tests {
    use sync_core::id::ScopeRef;

    use super::*;
    use crate::model::confirmed_row::ConfirmedRow;
    use crate::model::cursor_rec::Tally;
    use crate::store::key::RowSet;

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // A bound replica of the probe with these parts beside its meta, each written with the comma before it.
    fn bound_replica(parts: &str) -> String {
        format!(
            r#"{{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe",
                         "nextN":2,"hlc":{{"ms":2000,"counter":0}},"hlcHigh":"2000:0:r_aaaaaaaaaaaa",
                         "admittedHigh":"0:0:","serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1",
                         "ackThrough":0,"authPaused":false}}{parts}}}"#
        )
    }

    // Why a device of these replicas, the bound one active, is not one a store can hold.
    fn refusal(replicas: &[String]) -> Option<DeviceError> {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{}]}}"#,
            replicas.join(",")
        );
        Device::decode(&Json::parse(device.as_bytes()).unwrap(), &probe_registry()).err()
    }

    // The reviewer's case: the first is put as its standing and its writing, the second kept whole under the writing's key, and under a key the last put stands.
    #[test]
    fn a_device_that_names_an_entry_of_its_queue_twice_is_refused_though_one_of_the_two_does_not_read()
     {
        let entry = |gesture: &str, stamp: &str| {
            format!(
                r#"{{"localId":"{gesture}/0","gestureId":"{gesture}","lineage":"John Doe","scope":"self/probe",
                    "state":"ready","commitOrder":1,"releaseAt":0,"stamp":"{stamp}",
                    "intent":{{"scope":"self/probe","gestureId":"{gesture}","d":[
                      {{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","2000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
            )
        };
        let queued = |entries: [String; 3]| {
            let outbox = format!(r#","outbox":[{}]"#, entries.join(","));
            refusal(&[bound_replica(&outbox)])
        };
        let first = entry("g1", "2000:0:r_aaaaaaaaaaaa");
        let second = entry("g2", "2000:0:r_aaaaaaaaaaaa");

        // An entry with a stamp its type does not read is kept as it came, and is no fault of the device.
        let each_once = queued([first.clone(), second.clone(), entry("g3", "never")]);
        let first_twice = queued([first, second, entry("g1", "never")]);

        assert_eq!(each_once, None);
        assert_eq!(
            first_twice,
            Some(DeviceError::NamedTwice {
                table: Table::OutboxEntry,
                place: 2
            })
        );
    }

    // The cursor states the sum over both rows, as its tally would count them, and a store holds one of the two.
    #[test]
    fn a_device_that_names_a_row_twice_in_one_scope_is_refused_by_the_table_and_the_place_of_the_later()
     {
        let registry = probe_registry();
        let card = |id: &str, title: &str| {
            format!(
                r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa",
                    "life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}"#
            )
        };
        let confirmed = |rows: [String; 2]| {
            let handle =
                Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
            let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
            let mut tally = Tally::new(0);
            for row in &rows {
                let row = Json::parse(row.as_bytes()).unwrap();
                let row = ConfirmedRow::new(row_set.clone(), &registry, &row).unwrap();
                tally = tally.confirmed(None, Some(&row));
            }

            let scope = format!(
                r#","cursors":{{"self/probe":{{"cursor":null,"digest":"{}","booted":true}}}},
                    "confirmed":{{"self/probe":[{}]}}"#,
                tally.digest(),
                rows.join(",")
            );
            refusal(&[bound_replica(&scope)])
        };
        let big_task = card("cardAAAA0001", "Big task");

        let each_once = confirmed([big_task.clone(), card("cardAAAA0002", "Small task")]);
        let big_task_twice = confirmed([big_task, card("cardAAAA0001", "Small task")]);

        assert_eq!(each_once, None);
        assert_eq!(
            big_task_twice,
            Some(DeviceError::NamedTwice {
                table: Table::ConfirmedRow,
                place: 1
            })
        );
        assert_eq!(
            big_task_twice.unwrap().to_string(),
            "record 1 of the table `ConfirmedRow`, counted as a seed puts them, stands under the key of one before it"
        );
    }

    // No list of one replica names its meta twice, so no check of one table or one replica would find this.
    #[test]
    fn a_device_that_names_a_replica_twice_is_refused_at_the_second_ones_meta() {
        let once = refusal(&[bound_replica("")]);
        let twice = refusal(&[bound_replica(""), bound_replica("")]);

        assert_eq!(once, None);
        assert_eq!(
            twice,
            Some(DeviceError::NamedTwice {
                table: Table::ReplicaMeta,
                place: 1
            })
        );
    }
}
