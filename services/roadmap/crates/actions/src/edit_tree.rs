use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::edit::{EditCall, EditedTree};
use binding::calls::planned::{CallPlan, PlannedCall, ReadHeads};
use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use binding::stored_marks::StoredMarks;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use product_roadmap::plans::planned::Caller;
use product_roadmap::reads::neighbourhood::{Neighbourhood, Reach};
use sync_server::ports::store::Store;

use crate::calls::PlannedCalls;
use crate::edits::{EditRead, Landed, Replies, Sending, TreeEdit};
use crate::errors::{CallFailure, EditFailure, EditPart};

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

    // A reader plans on his own marks, and a tree gone since its request landed refuses as a plan does.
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
            let stored = StoredTree::find(&self.codec, &mut read, tree).await?;
            let readable = stored.filter(|stored| stored.head().is_readable_by(&caller.reader()));
            let Some(stored) = readable else {
                drop(read);
                return self
                    .answer_refused(caller, sending, edit, EditFailure::NoSuchTree(tree))
                    .await;
            };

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

            let planned = match planned {
                Ok(planned) => planned,
                Err(refused) => {
                    drop(read);
                    return self.answer_refused(caller, sending, edit, refused).await;
                }
            };
            if sending.dry_run() {
                return Ok(replies.reply(planned.receipt(), Landed::DryRun(read_at)));
            }

            // The plan's writes name the trees whose heads the call pins, read in the snapshot the plan read.
            let pinned = edited.read_scopes(&self.codec, caller.account(), &planned);
            let heads = ReadHeads::find(&mut read, &pinned).await?;
            drop(read);

            let landing = CallPlan::landing_seq(tree, read_at, planned.writes());
            let reply = replies.reply(planned.receipt(), Landed::Written(landing));
            let call = Arc::new(EditCall::new(
                &self.codec,
                E::CALL,
                sending.args(),
                &edited,
                heads,
                planned.writes(),
                reply,
            ));

            let called = self.calls.call(caller.account(), sending.request(), Arc::clone(&call));
            match called.await {
                Ok(CallAnswer::Done(reply)) => return Ok(reply),
                Ok(CallAnswer::Refused(refusal)) => {
                    return Err(EditFailure::engine(Some(tree), refusal));
                }
                Ok(CallAnswer::Undecoded { code }) => return Err(EditFailure::Unanswered { code }),
                Err(CallFailure::Declined) if attempt < Self::ATTEMPTS => attempt += 1,
                Err(failure) => {
                    let parts = call.plan().writing_parts(&self.codec);
                    let writing =
                        parts.iter().map(|part| EditPart::new(Some(tree), part)).collect();
                    return Err(EditFailure::failed_call(
                        failure,
                        writing,
                        sending.request(),
                    ));
                }
            }
        }
    }

    // A refused edit under a request still calls: a stored reply answers first, a refusal stored of a gone tree as gone.
    pub async fn answer_refused<E: TreeEdit>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        refused: EditFailure,
    ) -> Result<String, EditFailure> {
        if sending.dry_run() || sending.request().is_none() {
            return Err(refused);
        }

        let call = Arc::new(EditCall::declined(E::CALL, sending.args()));
        match self.calls.call(caller.account(), sending.request(), call).await {
            Ok(CallAnswer::Done(reply)) => Ok(reply),
            Ok(CallAnswer::Refused(refusal)) => {
                let stored = EditFailure::engine(Some(edit.tree()), refusal);
                match (stored, refused) {
                    (EditFailure::RefusedEarlier { .. }, gone @ EditFailure::NoSuchTree(_)) => {
                        Err(gone)
                    }
                    (stored, _) => Err(stored),
                }
            }
            Ok(CallAnswer::Undecoded { code }) => Err(EditFailure::Unanswered { code }),
            Err(CallFailure::Declined) => Err(refused),
            Err(failure) => Err(EditFailure::failed_call(
                failure,
                Vec::new(),
                sending.request(),
            )),
        }
    }
}
