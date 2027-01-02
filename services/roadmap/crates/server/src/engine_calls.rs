use std::sync::Arc;

use actions::calls::{PlannedCalls, ServerCalls};
use actions::errors::CallFailure;
use binding::binding::RoadmapProjection;
use binding::calls::built::{BuiltAdmits, BuiltCall, CallAnswer};
use binding::calls::planned::{CallProgress, PlannedAdmits, PlannedCall, PlannedRefusal};
use binding::codec::RecordCodec;
use binding::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use binding::rules::RoadmapRules;
use product_roadmap::ids::RequestId;
use product_roadmap::plans::planned::Caller;
use service_shell::engine::calls::ToolCalls;
use service_shell::engine::turns::AccountTurns;
use service_shell::errors::Unturned;
use service_shell::host::HostEngine;
use storage::activity::PgActivity;
use storage::batch::PgBatchWriter;
use storage::forks::PgForks;
use sync_core::id::AccountId as EngineAccount;
use sync_server::ports::product::NothingElsewhere;
use sync_server::threads::CallPlace;

// The engine's calls over the service's store and the roadmap's binding, as the service composes them.
pub type ServedCalls = EngineCalls<
    HostEngine<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        NothingElsewhere,
        RoadmapProjection<PgActivity, PgForks, PgBatchWriter>,
    >,
>;

// The engine's server-origin calls, each on a turn of its caller's share.
pub struct EngineCalls<T> {
    turns: AccountTurns,
    engine: Arc<T>,
    codec: Arc<RecordCodec>,
}

impl<T> EngineCalls<T> {
    pub fn new(turns: AccountTurns, engine: Arc<T>, codec: Arc<RecordCodec>) -> Self {
        Self {
            turns,
            engine,
            codec,
        }
    }
}

impl<T: ToolCalls> EngineCalls<T> {
    // One call's work, run to its end on the engine's threads, its caller gone or not.
    pub async fn run_on_turn<A: Send + 'static>(
        &self,
        caller: &EngineAccount,
        work: impl Future<Output = Result<A, CallFailure>> + Send + 'static,
    ) -> Result<A, CallFailure> {
        match self.turns.run(caller, work).await {
            Ok(answered) => answered,
            Err(Unturned::Exchanges { most }) => Err(CallFailure::Exchanges { most }),
            Err(Unturned::Threads(refusal)) => Err(CallFailure::Unserved(refusal)),
        }
    }
}

impl<T: ToolCalls> ServerCalls for EngineCalls<T> {
    async fn call<B: BuiltCall + 'static>(
        &self,
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<B>,
        place: Arc<CallPlace>,
    ) -> Result<CallAnswer<B::Receipt, B::Refusal>, CallFailure> {
        let Ok(engine_caller) = EngineAccount::new(caller.account().as_str()) else {
            return Err(CallFailure::Caller(caller.account().clone()));
        };

        let request = request.map(|request| request.as_str().to_owned());
        let engine = Arc::clone(&self.engine);
        let codec = Arc::clone(&self.codec);
        let admitting = engine_caller.clone();
        let agent = caller.agent().cloned();
        // A long call keeps its place until its work ends; boxed, as the engine's call state is large.
        let work = Box::pin(async move {
            let _place = place;
            let admits = BuiltAdmits::new(&codec, &*call, agent.as_ref());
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
        caller: &Caller,
        request: Option<&RequestId>,
        call: Arc<Planned>,
    ) -> Result<CallAnswer<String, PlannedRefusal>, CallFailure> {
        let Ok(engine_caller) = EngineAccount::new(caller.account().as_str()) else {
            return Err(CallFailure::Caller(caller.account().clone()));
        };

        let request = request.map(|request| request.as_str().to_owned());
        let engine = Arc::clone(&self.engine);
        let codec = Arc::clone(&self.codec);
        let admitting = engine_caller.clone();
        let agent = caller.agent().cloned();
        // Boxed, as the engine's call state is large.
        let work = Box::pin(async move {
            let progress = CallProgress::new();
            let admits = PlannedAdmits::new(&codec, &*call, &progress, agent.as_ref());
            let tool = call.tool();
            let admitted = engine.call(&admitting, request.as_deref(), tool, call.args(), &admits);
            admits.answer(admitted.await).map_err(CallFailure::from)
        });

        self.run_on_turn(&engine_caller, work).await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future;
    use std::num::NonZeroUsize;
    use std::pin::pin;

    use binding::binding::RoadmapBinding;
    use binding::calls::edit::EditCall;
    use binding::calls::fork::ForkCall;
    use binding::calls::planned::LandedAdmits;
    use binding::errors::{CallRefusal, StoredRefusal};
    use product_roadmap::ids::{AccountId, Entropy, IdSeed, TreeId};
    use product_roadmap::plans::fork::{ForkRead, ForkRequest, SourceHeads};
    use sync_core::codes::RefusalCode;
    use sync_core::json::Json;
    use sync_http::allowance::Allowance;
    use sync_server::admission::result::{Admitted, IntentResult};
    use sync_server::errors::CallError;
    use sync_server::ports::call::CallAdmits;
    use sync_server::refusal::Refusal;
    use sync_server::threads::{CallCeiling, EngineThreads};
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
            AccountTurns::new(Arc::clone(&threads), allowance),
            Arc::clone(&engine),
            Arc::clone(&codec),
        );

        let john = AccountId::new("u-john-doe");
        let request = RequestId::new("fork-1").unwrap();
        let asked = ForkRequest::new(TreeId::new("t_0000000000000001").unwrap());
        let seed = IdSeed::new(&john, Some(&request), Entropy::new([0; 16]));
        let heads = SourceHeads::new(BTreeMap::new(), BTreeMap::new());
        let john = Caller::new(john, &[]);
        let read = ForkRead::new(None, heads, &john, &seed, &asked);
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
            AccountTurns::new(Arc::clone(&threads), allowance),
            Arc::clone(&engine),
            Arc::clone(&codec),
        );

        let john = Caller::new(AccountId::new("u-john-doe"), &[]);
        let call = Arc::new(EditCall::declined("update_nodes", "{}"));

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
