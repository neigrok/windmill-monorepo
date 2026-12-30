use std::future::Future;

use product_gym::ids::AccountId;

use crate::errors::WriteFailure;

// What a door names a write by, and what one comes to: its caller reaches the binding through this port alone.
pub use binding::door::write_action::{DoorAnswer, WriteAction};

// The engine's admission of a door's write, decided under the account's lock: the port a door holds it by.
pub trait Writes: Send + Sync {
    fn write<A: WriteAction + 'static>(
        &self,
        account: &AccountId,
        action: A,
    ) -> impl Future<Output = Result<DoorAnswer<A::Answer>, WriteFailure>> + Send;
}
