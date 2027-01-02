use std::future::Future;
use std::sync::Arc;

use binding::calls::built::{BuiltCall, CallAnswer};
use binding::calls::planned::{PlannedCall, PlannedRefusal};
use product_roadmap::ids::RequestId;
use product_roadmap::plans::planned::Caller;
use sync_server::threads::CallPlace;

use crate::errors::CallFailure;

// The engine's staged server-origin calls, under the request they were sent with, their work holding its place.
pub trait ServerCalls: Send + Sync {
    fn call<C: BuiltCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
        place: Arc<CallPlace>,
    ) -> impl Future<Output = Result<CallAnswer<C::Receipt, C::Refusal>, CallFailure>> + Send;
}

// The engine's server-origin calls whose admits one plan fixed; a first admit that declined fails `Declined`.
pub trait PlannedCalls: Send + Sync {
    fn call<C: PlannedCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<C>,
    ) -> impl Future<Output = Result<CallAnswer<String, PlannedRefusal>, CallFailure>> + Send;
}
