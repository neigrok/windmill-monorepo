use std::future::Future;
use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::edit::{EditCall, EditedTree};
use binding::calls::planned::{CallPlan, PlannedCall, ReadHeads};
use binding::codec::RecordCodec;
use binding::stored_marks::StoredMarks;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use domain::plans::planned::Caller;
use domain::reads::neighbourhood::{Neighbourhood, Reach};
use sync_server::ports::store::Store;

use crate::calls::PlannedCalls;
use crate::edits::{Edits, Landed, Replies, Sending, TreeEdit};
use crate::errors::{CallFailure, EditFailure, Resend};

// Edits one tree: read once, planned, called pinned to the heads it read, `ATTEMPTS` plans at most.
pub struct EditTree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
}

impl<S: Store, C: PlannedCalls> EditTree<S, C> {
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, calls: C, codec: Arc<RecordCodec>) -> Self {
        Self {
            store,
            calls,
            codec,
        }
    }

    // A reader plans on his own marks; a refused plan under a request still calls, so a stored reply answers.
    pub async fn run<E: TreeEdit, P: Replies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> Result<String, EditFailure> {
        let tree = edit.tree();
        let opening = edit.opening();

        let mut attempt = 1;
        loop {
            let mut read = self.store.read().await?;
            let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
                return Err(EditFailure::NoSuchTree(tree));
            };
            if !stored.head().is_readable_by(&caller.reader()) {
                return Err(EditFailure::NoSuchTree(tree));
            }

            let owned = stored.head().owner() == caller.account();
            let edited = EditedTree::new(tree, owned, opening.clone());

            let unread = Neighbourhood::new(stored.head().owner().clone(), tree, Reach::Tree);
            let unread = unread.with_opening(&opening);
            let found =
                StoredNeighbourhood::find_waves(&self.codec, &mut read, stored.owner(), unread);
            let around = found.await?.into_account();

            let account = match owned {
                true => around,
                false => {
                    let own = StoredMarks::find(&self.codec, &mut read, caller.account(), tree);
                    around.with_marks(tree, own.await?.into_marks())
                }
            };

            let pinned = edited.read_scopes(&self.codec, caller.account());
            let heads = ReadHeads::find(&mut read, &pinned).await?;
            drop(read);

            let read_at = stored.head().seq();
            let planned = match sending.expected_seq() {
                Some(expected) if expected != read_at => Err(EditFailure::SeqConflict {
                    expected,
                    current: read_at,
                }),
                Some(_) | None => edit.plan(account, caller).map_err(EditFailure::Plan),
            };

            let (call, refused) = match planned {
                Ok(planned) if sending.dry_run() => {
                    return Ok(replies.reply(planned.receipt(), Landed::DryRun(read_at)));
                }
                Ok(planned) => {
                    let landing = CallPlan::landing_seq(tree, read_at, planned.writes());
                    let reply = replies.reply(planned.receipt(), Landed::Written(landing));
                    let writes = planned.writes();
                    let call = EditCall::new(
                        &self.codec,
                        E::CALL,
                        sending.args(),
                        &edited,
                        heads,
                        writes,
                        reply,
                    );
                    (call, None)
                }
                Err(refused) if sending.dry_run() || sending.request().is_none() => {
                    return Err(refused);
                }
                Err(refused) => {
                    let call = EditCall::declined(&self.codec, E::CALL, sending.args(), &edited);
                    (call, Some(refused))
                }
            };
            let call = Arc::new(call);

            let called = self.calls.call(caller.account(), sending.request(), Arc::clone(&call));
            let failure = match called.await {
                Ok(CallAnswer::Done(reply)) => return Ok(reply),
                Ok(CallAnswer::Refused(refusal)) => return Err(EditFailure::engine(tree, refusal)),
                Ok(CallAnswer::Undecoded { code }) => return Err(EditFailure::Unanswered { code }),
                Err(failure) => failure,
            };

            match failure {
                CallFailure::Declined => {}
                CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                    return Err(EditFailure::Busy(Resend::Same));
                }
                CallFailure::Caller(_) => return Err(EditFailure::Call(failure)),
                CallFailure::Call(_) => {
                    let resend = match (call.plan().writing_admits(), sending.request()) {
                        (0, _) => Resend::Same,
                        (1, _) => Resend::Uncertain,
                        (_, Some(_)) => Resend::Finish,
                        (_, None) => Resend::AfterReading,
                    };
                    return Err(EditFailure::Busy(resend));
                }
            }

            if let Some(refused) = refused {
                return Err(refused);
            }
            if attempt == Self::ATTEMPTS {
                return Err(EditFailure::Busy(Resend::Same));
            }
            attempt += 1;
        }
    }
}

impl<S: Store, C: PlannedCalls> Edits for EditTree<S, C> {
    fn edit<E: TreeEdit, P: Replies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> impl Future<Output = Result<String, EditFailure>> + Send {
        self.run(caller, sending, edit, replies)
    }
}
