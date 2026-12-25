use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_server::admission::result::Admitted;
use sync_server::engine::Engine;
use sync_server::errors::CallError;
use sync_server::ports::call::CallAdmits;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;

// The engine's admitting of one tool call's admits, under its request where it has one, whatever engine a product runs.
pub trait ToolCalls: Send + Sync + 'static {
    type Storage;

    fn call<A: CallAdmits<Self::Storage>>(
        &self,
        caller: &AccountId,
        request: Option<&str>,
        tool: &str,
        args: &Json,
        admits: &A,
    ) -> impl Future<Output = Result<Admitted, CallError>> + Send;
}

impl<S, R, C, I, E, P, Rt> ToolCalls for Engine<S, R, C, I, E, P, Rt>
where
    S: Store + 'static,
    R: Rules<S::ProductStorage> + 'static,
    C: Commands<S::ProductStorage> + 'static,
    I: Inverses<S::ProductStorage> + 'static,
    E: Elsewhere<S::ProductStorage> + 'static,
    P: Projection<S::ProductStorage> + 'static,
    Rt: Runtime + 'static,
{
    type Storage = S::ProductStorage;

    async fn call<A: CallAdmits<S::ProductStorage>>(
        &self,
        caller: &AccountId,
        request: Option<&str>,
        tool: &str,
        args: &Json,
        admits: &A,
    ) -> Result<Admitted, CallError> {
        Engine::call(self, caller, request, tool, args, admits).await
    }
}
