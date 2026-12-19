use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::create_subtree::SubtreeCall;
use binding::codec::RecordCodec;
use binding::errors::{CallRefusal, SubtreeRefusal};
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use domain::branches::Branches;
use domain::commands::create_subtree::Planting;
use domain::ids::{Entropy, IdSeed, TreeId, TreeSeq};
use domain::plans::create_subtree::{self, NewSubtree, SubtreeCreated};
use domain::plans::planned::Caller;
use domain::reads::neighbourhood::Reach;
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::store::Store;
use sync_server::refusal::RefusalCode;

use crate::calls::{CallCeiling, ServerCalls};
use crate::edits::Sending;
use crate::errors::{CallFailure, EditFailure, Resend, SubtreeRefused};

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

    // The proposed id is drawn before the read, whatever the call answers; what the command did decides `created`.
    pub async fn run(
        &self,
        caller: &Caller,
        sending: &Sending,
        holder: TreeId,
        new_subtree: &NewSubtree,
    ) -> Result<SubtreeAnswer, EditFailure> {
        let mut drawn = [0; 16];
        self.entropy.fill(&mut drawn);
        let seed = IdSeed::new(caller.account(), sending.request(), Entropy::new(drawn));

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

        let planned = create_subtree::plan(account, caller, &seed, holder, new_subtree)?;
        let placed = planned.receipt().clone();

        let planting = Planting::new(
            holder,
            placed.root(),
            new_subtree.step().clone(),
            seed.tree(),
        );
        let legend = new_subtree.legend().cloned();
        let call = Arc::new(SubtreeCall::new(planting, legend, sending.args()));

        let Some(place) = self.ceiling.take() else {
            return Err(EditFailure::Busy(Resend::Same));
        };
        let called = self.calls.call(caller.account(), sending.request(), call, place);
        let failure = match called.await {
            Ok(CallAnswer::Done(planted)) => {
                let subtree = planted.subtree();
                let holder_seq = planted.holder_seq();
                return Ok(SubtreeAnswer::new(
                    placed,
                    subtree,
                    planted.created(),
                    holder_seq,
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

        match failure {
            CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                Err(EditFailure::Busy(Resend::Same))
            }
            CallFailure::Caller(_) => Err(EditFailure::Call(failure)),
            CallFailure::Call(_) => {
                let writing = match new_subtree.legend() {
                    Some(_) => 2,
                    None => 1,
                };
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
