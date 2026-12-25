use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::jcs::{Canonical, ObjectWriter};
use sync_core::json::Json;

use crate::errors::{BodyError, DeviceError};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState};
use crate::model::replica_tables::ReplicaTables;
use crate::model::unread::Unread;
use crate::store::batch::Batch;
use crate::store::body::Body;
use crate::store::entity::Entity;
use crate::store::key::{Handle, Table};

// A whole local database in the corpus's canonical form, which the proof seeds a store from and reads one back into.
#[derive(Clone, Debug)]
pub struct Device {
    // None where the store's record is one its type does not read, which then stands as stored among the unread.
    meta: Option<DeviceMeta>,
    replicas: Vec<ReplicaTables>,
    unread: Vec<Unread>,
}

impl Device {
    // A canonical device as entities. A record its type does not read is kept as the device gives it, never refused.
    pub fn decode(device: &Json, registry: &Registry) -> Result<Self, DeviceError> {
        let mut unread = Vec::new();
        let meta = match device.get("meta").map(|law| (law, DeviceMeta::new(law))) {
            Some((_, Ok(meta))) => Some(meta),
            Some((law, Err(error))) => {
                unread.push(Unread::new(DeviceMeta::key(), Canonical::new(law), error));
                None
            }
            None => Some(DeviceMeta::default()),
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

        Ok(decoded)
    }

    // A device from the bodies a store holds, and from nothing else: one its type does not read is kept as stored, where it is canonical text.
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

    // The active replica as the law names it: the bound one while an account is signed in, and otherwise the anon one.
    pub fn active(&self) -> Option<&ReplicaId> {
        let in_state = |state: ReplicaState| {
            let mut metas = self.replicas.iter().filter_map(ReplicaTables::meta);
            metas.find(|meta| meta.state() == state).map(ReplicaMeta::replica)
        };
        in_state(ReplicaState::Bound).or_else(|| in_state(ReplicaState::Anon))
    }

    // The law's name for the table of each body the device holds that its type does not read.
    pub fn unread_tables(&self) -> Vec<&'static str> {
        let own = self.unread.iter().map(|kept| kept.table().name());
        let of_replicas = self.replicas.iter().flat_map(ReplicaTables::unread_tables);
        own.chain(of_replicas).collect()
    }

    // Every record of the device, put as a decision would put it; a body its type does not read, as stored.
    pub(crate) fn seed(&self, batch: &mut Batch) {
        self.meta.iter().for_each(|meta| batch.put(meta));
        self.unread.iter().for_each(|kept| batch.put(kept));
        self.replicas.iter().for_each(|replica| replica.seed(batch));
    }

    // The corpus's form: the bodies without search keys and tallies, each entry's halves joined, absent parts left out.
    pub fn canonical(&self) -> Canonical {
        let mut device = ObjectWriter::new();
        if let Some(active) = self.active() {
            device.str("active", active.as_str());
        }

        match (&self.meta, self.unread.first()) {
            (Some(meta), _) if !meta.is_empty() => device.canonical("meta", &meta.canonical()),
            (Some(_), _) | (None, None) => {}
            (None, Some(kept)) => device.canonical("meta", kept.text()),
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
