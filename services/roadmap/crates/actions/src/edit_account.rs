use std::sync::Arc;

use binding::calls::account::AccountCall;
use binding::calls::built::CallAnswer;
use binding::calls::planned::{PlannedCall, ReadHeads};
use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::ids::{Entropy, IdSeed};
use domain::plans::planned::Caller;
use sync_server::ports::clock::Entropy as EntropySource;
use sync_server::ports::store::Store;

use crate::calls::PlannedCalls;
use crate::edits::{AccountEdit, AccountReplies, Sending};
use crate::errors::{CallFailure, EditFailure, Resend};

// Edits the caller's own account: one seed drawn, the account read whole and planned, `ATTEMPTS` plans at most.
pub struct EditAccount<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    entropy: Arc<dyn EntropySource>,
}

impl<S: Store, C: PlannedCalls> EditAccount<S, C> {
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        calls: C,
        codec: Arc<RecordCodec>,
        entropy: Arc<dyn EntropySource>,
    ) -> Self {
        Self {
            store,
            calls,
            codec,
            entropy,
        }
    }

    // Every send draws its seed before it reads, whatever it answers; a plan made again keeps the ids it minted.
    pub async fn run<E: AccountEdit, P: AccountReplies<E::Receipt>>(
        &self,
        caller: &Caller,
        sending: &Sending,
        edit: &E,
        replies: &P,
    ) -> Result<String, EditFailure> {
        let mut drawn = [0; 16];
        self.entropy.fill(&mut drawn);
        let seed = IdSeed::new(caller.account(), sending.request(), Entropy::new(drawn));

        let Some(owner) = self.codec.engine_account(caller.account()) else {
            return Err(EditFailure::Call(CallFailure::Caller(
                caller.account().clone(),
            )));
        };

        let mut attempt = 1;
        loop {
            let mut read = self.store.read().await?;
            let found = StoredAccount::find(
                &self.codec,
                &mut read,
                &owner,
                AccountRead::RoadmapsAndFolders,
            );
            let account = found.await?.into_account();

            let planned = edit.plan(account, caller, &seed);
            let heads = match &planned {
                Ok(planned) => {
                    let pinned =
                        AccountCall::read_scopes(&self.codec, caller.account(), planned.writes());
                    ReadHeads::find(&mut read, &pinned).await?
                }
                Err(_) => ReadHeads::default(),
            };
            drop(read);

            let (call, refused) = match planned {
                Ok(planned) => {
                    let reply = replies.reply(planned.receipt());
                    let writes = planned.writes();
                    let call = AccountCall::new(
                        &self.codec,
                        E::CALL,
                        sending.args(),
                        heads,
                        writes,
                        reply,
                    );
                    (call, None)
                }
                Err(refused) if sending.request().is_none() => {
                    return Err(EditFailure::Plan(refused));
                }
                Err(refused) => (
                    AccountCall::declined(E::CALL, sending.args()),
                    Some(refused),
                ),
            };
            let call = Arc::new(call);

            let called = self.calls.call(caller.account(), sending.request(), Arc::clone(&call));
            let failure = match called.await {
                Ok(CallAnswer::Done(reply)) => return Ok(reply),
                Ok(CallAnswer::Refused(refusal)) => return Err(EditFailure::engine(None, refusal)),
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
                    let writing = call.plan().writing_admits();
                    return Err(EditFailure::Busy(Resend::after_failure(
                        writing,
                        sending.request(),
                    )));
                }
            }

            if let Some(refused) = refused {
                return Err(EditFailure::Plan(refused));
            }
            if attempt == Self::ATTEMPTS {
                return Err(EditFailure::Busy(Resend::Same));
            }
            attempt += 1;
        }
    }
}
