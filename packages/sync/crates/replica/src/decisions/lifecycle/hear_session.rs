use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaMeta, ReplicaState, Replicas};
use crate::model::session::{KnownSession, Session, SessionState};
use crate::outcome::{Decided, DecidedAnswer, Telemetry};
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// What a browser's page read of the account: the session it is signed in by, or none. The engine sees nothing of that credential, so the store keeps the session by its id, and its replica pushes and pulls only while the session is of the account it is bound to.
#[derive(Clone, Debug)]
pub struct HearSession {
    read: Option<Session>,
    // The session the store knew as the read was asked; none where it was read just now.
    since: Option<KnownSession>,
}

impl HearSession {
    pub const NAME: &'static str = "hearSession";

    pub fn new(read: Option<Session>, since: Option<KnownSession>) -> Self {
        Self { read, since }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["read", "since"]));
        let no_members = "the session read, the one known before, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let read = match members.get("read") {
            Some(Json::Null) => None,
            Some(read) => {
                let session = "a session's id, its account and the replica it pushed, or null";
                Some(Session::decode(read).ok_or(FrameFault::shape("args.read", session))?)
            }
            None => {
                return Err(FrameFault::shape(
                    "args.read",
                    "what was read, which may be null",
                ));
            }
        };
        let since = match members.get("since") {
            Some(since) => {
                let known = KnownSession::decode(since);
                Some(known.ok_or(FrameFault::shape("args.since", "a session's id, or null"))?)
            }
            None => None,
        };

        Ok(Self::new(read, since))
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

        // A read that names the session the store knows says nothing old. One that names another was overtaken where the store has heard of another since it was asked, or still owes one its end, which such a read may not know of.
        let named = KnownSession::new(self.read.as_ref().map(|read| read.id().clone()));
        let heard_since = self.since.as_ref().is_some_and(|since| !device.knows(since));
        let owes_an_end =
            device.session().is_some_and(|session| session.state() == SessionState::Owed);
        if !device.knows(&named) && (heard_since || owes_an_end) {
            return Ok(Decided::new().with_answer(DecidedAnswer::Done(false)));
        }

        // The browser holds the session it read, but for one the person ended here: a read from before that says it still.
        let ended_here = device.knows(&named)
            && device.session().is_some_and(|session| session.state() != SessionState::Held);
        let held = self.read.as_ref().filter(|_| !ended_here);
        let device = match held {
            Some(held) => device.with_session(held.clone()),
            None => device,
        };

        // A bound replica rests while the browser holds no session of its account. Nobody's, which a refused session paused, goes on once the browser holds none.
        let (pauses, bound) = match active.state() {
            ReplicaState::Bound(account) => {
                (held.map(Session::account) != Some(account), Some(account))
            }
            ReplicaState::Anon => (self.read.is_some() && active.is_paused(), None),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };
        batch.put(&match pauses {
            true => active.clone().paused(),
            false => active.clone().unpaused(),
        });

        // A store the browser cleared tells it once.
        let held_ids: Vec<&ReplicaId> = replicas.metas().iter().map(ReplicaMeta::replica).collect();
        let cleared = bound.filter(|account| device.finds_itself_cleared(account, &held_ids));
        let told = cleared.map(|_| Telemetry::StoreCleared).into_iter().collect();
        batch.put(&match cleared {
            Some(account) => device.with_store_cleared(account.clone()),
            None => device,
        });

        Ok(Decided::new().with_answer(DecidedAnswer::Done(true)).with_telemetry(told))
    }
}
