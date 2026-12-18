use std::sync::Arc;

use actions::calls::{CallPlace, ServerCalls};
use actions::errors::CallFailure;
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::codec::RecordCodec;
use domain::ids::{AccountId, RequestId};
use sync_core::id::AccountId as EngineAccount;
use sync_http::allowance::Allowance;
use sync_http::errors::ShareRefusal;
use sync_server::client::Client;
use sync_server::engine::Engine;
use sync_server::errors::EngineRefusal;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::threads::EngineThreads;

// The engine's server-origin calls, each on a turn of the share the sync doors give its caller: half the threads at most.
pub struct EngineCalls<S, R, C, I, E, P, Rt> {
    threads: Arc<EngineThreads>,
    engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
    codec: Arc<RecordCodec>,
    allowance: Arc<Allowance>,
}

impl<S, R, C, I, E, P, Rt> EngineCalls<S, R, C, I, E, P, Rt> {
    pub fn new(
        threads: Arc<EngineThreads>,
        engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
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

impl<S, R, C, I, E, P, Rt> ServerCalls for EngineCalls<S, R, C, I, E, P, Rt>
where
    S: Store + 'static,
    R: Rules<S::ProductStorage> + 'static,
    C: Commands<S::ProductStorage> + 'static,
    I: Inverses<S::ProductStorage> + 'static,
    E: Elsewhere<S::ProductStorage> + 'static,
    P: Projection<S::ProductStorage> + 'static,
    Rt: Runtime + 'static,
{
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
            let tool = call.tool();
            let admitted = engine.call(&engine_caller, Some(&request), tool, &args, &admits);
            admitted.await.map(|admitted| admits.answer(&admitted))
        });
        match called.await {
            Ok(answer) => answer.map_err(CallFailure::Call),
            Err(refusal) => Err(CallFailure::Unserved(refusal)),
        }
    }
}
