use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::edit::{EditCall, EditedTree};
use binding::calls::planned::{CallPlan, PlannedCall, ReadHeads};
use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use binding::stored_marks::StoredMarks;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use domain::plans::planned::Caller;
use domain::reads::neighbourhood::{Neighbourhood, Reach};
use sync_server::ports::store::Store;

use crate::calls::PlannedCalls;
use crate::edits::{EditRead, Landed, Replies, Sending, TreeEdit};
use crate::errors::{CallFailure, EditFailure, EditPart, Resend};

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

            let reach = match E::READ {
                EditRead::Tree | EditRead::TreeAndFolders => Reach::Tree,
                EditRead::CountingRoots => Reach::CountingRoots,
            };
            let unread = Neighbourhood::new(stored.head().owner().clone(), tree, reach);
            let unread = unread.with_opening(&opening);
            let found =
                StoredNeighbourhood::find_waves(&self.codec, &mut read, stored.owner(), unread);
            let around = found.await?.into_account();

            let around = match E::READ {
                EditRead::Tree | EditRead::CountingRoots => around,
                EditRead::TreeAndFolders => {
                    let folders =
                        StoredAccount::find_folders(&self.codec, &mut read, stored.owner());
                    around.with_folders(folders.await?)
                }
            };
            let account = match owned {
                true => around,
                false => {
                    let own = StoredMarks::find(&self.codec, &mut read, caller.account(), tree);
                    around.with_marks(tree, own.await?.into_marks())
                }
            };

            let read_at = stored.head().seq();
            let planned = match sending.expected_seq() {
                Some(expected) if expected != read_at => Err(EditFailure::SeqConflict {
                    expected,
                    current: read_at,
                }),
                Some(_) | None => edit.plan(account, caller).map_err(EditFailure::Plan),
            };

            // The plan's writes name the trees whose heads the call pins, read in the snapshot the plan read.
            let heads = match &planned {
                Ok(planned) if !sending.dry_run() => {
                    let pinned = edited.read_scopes(&self.codec, caller.account(), planned);
                    ReadHeads::find(&mut read, &pinned).await?
                }
                Ok(_) | Err(_) => ReadHeads::default(),
            };
            drop(read);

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
                Ok(CallAnswer::Refused(refusal)) => {
                    return Err(EditFailure::engine(Some(tree), refusal));
                }
                Ok(CallAnswer::Undecoded { code }) => return Err(EditFailure::Unanswered { code }),
                Err(failure) => failure,
            };

            match failure {
                CallFailure::Declined => {}
                CallFailure::Unserved(_) | CallFailure::Exchanges { .. } => {
                    return Err(EditFailure::Busy(Resend::unwritten(sending.request())));
                }
                CallFailure::Caller(_) => return Err(EditFailure::Call(failure)),
                CallFailure::Call(_) => {
                    let parts = call.plan().writing_parts(&self.codec);
                    let writing =
                        parts.iter().map(|part| EditPart::new(Some(tree), part)).collect();
                    return Err(EditFailure::Busy(Resend::after_failure(
                        writing,
                        sending.request(),
                    )));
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
