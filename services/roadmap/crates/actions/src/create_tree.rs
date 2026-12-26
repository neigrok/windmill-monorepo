use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::create_tree::{RoadmapCall, RoadmapOpening};
use binding::codec::RecordCodec;
use binding::errors::{CallRefusal, RoadmapRefusal};
use binding::stored_account::StoredAccount;
use binding::stored_neighbourhood::StoredNeighbourhood;
use product_roadmap::errors::PlanError;
use product_roadmap::plans::create_tree::{self, NewTree, TreeCreated};
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::neighbourhood::Reach;
use sync_core::codes::RefusalCode;
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::store::Store;
use sync_server::threads::CallCeiling;

use crate::calls::ServerCalls;
use crate::edits::Sending;
use crate::errors::{CallFailure, EditFailure, Resend};

// Makes a top-level roadmap of the caller's: planned on what holds its id and on his folders, founded by one command.
pub struct CreateTree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    entropy: Arc<dyn EntropySource>,
    ceiling: Arc<CallCeiling>,
}

impl<S: Store, C: ServerCalls> CreateTree<S, C> {
    pub fn new(
        store: Arc<S>,
        calls: C,
        codec: Arc<RecordCodec>,
        entropy: Arc<dyn EntropySource>,
        ceiling: Arc<CallCeiling>,
    ) -> Self {
        Self {
            store,
            calls,
            codec,
            entropy,
            ceiling,
        }
    }

    // Its seed is drawn before the read; a refused plan under a request still calls, so a stored founding answers.
    pub async fn run(
        &self,
        caller: &Caller,
        sending: &Sending,
        new_tree: &NewTree,
    ) -> Result<TreeCreated, EditFailure> {
        let seed = sending.seed(caller.account(), &*self.entropy);

        let Some(owner) = self.codec.engine_account(caller.account()) else {
            return Err(EditFailure::Call(CallFailure::Caller(
                caller.account().clone(),
            )));
        };

        let mut read = self.store.read().await?;
        let found =
            StoredNeighbourhood::find(&self.codec, &mut read, &owner, seed.tree(), Reach::Tree);
        let taken = found.await?.into_account();
        let folders = StoredAccount::find_folders(&self.codec, &mut read, &owner).await?;
        let account = taken.with_folders(folders);
        drop(read);

        let planned = create_tree::plan(&account, caller, &seed, new_tree);
        let opening = match &planned {
            Ok(founding) => RoadmapOpening::Founds(founding.clone()),
            Err(refused) if sending.request().is_none() => {
                return Err(EditFailure::Plan(refused.clone()));
            }
            Err(_) => RoadmapOpening::Declines {
                owner: owner.clone(),
            },
        };
        let call = Arc::new(RoadmapCall::new(opening, sending.args()));

        let Some(place) = self.ceiling.take() else {
            return Err(EditFailure::Busy(Resend::Same));
        };
        let called = self.calls.call(caller.account(), sending.request(), call, place);
        let failure = match called.await {
            Ok(CallAnswer::Done(tree)) => {
                return Ok(TreeCreated::new(tree, new_tree.legend().clone()));
            }
            Ok(CallAnswer::Refused(CallRefusal::Own(RoadmapRefusal::IdTaken))) => {
                let tree = seed.tree();
                return Err(EditFailure::Plan(PlanError::TreeIdTaken { tree }));
            }
            Ok(CallAnswer::Refused(CallRefusal::RequestConflict)) => {
                return Err(EditFailure::RequestConflict);
            }
            Ok(CallAnswer::Refused(CallRefusal::RequestRunning)) => {
                return Err(EditFailure::Busy(Resend::Running));
            }
            Ok(CallAnswer::Refused(CallRefusal::TooLarge)) => {
                let code = RefusalCode::TooLarge.name().into();
                return Err(EditFailure::Refused { code });
            }
            Ok(CallAnswer::Undecoded { code: Some(code) }) => {
                return Err(EditFailure::Refused { code });
            }
            Ok(CallAnswer::Undecoded { code: None }) => {
                return Err(EditFailure::Unanswered { code: None });
            }
            Err(failure) => failure,
        };

        // A refused plan's call declines where its request stored nothing: the plan's refusal answers it.
        if let Err(refused) = planned {
            let account_scope = self.codec.account_scope(&owner);
            let declined = matches!(
                &failure,
                CallFailure::Call(CallError::Transient(StoreFault::Transient(TransientCause::Declined { scopes })))
                    if scopes.as_slice() == std::slice::from_ref(&account_scope)
            );
            if declined {
                return Err(EditFailure::Plan(refused));
            }
        }

        // One admit founds the roadmap whole: a failure after it began may have written all of it, never a part.
        match failure {
            CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                Err(EditFailure::Busy(Resend::Same))
            }
            CallFailure::Caller(_) => Err(EditFailure::Call(failure)),
            CallFailure::Call(_) => Err(EditFailure::Busy(Resend::Uncertain)),
            CallFailure::Declined => unreachable!("a founding's one admit declines nothing"),
        }
    }
}
