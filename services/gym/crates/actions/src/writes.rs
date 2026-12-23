use std::future::Future;

use binding::door::write_action::{DoorAnswer, WriteAction};
use domain::ids::AccountId;

use crate::errors::WriteFailure;

// The engine's admission of a door's write, decided under the account's lock: the port a door holds it by.
pub trait Writes: Send + Sync {
    fn write<A: WriteAction + 'static>(
        &self,
        account: &AccountId,
        action: A,
    ) -> impl Future<Output = Result<DoorAnswer<A::Answer>, WriteFailure>> + Send;
}
