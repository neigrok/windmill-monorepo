use sync_core::id::AccountId;

use crate::ports::store::{Epoch, ScopeHead};

// Where committed frames go, in the order one admission publishes them. Taking a frame never waits, but for
// an erasure's, which ends the account's sockets.
pub trait Publisher: Send + Sync {
    fn publish(&self, frames: &[Frame]);
}

// What one admission committed of a scope, by its head as committed: a scope created with no row of its
// own, a change, its rows comma-joined within the inline bound, or a death, an overlay's with its tree's.
// An erasure publishes the account closed, before the deaths of its trees.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Birth {
        head: ScopeHead,
    },
    Change {
        head: ScopeHead,
        epoch: Epoch,
        rows: Option<Box<str>>,
    },
    Death {
        head: ScopeHead,
    },
    Erased {
        account: AccountId,
    },
}
