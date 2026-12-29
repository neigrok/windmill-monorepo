use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::session::{Session, SessionId};
use crate::outcome::Decided;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// The server answered the end of a session the store owed it, which it owes no longer. With that credential gone, what a refusal of it paused in nobody's replica goes on.
#[derive(Clone, Debug)]
pub struct EndSession {
    session: SessionId,
}

impl EndSession {
    pub const NAME: &'static str = "endSession";

    pub fn new(session: SessionId) -> Self {
        Self { session }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["session"]));
        let members = members.ok_or(FrameFault::shape("args", "a session, and nothing else"))?;

        let session = members.get("session").and_then(Json::as_str);
        let session = session.ok_or(FrameFault::shape("args.session", "a session's id"))?;
        Ok(Self::new(SessionId::new(session)))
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

        // Another session than the one the store knows is none of its to end.
        let known = device.session().filter(|session| *session.id() == self.session).cloned();
        if let Some(ended) = known.map(Session::ended) {
            batch.put(&device.with_session(ended));
        }

        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        match active.state() {
            ReplicaState::Anon => batch.put(&active.clone().unpaused()),
            ReplicaState::Bound(_) => {}
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        }

        Ok(Decided::new())
    }
}
