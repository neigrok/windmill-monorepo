use std::sync::Arc;

use actions::calls::{CallPlace, PlannedCalls, ServerCalls};
use actions::errors::CallFailure;
use binding::binding::{RoadmapElsewhere, RoadmapProjection};
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::calls::planned::{CallProgress, PlannedAdmits, PlannedCall, PlannedRefusal};
use binding::codec::RecordCodec;
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use domain::ids::{AccountId, RequestId};
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use sync_core::id::AccountId as EngineAccount;
use sync_core::json::Json;
use sync_http::allowance::Allowance;
use sync_http::errors::ShareRefusal;
use sync_postgres::store::PgStore;
use sync_server::admission::result::Admitted;
use sync_server::client::Client;
use sync_server::engine::Engine;
use sync_server::errors::{CallError, EngineRefusal};
use sync_server::ports::call::CallAdmits;
use sync_server::ports::inverse::Inverses;
use sync_server::ports::product::{Commands, Elsewhere, Projection, Rules};
use sync_server::ports::runtime::Runtime;
use sync_server::ports::store::Store;
use sync_server::runtimes::TokioRuntime;
use sync_server::threads::EngineThreads;

// The engine's admitting of one call's admits, under its request where it has one: the work `EngineCalls` runs.
pub trait ToolCalls: Send + Sync + 'static {
    type Storage;

    fn call<A: CallAdmits<Self::Storage>>(
        &self,
        caller: &EngineAccount,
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
        caller: &EngineAccount,
        request: Option<&str>,
        tool: &str,
        args: &Json,
        admits: &A,
    ) -> Result<Admitted, CallError> {
        Engine::call(self, caller, request, tool, args, admits).await
    }
}

// The engine's calls over the service's store and the roadmap's binding, as the service composes them.
pub type ServedCalls = EngineCalls<
    Engine<
        PgStore,
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
        TokioRuntime,
    >,
>;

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

impl<T: ToolCalls> EngineCalls<T> {
    // One call's work on a turn of its caller's share, run on the threads to its end, its caller gone or not.
    pub async fn run_on_turn<A: Send + 'static>(
        &self,
        caller: &EngineAccount,
        work: impl Future<Output = Result<A, CallFailure>> + Send + 'static,
    ) -> Result<A, CallFailure> {
        let share = match self.allowance.share(Client::Account(caller.clone())) {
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

        // The work keeps its turn to its end, as the threads run it on after its caller is gone.
        let called = self.threads.run(async move {
            let _share = share;
            let _turn = turn;
            work.await
        });
        match called.await {
            Ok(answer) => answer,
            Err(refusal) => Err(CallFailure::Unserved(refusal)),
        }
    }
}

impl<T: ToolCalls> ServerCalls for EngineCalls<T> {
    async fn call<B: BuiltCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<B>,
        place: Arc<CallPlace>,
    ) -> Result<CallAnswer<B::Receipt, B::Refusal>, CallFailure> {
        let Ok(engine_caller) = EngineAccount::new(caller.as_str()) else {
            return Err(CallFailure::Caller(caller.clone()));
        };

        let request = request.map(|request| request.as_str().to_owned());
        let engine = Arc::clone(&self.engine);
        let codec = Arc::clone(&self.codec);
        let admitting = engine_caller.clone();
        // A long call keeps its place until its work ends; boxed, as the engine's call state is large.
        let work = Box::pin(async move {
            let _place = place;
            let admits = BuiltAdmits::new(&codec, &*call);
            let args = call.args();
            let admitted = engine.call(&admitting, request.as_deref(), call.tool(), &args, &admits);
            let admitted = admitted.await.map_err(CallFailure::Call)?;
            Ok(admits.answer(&admitted))
        });

        self.run_on_turn(&engine_caller, work).await
    }
}

// An edit holds a worker at most ~2.2 times a push's largest admission; its share keeps an account to half the turns.
impl<T: ToolCalls> PlannedCalls for EngineCalls<T> {
    async fn call<Planned: PlannedCall + 'static>(
        &self,
        caller: &AccountId,
        request: Option<&RequestId>,
        call: Arc<Planned>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        let Ok(engine_caller) = EngineAccount::new(caller.as_str()) else {
            return Err(CallFailure::Caller(caller.clone()));
        };

        let request = request.map(|request| request.as_str().to_owned());
        let engine = Arc::clone(&self.engine);
        let codec = Arc::clone(&self.codec);
        let admitting = engine_caller.clone();
        // Boxed, as the engine's call state is large.
        let work = Box::pin(async move {
            let progress = CallProgress::new();
            let admits = PlannedAdmits::new(&codec, &*call, &progress);
            let tool = call.tool();
            let admitted = engine.call(&admitting, request.as_deref(), tool, call.args(), &admits);
            admits.answer(admitted.await).map_err(CallFailure::from)
        });

        self.run_on_turn(&engine_caller, work).await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::future;
    use std::num::NonZeroUsize;
    use std::pin::pin;

    use actions::calls::CallCeiling;
    use binding::binding::RoadmapBinding;
    use binding::calls::edit::{EditCall, EditedTree};
    use binding::calls::fork::ForkCall;
    use binding::calls::planned::LandedAdmits;
    use binding::errors::{CallRefusal, StoredRefusal};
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
        type Storage = ();

        async fn call<A: CallAdmits<()>>(
            &self,
            _caller: &EngineAccount,
            _request: Option<&str>,
            _tool: &str,
            _args: &Json,
            _admits: &A,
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
        let called = ServerCalls::call(&calls, &john, Some(&request), call, place);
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

    #[tokio::test]
    async fn an_edits_work_holds_its_callers_one_turn_until_it_ends_and_the_next_waits_for_it() {
        let threads = Arc::new(EngineThreads::new(NonZeroUsize::new(2).unwrap()).unwrap());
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
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let edited = EditedTree::new(tree, true, BTreeSet::new());
        let call = Arc::new(EditCall::declined(&codec, "update_nodes", "{}", &edited));

        let first = PlannedCalls::call(&calls, &john, None, Arc::clone(&call));
        let hung_up_while_its_work_ran = tokio::select! {
            _answered = first => false,
            began = engine.began.acquire() => {
                began.unwrap().forget();
                true
            }
        };

        let mut second = pin!(PlannedCalls::call(&calls, &john, None, call));
        let second_answered_at_once = tokio::select! {
            biased;
            _answered = &mut second => true,
            () = future::ready(()) => false,
        };
        let running_while_the_first_runs = threads.running();

        engine.let_go.add_permits(2);
        let second = second.await.unwrap();
        threads.finished().await;

        assert_eq!(
            [hung_up_while_its_work_ran, second_answered_at_once],
            [true, false]
        );
        assert_eq!(running_while_the_first_runs, 1);
        assert_eq!(
            second,
            CallAnswer::Refused(CallRefusal::Own(PlannedRefusal::new(
                StoredRefusal::new("internal", None),
                LandedAdmits::Counted {
                    written: Vec::new(),
                    unwritten: Vec::new()
                }
            )))
        );
    }
}
