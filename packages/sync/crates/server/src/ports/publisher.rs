use sync_core::id::AccountId;

use crate::ports::store::{Epoch, ScopeHead};

// Where committed frames go, in publishing order; taking one never waits but for an erasure's, which ends sockets.
pub trait Publisher: Send + Sync {
    fn publish(&self, frames: &[Frame]);
}

// What an admission committed of a scope, by its committed head; an erasure publishes the account closed first.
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
