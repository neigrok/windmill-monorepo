use sync_core::declarations::registry::Registry;
use sync_core::id::AccountId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::outcome::{Decided, DecidedAnswer};
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// A person turns away from a sign-in that waits for their answers: nobody stays signed in, with the work made here, and no start resumes it.
#[derive(Clone, Debug)]
pub struct CancelSignIn {
    account: AccountId,
}

impl CancelSignIn {
    pub const NAME: &'static str = "cancelSignIn";

    pub fn new(account: AccountId) -> Self {
        Self { account }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["account"]));
        let members = members.ok_or(FrameFault::shape("args", "an account, and nothing else"))?;

        let account = members.get("account").and_then(Json::as_str);
        let account = account.and_then(|account| AccountId::new(account).ok());
        let account = account.ok_or(FrameFault::shape("args.account", "an account id"))?;

        Ok(Self::new(account))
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

        // A sign-in that completed leaves nothing to cancel.
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        match active.state() {
            ReplicaState::Anon => {}
            ReplicaState::Bound(_) => return Err(Stopped::Refused(Refusal::SignedIn)),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        }

        // Another account's that waits stands: it is not the one turned away from, whose credential goes all the same.
        if device.pending_sign_in() == Some(&self.account) {
            batch.put(&device.with_pending_sign_in(None));
        }

        let cancelled = DecidedAnswer::SignInCancelled(self.account.clone());
        Ok(Decided::new().with_answer(cancelled))
    }
}
