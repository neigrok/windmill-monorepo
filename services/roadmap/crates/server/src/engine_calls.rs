use std::sync::Arc;

use actions::calls::{CallPlace, ServerCalls};
use actions::errors::CallFailure;
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::codec::RecordCodec;
use domain::ids::{AccountId, RequestId};
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_http::allowance::Allowance;
use sync_http::errors::ShareRefusal;
use sync_server::admission::result::Admitted;
use sync_server::client::Client;
use sync_server::engine::Engine;
use sync_server::errors::{CallError, EngineRefusal};
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::threads::EngineThreads;

// The engine's admitting of one built call under its request: the work `EngineCalls` runs on the threads.
pub trait ToolCalls: Send + Sync + 'static {
    fn call<B: BuiltCall>(
        &self,
        caller: &EngineAccount,
        request: &str,
        tool: &str,
        args: &Json,
        admits: &BuiltAdmits<'_, B>,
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
    async fn call<B: BuiltCall>(
        &self,
        caller: &EngineAccount,
        request: &str,
        tool: &str,
        args: &Json,
        admits: &BuiltAdmits<'_, B>,
    ) -> Result<Admitted, CallError> {
        Engine::call(self, caller, Some(request), tool, args, admits).await
    }
}

// The engine's server-origin calls, each on a turn of the share the sync doors give its caller: half the threads at most.
pub struct EngineCalls<T> {
    threads: Arc<EngineThreads>,
    engine: Arc<T>,
    codec: Arc<RecordCodec>,
    allowance: Arc<Allowance>,
}

impl<T> EngineCalls<T> {
    pub fn new(
        threads: Arc<EngineThreads>,
        engine: Arc<T>,
        codec: Arc<RecordCodec>,
        allowance: Arc<Allowance>,
    ) -> Self {
        Self {
            threads,
            engine,
            codec,
            allowance,
        }
    }
}

impl<T: ToolCalls> ServerCalls for EngineCalls<T> {
    async fn call<B: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: &RequestId,
        call: Arc<B>,
        place: Arc<CallPlace>,
    ) -> Result<CallAnswer<B::Receipt, B::Refusal>, CallFailure> {
        let Ok(engine_caller) = EngineAccount::new(caller.as_str()) else {
            return Err(CallFailure::Caller(caller.clone()));
        };
        let share = match self.allowance.share(Client::Account(engine_caller.clone())) {
            Ok(share) => share,
            Err(ShareRefusal::ClientExchanges) => {
                return Err(CallFailure::Exchanges {
                    most: Allowance::CLIENT_EXCHANGES,
                });
            }
            Err(ShareRefusal::ClientHeld { .. } | ShareRefusal::DoorsHeld { .. }) => {
                unreachable!("a share holds no bytes until it is told to")
            }
        };
        let turn = tokio::select! {
            turn = share.turn() => turn,
            () = self.threads.closed() => return Err(CallFailure::Unserved(EngineRefusal::Closed)),
        };

        let request = request.as_str().to_owned();
        let engine = Arc::clone(&self.engine);
        let codec = Arc::clone(&self.codec);
        // The work keeps its place and turns to its end, as the threads run it on after its caller is gone.
        let called = self.threads.run(async move {
            let _place = place;
            let _share = share;
            let _turn = turn;
            let admits = BuiltAdmits::new(&codec, &*call);
            let args = call.args();
            let admitted = engine.call(&engine_caller, &request, call.tool(), &args, &admits);
            admitted.await.map(|admitted| admits.answer(&admitted))
        });
        match called.await {
            Ok(answer) => answer.map_err(CallFailure::Call),
            Err(refusal) => Err(CallFailure::Unserved(refusal)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::num::NonZeroUsize;

    use actions::calls::CallCeiling;
    use binding::binding::RoadmapBinding;
    use binding::calls::fork::ForkCall;
    use domain::ids::{Entropy, IdSeed, TreeId};
    use domain::plans::fork::{ForkRead, ForkRequest, SourceHeads};
    use domain::plans::planned::Caller;
    use sync_server::admission::result::IntentResult;
    use sync_server::refusal::{Refusal, RefusalCode};
    use tokio::sync::Semaphore;

    use super::*;

    // An engine whose every call tells it began, then waits until the test lets it go.
    struct GatedEngine {
        began: Semaphore,
        let_go: Semaphore,
    }

    impl ToolCalls for GatedEngine {
        async fn call<B: BuiltCall>(
            &self,
            _caller: &EngineAccount,
            _request: &str,
            _tool: &str,
            _args: &Json,
            _admits: &BuiltAdmits<'_, B>,
        ) -> Result<Admitted, CallError> {
            self.began.add_permits(1);
            self.let_go.acquire().await.unwrap().forget();

            Ok(Admitted::Answered(IntentResult::Refused(Refusal::new(
                RefusalCode::Internal,
            ))))
        }
    }

    #[tokio::test]
    async fn a_call_keeps_its_place_while_its_work_runs_on_without_its_caller_and_frees_it_once_the_work_ends()
     {
        let threads = Arc::new(EngineThreads::new(NonZeroUsize::MIN).unwrap());
        let engine = Arc::new(GatedEngine {
            began: Semaphore::new(0),
            let_go: Semaphore::new(0),
        });
        let codec = Arc::clone(RoadmapBinding::new().unwrap().codec());
        let allowance = Arc::new(Allowance::new(Allowance::CLIENT_HELD, 2));
        let calls = EngineCalls::new(
            Arc::clone(&threads),
            Arc::clone(&engine),
            Arc::clone(&codec),
            allowance,
        );

        let john = AccountId::new("u-john-doe");
        let request = RequestId::new("fork-1").unwrap();
        let asked = ForkRequest::new(TreeId::new("t_0000000000000001").unwrap());
        let seed = IdSeed::new(&john, Some(&request), Entropy::new([0; 16]));
        let heads = SourceHeads::new(BTreeMap::new(), BTreeMap::new());
        let read = ForkRead::new(None, heads, &Caller::new(john.clone(), &[]), &seed, &asked);
        let call = Arc::new(ForkCall::new(&codec, asked, read));

        let ceiling = Arc::new(CallCeiling::new(4));
        let place = ceiling.take().unwrap();
        let called = calls.call(&john, &request, call, place);
        let hung_up_while_its_work_ran = tokio::select! {
            _answered = called => false,
            began = engine.began.acquire() => {
                began.unwrap().forget();
                true
            }
        };
        let while_its_work_runs = ceiling.take().is_some();

        engine.let_go.add_permits(1);
        threads.finished().await;
        let once_its_work_ended = ceiling.take().is_some();

        assert_eq!(
            [
                hung_up_while_its_work_ran,
                while_its_work_runs,
                once_its_work_ended
            ],
            [true, false, true]
        );
        assert_eq!(threads.unclaimed(), 1);
    }
}
