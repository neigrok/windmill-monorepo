use sync_core::digest::Digest;
use sync_core::id::{AccountId, ScopeKey};
use sync_core::seq::Seq;

use crate::ports::store::Epoch;

// Where committed frames go, in the order one admission publishes them. Taking a frame never waits.
pub trait Publisher: Send + Sync {
    fn publish(&self, frames: &[Frame]);
}

// A committed scope as subscribers learn it: a change, its rows inline within bound, or a death.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Change {
        scope: ScopeKey,
        epoch: Epoch,
        seq: Seq,
        digest: Digest,
        open: bool,
        rows: Option<Box<str>>,
    },
    Death {
        scope: ScopeKey,
        tree_owner: AccountId,
    },
}
