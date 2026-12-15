use std::future::Future;

use sync_core::id::{AccountId, CommandId, ScopeRef};

use crate::admission::result::Admitted;
use crate::errors::CallError;

// One beforePull command of a scope, run in its own admission as the scope owner's server origin and
// committed before it answers, so the page's snapshot, opened after, sees what it wrote.
pub trait BeforePull: Send + Sync {
    fn run(
        &self,
        owner: &AccountId,
        scope: &ScopeRef,
        command: CommandId,
    ) -> impl Future<Output = Result<Admitted, CallError>> + Send;
}
