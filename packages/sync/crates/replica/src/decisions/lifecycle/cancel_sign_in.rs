use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::model::session::{Session, SignInAs};
use crate::outcome::{Decided, DecidedAnswer};
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// A person turns away from a sign-in that waits for their answers: nobody stays signed in, with the work made here, and no start resumes it.
#[derive(Clone, Debug)]
pub struct CancelSignIn {
    turned_away: SignInAs,
}

impl CancelSignIn {
    pub const NAME: &'static str = "cancelSignIn";

    pub fn new(turned_away: SignInAs) -> Self {
        Self { turned_away }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["account", "session"]));
        let no_members = "an account or a session, and nothing else";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let turned_away = SignInAs::decode(members.get("account"), members.get("session"));
        let one = FrameFault::shape("args.account", "an account id, or a session's in its place");
        Ok(Self::new(turned_away.ok_or(one)?))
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
        let signed_in = match active.state() {
            ReplicaState::Anon => false,
            ReplicaState::Bound(_) => true,
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };

        match &self.turned_away {
            // A sign-in that completed leaves nothing to cancel. Another account's that waits stands: it is not the one turned away from, whose credential goes all the same.
            SignInAs::Account(account) => {
                if signed_in {
                    return Err(Stopped::Refused(Refusal::SignedIn));
                }
                if device.pending_sign_in() == Some(account) {
                    batch.put(&device.with_pending_sign_in(None));
                }

                let cancelled = DecidedAnswer::SignInCancelled(account.clone());
                Ok(Decided::new().with_answer(cancelled))
            }
            // The server is owed the end of the session, and from here on no instance binds the store for it.
            SignInAs::Session(session) => {
                let held = device.held_session(session).filter(|_| !signed_in).cloned();
                let cancelled = DecidedAnswer::Done(held.is_some());
                if let Some(owed) = held.map(Session::owed) {
                    batch.put(&device.with_session(owed));
                }

                Ok(Decided::new().with_answer(cancelled))
            }
        }
    }
}
