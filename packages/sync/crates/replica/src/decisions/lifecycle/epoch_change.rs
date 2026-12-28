use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::errors::{BodyError, FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::identity::{IdKind, Minted};
use crate::instance::actor::EngineActor;
use crate::instance::value::Instance;
use crate::journal::value::Journal;
use crate::model::cursor_rec::CursorRec;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::Replicas;
use crate::outcome::{Decided, Event, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// The server was restored, and says so by another epoch: what it answered since the copy it was restored from may be gone. The active replica sends every write again that no answer of this epoch covers, reads every scope anew and takes a new id, and the instance stamps under a new actor. What a view draws of the confirmed rows stands until each scope is read.
#[derive(Clone, Debug)]
pub struct EpochChange {
    epoch: Box<str>,
    instance: Instance,
    replica_id: Option<ReplicaId>,
    actor: Option<EngineActor>,
}

impl EpochChange {
    pub const NAME: &'static str = "epochChange";

    pub fn new(
        epoch: &str,
        instance: Instance,
        replica_id: Option<ReplicaId>,
        actor: Option<EngineActor>,
    ) -> Self {
        Self {
            epoch: epoch.into(),
            instance,
            replica_id,
            actor,
        }
    }

    // The same request with an id its host minted for it since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        match minted {
            Minted::Replica(replica) => self.replica_id = Some(replica),
            Minted::Actor(actor) => self.actor = Some(actor),
            Minted::Gesture(_) | Minted::ForkGuard(_) => {}
        }
        self
    }

    // The argument of the corpus's step: the epoch the server is in.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|args| args.holds_only(&["epoch"]));
        let members = members.ok_or(FrameFault::shape("args", "an epoch, and nothing else"))?;
        let epoch = members.get("epoch").and_then(Json::as_str);
        let epoch = epoch.ok_or(FrameFault::shape("args.epoch", "an epoch"))?;

        let actor = match given.take_actors().as_slice() {
            [] => None,
            [actor] => Some(*actor),
            [_, _, ..] => {
                let one_actor = "one actor at most: an instance bears one";
                return Err(FrameFault::shape("args.actors", one_actor));
            }
        };
        let replica_id = match given.take_replica_ids().as_slice() {
            [] => None,
            [replica] => Some(*replica),
            [_, _, ..] => {
                let one_id = "one replica id at most: one replica takes a new one";
                return Err(FrameFault::shape("args.replicaIds", one_id));
            }
        };

        Ok(Self::new(epoch, instance, replica_id, actor))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let handle = active.handle();

        let queued = [KeySet::replica(Table::OutboxEntry, handle)];
        let queued = Queue::read(reader, registry, &queued, &Ending::none())?;
        let cursors = reader.select(&Selection::new(KeySet::replica(Table::CursorRec, handle)));
        let journal = Journal::read(reader, registry, handle)?;
        let (Some(queued), Some(cursors), Some(journal)) = (queued, cursors, journal) else {
            return Err(Stopped::Lacking);
        };
        let cursors = cursors.iter().map(|cursor| CursorRec::read(cursor, &[], registry));
        let cursors = cursors.collect::<Result<Vec<CursorRec>, BodyError>>()?;
        let (Some(replica), Some(actor)) = (self.replica_id, self.actor) else {
            let lacked_replica = self.replica_id.is_none().then_some(IdKind::Replica);
            let lacked_actor = self.actor.is_none().then_some(IdKind::Actor);
            let lacked = lacked_replica.into_iter().chain(lacked_actor);
            return Err(Stopped::LackingIds(lacked.collect()));
        };

        // Every scope is read from its start again, over the rows it holds, and what a boot had staged goes.
        for cursor in cursors {
            if let Some(staging) = cursor.staging_set() {
                batch.delete(KeySet::row_set(&staging));
            }
            batch.put(&cursor.rewound());
        }

        // An answer of another epoch is no answer: what its entry wrote is drawn again, where a cursor covered it. A number was the old id's.
        let mut change = StoreChange::new();
        for entry in queued.entries() {
            let unanswered = entry.clone().in_epoch(&self.epoch);
            if unanswered != *entry {
                change = unanswered.effects().into_iter().fold(change, |change, (scope, delta)| {
                    change.with_record(scope, delta.name())
                });
            }

            let again = unanswered.reidentified();
            if again != *entry {
                change = change.with_entry(entry.local_id());
            }
            batch.put(&again);
        }

        // A source still queued earns its proof again; what an entry that is gone proved is lost with its epoch.
        let still_queued: BTreeSet<String> =
            queued.entries().iter().map(|entry| entry.local_id().text()).collect();
        let journal = journal.in_epoch(active.server_epoch(), &self.epoch, &still_queued);
        journal.offload(batch);
        batch.put(&active.clone().in_epoch(&self.epoch).reidentified(replica));
        batch.put(&device.letting_go(&[*active.replica()]));

        let changed = Event::ActiveReplicaChanged {
            previous: *active.replica(),
            replica,
        };
        let instance = self.instance.clone().with_actor(actor);
        let decided = Decided::new().with_change(change).with_instance(instance);
        Ok(decided.with_events(vec![changed]))
    }
}
