use std::future::Future;

use sync_core::id::{AccountId, CommandId, ScopeRef};

use crate::admission::result::Admitted;
use crate::errors::CallError;

// Runs in its own admission as the owner's server origin, committed first, so the page's later snapshot sees it.
pub trait BeforePull: Send + Sync {
    fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
    ) -> impl Future<Output = Result<Admitted, CallError>> + Send;
}
