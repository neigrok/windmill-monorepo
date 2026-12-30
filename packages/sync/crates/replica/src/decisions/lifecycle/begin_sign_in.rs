use sync_core::declarations::registry::Registry;
use sync_core::id::AccountId;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::outcome::Decided;
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// A person signs in with a credential their host just saved, and no service was asked yet: the store remembers whose sign-in it is, so a start goes on with it. The account signed in already has signed in again, and its sender may go on.
#[derive(Clone, Debug)]
pub struct BeginSignIn {
    account: AccountId,
}

impl BeginSignIn {
    pub const NAME: &'static str = "beginSignIn";

    pub fn new(account: AccountId) -> Self {
        Self { account }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["account"]));
        let account = members.and_then(|members| members.get("account")).and_then(Json::as_str);
        let account = account.and_then(|account| AccountId::new(account).ok());

        let no_account = FrameFault::shape("args.account", "an account id, and nothing else");
        Ok(Self::new(account.ok_or(no_account)?))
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

        if device.sign_out().is_some() {
            return Err(Stopped::Refused(Refusal::SignOutOpen));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        match active.state() {
            ReplicaState::Anon => {
                batch.put(&device.with_pending_sign_in(Some(self.account.clone())));
            }
            ReplicaState::Bound(bound) if *bound == self.account => {
                batch.put(&active.clone().unpaused());
            }
            ReplicaState::Bound(_) => return Err(Stopped::Refused(Refusal::SignedIn)),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        }

        Ok(Decided::new())
    }
}
