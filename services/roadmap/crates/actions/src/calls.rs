use std::future::Future;
use std::sync::Arc;

use binding::calls::built::{BuiltCall, CallAnswer};
use domain::ids::{AccountId, RequestId};

use crate::errors::CallFailure;

// The engine's server-origin calls (sync-server.md §9.1): its threads in the service, an engine of their own in tests.
pub trait ServerCalls: Send + Sync {
    fn call<C: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> impl Future<Output = Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure>> + Send;
}
