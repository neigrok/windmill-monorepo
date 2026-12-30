use sync_core::id::ReplicaId;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::identity::{IdKind, Minted};
use crate::instance::actor::EngineActor;
use crate::outcome::Event;

// What a replica that may keep its id no longer takes from its host's minting: a new id for itself, and a new actor for the instance, so that what either stamps from here on is told from what it stamped before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Renewal {
    replica_id: Option<ReplicaId>,
    actor: Option<EngineActor>,
}

impl Renewal {
    pub fn new(replica_id: Option<ReplicaId>, actor: Option<EngineActor>) -> Self {
        Self { replica_id, actor }
    }

    // The two as a call's host gave them, each one at most, or none where it waits to be asked.
    pub fn decode(given: &mut Given) -> Result<Self, FrameFault> {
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

        Ok(Self::new(replica_id, actor))
    }

    // The same with an id its host minted since: a replica id or an actor. It takes no gesture id and no fork guard.
    pub fn with_minted(self, minted: Minted) -> Self {
        match minted {
            Minted::Replica(replica) => Self::new(Some(replica), self.actor),
            Minted::Actor(actor) => Self::new(self.replica_id, Some(actor)),
            Minted::Gesture(_) | Minted::ForkGuard(_) => self,
        }
    }

    // Both, for a decision that has every row it reads: what is missing is lacked in one round.
    pub fn ids(&self) -> Result<(ReplicaId, EngineActor), Stopped> {
        match (self.replica_id, self.actor) {
            (Some(replica), Some(actor)) => Ok((replica, actor)),
            (replica, actor) => {
                let lacked_replica = replica.is_none().then_some(IdKind::Replica);
                let lacked_actor = actor.is_none().then_some(IdKind::Actor);
                let lacked = lacked_replica.into_iter().chain(lacked_actor);
                Err(Stopped::LackingIds(lacked.collect()))
            }
        }
    }

    // What whoever observes the engine is told of it.
    pub fn told(previous: ReplicaId, replica: ReplicaId) -> Vec<Event> {
        vec![Event::ActiveReplicaChanged { previous, replica }]
    }
}
