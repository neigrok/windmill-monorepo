use std::iter;

use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::decisions::lifecycle::keying::Keying;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::identity::{IdKind, Minted};
use crate::instance::actor::EngineActor;
use crate::instance::presence::Presence;
use crate::instance::puller::Puller;
use crate::instance::sender::Sender;
use crate::instance::value::Instance;
use crate::model::device_meta::{BackupCopy, DeviceMeta, ForkGuard};
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::{ReplicaMeta, Replicas};
use crate::outcome::{Decided, DecidedAnswer, EngineStarted, Event, Next, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::key::Key;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// A process opens a store: the engine's first call, which makes the instance every later call takes. It reads no instance and no clock, so it stands before either.
#[derive(Clone, Debug)]
pub struct EngineStart {
    presence: Presence,
    backup: BackupCopy,
    actor: Option<EngineActor>,
    replica_ids: Vec<ReplicaId>,
    fork_guard: Option<ForkGuard>,
    keyed_through: Option<Key>,
}

impl EngineStart {
    pub const NAME: &'static str = "engineStart";

    pub fn new(
        presence: Presence,
        backup: BackupCopy,
        actor: Option<EngineActor>,
        replica_ids: Vec<ReplicaId>,
        fork_guard: Option<ForkGuard>,
    ) -> Self {
        Self {
            presence,
            backup,
            actor,
            replica_ids,
            fork_guard,
            keyed_through: None,
        }
    }

    // The same start once a turn of it keyed a part of its store, which it goes on from.
    pub fn with_keyed_through(self, keyed_through: Option<Key>) -> Self {
        Self {
            keyed_through,
            ..self
        }
    }

    // The same start with an id its host minted for it since: an actor, a fork guard, or the next of the replica ids it gives out. It takes no gesture id.
    pub(crate) fn with_minted(mut self, minted: Minted) -> Self {
        match minted {
            Minted::Actor(actor) => self.actor = Some(actor),
            Minted::Replica(replica) => self.replica_ids.push(replica),
            Minted::ForkGuard(guard) => self.fork_guard = Some(guard),
            Minted::Gesture(_) => {}
        }
        self
    }

    // The arguments of the corpus's step, and whether anybody is before the engine. `backupGuard` is the host's copy of the fork guard: absent where the host keeps none, null where its copy is missing. Of what the host minted the start takes one actor and one fork guard at most, and replica ids in the order it gives them out.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["backupGuard", "present"]));
        let no_members =
            "whether anybody is present, the host's copy of the fork guard, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let presence = match members.get("present") {
            Some(Json::Bool(present)) => Presence::new(*present),
            Some(
                Json::Null | Json::Number(_) | Json::String(_) | Json::Array(_) | Json::Object(_),
            )
            | None => {
                return Err(FrameFault::shape(
                    "args.present",
                    "whether anybody is before the engine",
                ));
            }
        };
        let backup = match members.get("backupGuard") {
            None => BackupCopy::NotKept,
            Some(Json::Null) => BackupCopy::Missing,
            Some(Json::String(copy)) => BackupCopy::Held(ForkGuard::new(copy)),
            Some(Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_)) => {
                return Err(FrameFault::shape(
                    "args.backupGuard",
                    "a fork guard, or null where the copy is missing",
                ));
            }
        };

        let actor = match given.take_actors().as_slice() {
            [] => None,
            [actor] => Some(*actor),
            [_, _, ..] => {
                return Err(FrameFault::shape(
                    "args.actors",
                    "one actor at most: an instance bears one",
                ));
            }
        };
        let replica_ids = given.take_replica_ids();
        let fork_guard = match given.take_fork_guards().as_slice() {
            [] => None,
            [guard] => Some(guard.clone()),
            [_, _, ..] => {
                return Err(FrameFault::shape(
                    "args.forkGuards",
                    "one fork guard at most: a store holds one",
                ));
            }
        };

        let keyed_through = given.take_keyed_through();
        if keyed_through.as_ref().is_some_and(|key| !Keying::ends_at(key)) {
            let no_place = "a key an engine start answered, which its store is keyed through";
            return Err(FrameFault::shape("args.keyedThrough", no_place));
        }

        let start = Self::new(presence, backup, actor, replica_ids, fork_guard);
        Ok(start.with_keyed_through(keyed_through))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // What the store says of itself and of each of its replicas, asked together.
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };

        // What the start is of: the first launch of a store that holds no replica, or a later one.
        let first_launch = replicas.metas().is_empty();

        // A store another registry keyed, or a build whose keys have another form, or one that never said which did, is keyed by this one before anything is read of it by a list, a cap or a kind. It takes as many turns as it has slices, of which each but the last answers how far it came and no instance. A start cut short leaves a store that says of no registry that it is keyed for it, so the next one begins again.
        let keyed = device.is_keyed_for(registry.version());
        if !keyed && !first_launch {
            let keying = Keying::new(self.keyed_through.clone());
            if let Some(keyed_through) = keying.put_again(registry, reader, batch)? {
                batch.put(&device.without_keyed_for());
                return Ok(Decided::new().with_next(Next::new().with_keyed_through(keyed_through)));
            }
        }

        // A store that differs from its host's copy of the guard is a restore or a clone, and every replica of it is re-identified.
        let forked = device.forked(&self.backup);
        let lacks_guard = device.lacks_guard(&self.backup);

        // The entries a start moves, whole: every held one of every replica, and of a store that forked every sent one. Both are asked before either is read, so one load brings them.
        let handles = || replicas.metas().iter().map(ReplicaMeta::handle);
        let held: Vec<KeySet> =
            handles().map(|handle| KeySet::standing(handle, EntryState::Held.name())).collect();
        let sent: Vec<KeySet> = handles()
            .filter(|_| forked)
            .map(|handle| KeySet::standing(handle, EntryState::Sent.name()))
            .collect();
        let held = Queue::read(reader, registry, &held, &Ending::none())?;
        let sent = Queue::read(reader, registry, &sent, &Ending::none())?;
        let (Some(held), Some(sent)) = (held, sent) else {
            return Err(Stopped::Lacking);
        };

        // Every row is in. Of its host's minting the start takes an actor, always; a replica id for the first replica, or for each replica of a store that forked; and a guard where the store is to hold a new one. What it lacks of them it names at once, and the same call comes again with them.
        let new_replicas = match (first_launch, forked) {
            (true, true | false) => 1,
            (false, true) => replicas.metas().len(),
            (false, false) => 0,
        };
        let fork_guard = self.fork_guard.clone().filter(|_| lacks_guard);
        let lacked_actors = usize::from(self.actor.is_none());
        let lacked_replicas = new_replicas.saturating_sub(self.replica_ids.len());
        let lacked_guards = usize::from(lacks_guard && fork_guard.is_none());
        let lacked: Vec<IdKind> = iter::repeat_n(IdKind::Actor, lacked_actors)
            .chain(iter::repeat_n(IdKind::Replica, lacked_replicas))
            .chain(iter::repeat_n(IdKind::ForkGuard, lacked_guards))
            .collect();
        let (Some(actor), []) = (self.actor, lacked.as_slice()) else {
            return Err(Stopped::LackingIds(lacked));
        };

        // The store's own record, before any replica's: it says which registry the store's keys are made for, which they are from this transaction on, and a new guard is the store's own from this transaction on, of which its host keeps its copy once the writes are in. A record the start changed in nothing is put as it stood, which a store that holds it does not write.
        let pending_sign_in = device.pending_sign_in().cloned();
        let first_replica = self.replica_ids.first().filter(|_| first_launch);
        let device = device.with_keyed_for(registry.version());
        let device = match &fork_guard {
            Some(guard) => device.with_fork_guard(guard.clone()),
            None => device,
        };
        let let_go: Vec<ReplicaId> =
            replicas.metas().iter().filter(|_| forked).map(|meta| *meta.replica()).collect();
        batch.put(&device.letting_go(&let_go));

        // A first launch makes nobody's replica, which writes at once. Nobody is told: no replica was active before it.
        if let Some(replica) = first_replica {
            batch.put(&ReplicaMeta::first(*replica));
        }

        // Every hold is released, in every replica: a hold lasts no longer than the process that made it. A decision names each entry of the active replica it moves, whichever decision it is, so the start names these, and none of another replica.
        let active = replicas.active().map(ReplicaMeta::handle);
        let mut change = StoreChange::new();
        for entry in held.entries() {
            let released = entry.clone().released();
            batch.put(&released);

            if Some(entry.handle()) == active {
                change = change.with_entry(entry.local_id());
            }
        }

        // A store that forked: each replica takes a new id, in the order of their handles, and what it had sent goes again under it.
        let stale = replicas.metas().iter().filter(|_| forked);
        let renamed: Vec<(&ReplicaMeta, ReplicaMeta)> = stale
            .zip(&self.replica_ids)
            .map(|(meta, replica)| (meta, meta.clone().reidentified(*replica)))
            .collect();
        for (_, reidentified) in &renamed {
            batch.put(reidentified);
        }
        for entry in sent.entries() {
            let reidentified = entry.clone().reidentified();
            batch.put(&reidentified);

            if Some(entry.handle()) == active {
                change = change.with_entry(entry.local_id());
            }
        }

        // Whoever observes the engine is told of the active replica alone, and only where its id is another.
        let events: Vec<Event> = renamed
            .iter()
            .filter(|(stale, _)| Some(stale.handle()) == active)
            .filter(|(stale, reidentified)| stale.replica() != reidentified.replica())
            .map(|(stale, reidentified)| Event::ActiveReplicaChanged {
                previous: *stale.replica(),
                replica: *reidentified.replica(),
            })
            .collect();

        // The instance every later call takes: a fresh actor, nothing open, and who is before the engine as the host said it.
        let instance = Instance::new(actor);
        let instance = instance
            .with_presence(self.presence)
            .with_sender(Sender::started())
            .with_puller(Puller::started());
        let started = EngineStarted::new(actor, forked, pending_sign_in);
        let decided = Decided::new()
            .with_change(change)
            .with_instance(instance)
            .with_answer(DecidedAnswer::Started(started))
            .with_events(events)
            .with_next(Next::new().with_keep_guard(fork_guard));
        Ok(decided)
    }
}
