use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::model::device_meta::DeviceMeta;
use crate::model::open_sign_out::{HolderName, OpenSignOut};
use crate::model::outbox_entry::EntryState;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::outcome::{Decided, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// The account signed in begins to leave a store that several instances share: every hold ends, and all of them obey the sign-out from here on, until its holder finishes it or a cancel ends it.
#[derive(Clone, Debug)]
pub struct BeginSignOut {
    moment: ClockReading,
    holder: HolderName,
    online: bool,
}

impl BeginSignOut {
    pub const NAME: &'static str = "beginSignOut";

    pub fn new(moment: ClockReading, holder: HolderName, online: bool) -> Self {
        Self {
            moment,
            holder,
            online,
        }
    }

    // The arguments of the corpus's step: who begins it, and whether the server can be reached, which it can where nothing is said.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let moment = given.take_moment()?;
        let members = args.as_object().filter(|args| args.holds_only(&["holder", "online"]));
        let no_members = "who holds the sign-out, whether it is online, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let holder = members.get("holder").and_then(Json::as_str);
        let holder = holder.ok_or(FrameFault::shape("args.holder", "a holder's name"))?;
        let online = match members.get("online") {
            Some(online) => {
                online.as_bool().ok_or(FrameFault::shape("args.online", "true or false"))?
            }
            None => true,
        };

        Ok(Self::new(moment, HolderName::new(holder), online))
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

        // One sign-out at a time, and only of an account that is signed in.
        if device.sign_out().is_some() {
            return Err(Stopped::Refused(Refusal::SignOutOpen));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let bound = match active.state() {
            ReplicaState::Bound(_) => active,
            ReplicaState::Anon => return Err(Stopped::Refused(Refusal::SignedOut)),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };

        let held = [KeySet::standing(bound.handle(), EntryState::Held.name())];
        let Some(held) = Queue::read(reader, registry, &held, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        // Undo does not survive a sign-out, and what was held is flushed with the rest.
        let mut change = StoreChange::new();
        for entry in held.entries() {
            batch.put(&entry.clone().released());
            change = change.with_entry(entry.local_id());
        }

        let begun = OpenSignOut::new(self.holder.clone(), self.online, &self.moment);
        batch.put(&device.with_sign_out(Some(begun)));

        Ok(Decided::new().with_change(change))
    }
}
