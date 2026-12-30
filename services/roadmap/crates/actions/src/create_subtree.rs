use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::create_subtree::{SubtreeCall, SubtreeOpening};
use binding::codec::RecordCodec;
use binding::errors::{CallRefusal, SubtreeRefusal};
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use product_roadmap::branches::Branches;
use product_roadmap::commands::create_subtree::Planting;
use product_roadmap::ids::{TreeId, TreeSeq};
use product_roadmap::plans::create_subtree::{self, NewSubtree, SubtreeCreated};
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::neighbourhood::Reach;
use sync_core::codes::RefusalCode;
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::store::Store;
use sync_server::threads::CallCeiling;

use crate::calls::ServerCalls;
use crate::edits::Sending;
use crate::errors::{CallFailure, EditFailure, EditPart, Resend, SubtreeRefused};

// Gives a step a subtree: the holder read and planned for its refusals, then planted whole by the command.
pub struct CreateSubtree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    entropy: Arc<dyn EntropySource>,
    ceiling: Arc<CallCeiling>,
}

impl<S: Store, C: ServerCalls> CreateSubtree<S, C> {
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

    // Its seed is drawn before the read; a refused plan under a request still calls, so a stored planting answers.
    pub async fn run(
        &self,
        caller: &Caller,
        sending: &Sending,
        holder: TreeId,
        new_subtree: &NewSubtree,
    ) -> Result<SubtreeAnswer, EditFailure> {
        let seed = sending.seed(caller.account(), &*self.entropy);

        let mut read = self.store.read().await?;
        let Some(stored) = StoredTree::find(&self.codec, &mut read, holder).await? else {
            return Err(EditFailure::NoSuchTree(holder));
        };
        if !stored.head().is_readable_by(&caller.reader()) {
            return Err(EditFailure::NoSuchTree(holder));
        }

        let found =
            StoredNeighbourhood::find(&self.codec, &mut read, stored.owner(), holder, Reach::Tree);
        let account = found.await?.into_account();
        drop(read);

        let legend = new_subtree.legend().cloned();
        let planned = create_subtree::plan(&account, caller, &seed, holder, new_subtree);
        let opening = match &planned {
            Ok(planned) => {
                let step = new_subtree.step().clone();
                let root = planned.root();
                SubtreeOpening::Plants(Planting::new(holder, root, step, seed.tree()))
            }
            Err(refused) if sending.request().is_none() => {
                return Err(EditFailure::Plan(refused.clone()));
            }
            Err(_) => SubtreeOpening::Declines {
                holder,
                proposed: seed.tree(),
            },
        };
        let call = Arc::new(SubtreeCall::new(opening, legend, sending.args()));

        let Some(place) = self.ceiling.take() else {
            return Err(EditFailure::Busy(Resend::Same));
        };
        let called = self.calls.call(caller.account(), sending.request(), call, place);
        let failure = match called.await {
            Ok(CallAnswer::Done(planted)) => {
                let subtree = planted.subtree();
                let created = planted.created();
                let placed = match planned {
                    Ok(planned) => planned,
                    Err(refused) => {
                        let stored =
                            SubtreeCreated::stored(&account, holder, new_subtree, subtree, created);
                        stored.ok_or(EditFailure::Plan(refused))?
                    }
                };
                return Ok(SubtreeAnswer::new(
                    placed,
                    subtree,
                    created,
                    planted.holder_seq(),
                ));
            }
            Ok(CallAnswer::Refused(CallRefusal::Own(refusal))) => {
                let step = new_subtree.step().clone();
                let refused = match refusal {
                    SubtreeRefusal::StepOpensATree => SubtreeRefused::StepOpensATree { step },
                    SubtreeRefusal::DepthLimit => SubtreeRefused::DepthLimit {
                        limit: Branches::MAX_DEPTH,
                    },
                    SubtreeRefusal::StepGone => SubtreeRefused::StepGone { step },
                };
                return Err(EditFailure::Subtree(refused));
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
            let holder_scope = self.codec.tree_scope(holder);
            let declined = matches!(
                &failure,
                CallFailure::Call(CallError::Transient(StoreFault::Transient(TransientCause::Declined { scopes })))
                    if scopes.as_slice() == std::slice::from_ref(&holder_scope)
            );
            if declined {
                return Err(EditFailure::Plan(refused));
            }
        }

        match failure {
            CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                Err(EditFailure::Busy(Resend::Same))
            }
            CallFailure::Caller(_) => Err(EditFailure::Call(failure)),
            CallFailure::Call(_) => {
                let legend = new_subtree.legend().map(|_| EditPart::Reached(seed.tree()));
                let writing = [EditPart::Account].into_iter().chain(legend).collect();
                Err(EditFailure::Busy(Resend::after_failure(
                    writing,
                    sending.request(),
                )))
            }
            CallFailure::Declined => unreachable!("a planting's admits decline nothing"),
        }
    }
}

// What a planting answers: where the plan placed it, the subtree the step owns, whether this call planted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtreeAnswer {
    placed: SubtreeCreated,
    subtree: TreeId,
    created: bool,
    parent_seq: TreeSeq,
}

impl SubtreeAnswer {
    pub fn new(
        placed: SubtreeCreated,
        subtree: TreeId,
        created: bool,
        parent_seq: TreeSeq,
    ) -> Self {
        Self {
            placed,
            subtree,
            created,
            parent_seq,
        }
    }

    pub fn placed(&self) -> &SubtreeCreated {
        &self.placed
    }

    pub fn subtree(&self) -> TreeId {
        self.subtree
    }

    pub fn created(&self) -> bool {
        self.created
    }

    pub fn parent_seq(&self) -> TreeSeq {
        self.parent_seq
    }
}
