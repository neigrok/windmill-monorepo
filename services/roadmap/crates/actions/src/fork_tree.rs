use std::collections::BTreeMap;
use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::fork::ForkCall;
use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use product_roadmap::ids::{AccountId, IdSeed, RequestId, TreeId, TreeSeq};
use product_roadmap::plans::fork::{self, ForkRead, ForkRequest, Forked, SourceHeads};
use product_roadmap::plans::planned::{Caller, Grant};
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::threads::CallCeiling;

use crate::calls::ServerCalls;
use crate::errors::{CallFailure, ForkFailure, StoredFailure};

// Forks a readable root's branch into the caller's account: read, planned and called again while the source moves.
pub struct ForkTree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    ceiling: Arc<CallCeiling>,
}

impl<S: Store, C: ServerCalls> ForkTree<S, C> {
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        calls: C,
        codec: Arc<RecordCodec>,
        ceiling: Arc<CallCeiling>,
    ) -> Self {
        Self {
            store,
            calls,
            codec,
            ceiling,
        }
    }

    // A read that refuses still calls, so a request whose opening stood ends `source-moved`; a fresh one opens nothing.
    pub async fn run(
        &self,
        caller: &AccountId,
        grants: &[Grant],
        request: &RequestId,
        asked: &ForkRequest,
    ) -> Result<Forked, ForkFailure> {
        let forker = Caller::new(caller.clone(), grants);
        fork::require_write(&forker)?;

        let Some(place) = self.ceiling.take() else {
            return Err(ForkFailure::Crowded {
                most: self.ceiling.most(),
            });
        };

        let seed = IdSeed::Request {
            caller: caller.clone(),
            request: request.clone(),
        };
        let source_scope = self.codec.tree_scope(asked.source());

        let mut attempt = 1;
        loop {
            let mut read = self.store.read().await?;
            let source_heads = read.find_scopes(std::slice::from_ref(&source_scope)).await?;

            let source = match source_heads.first() {
                Some(head) => {
                    let found = StoredAccount::find(
                        &self.codec,
                        &mut read,
                        head.owner(),
                        AccountRead::Roadmaps,
                    );
                    Some(found.await?.into_account())
                }
                None => None,
            };

            let branch: Vec<TreeId> = source
                .iter()
                .flat_map(|account| account.branch(asked.source()).into_keys())
                .collect();
            let tree_scopes: Vec<_> =
                branch.iter().map(|&tree| self.codec.tree_scope(tree)).collect();

            let owner = source_heads.first().map(|head| head.owner());
            let overlay_scopes: Vec<_> = owner
                .iter()
                .flat_map(|&owner| branch.iter().map(|&tree| self.codec.overlay_scope(owner, tree)))
                .collect();

            let scopes = [tree_scopes.as_slice(), overlay_scopes.as_slice()].concat();
            let found = read.find_scopes(&scopes).await?;
            drop(read);

            let seqs = |scopes: &[_]| -> BTreeMap<TreeId, TreeSeq> {
                let scoped = branch.iter().zip(scopes);
                let held = scoped.filter_map(|(&tree, scope)| {
                    let head = found.iter().find(|head| head.key() == scope)?;
                    Some((tree, TreeSeq::new(head.seq().get())))
                });
                held.collect()
            };
            let heads = SourceHeads::new(seqs(&tree_scopes), seqs(&overlay_scopes));

            let fork_read = ForkRead::new(source.as_ref(), heads, &forker, &seed, asked);
            let refused = fork_read.planned().err().cloned();
            let call = ForkCall::new(&self.codec, asked.clone(), fork_read);

            let called =
                self.calls.call(&forker, Some(request), Arc::new(call), Arc::clone(&place));
            let failure = match called.await {
                Ok(CallAnswer::Done(forked)) => return Ok(forked),
                Ok(CallAnswer::Refused(refusal)) => return Err(ForkFailure::Refused(refusal)),
                Ok(CallAnswer::Undecoded { code }) => {
                    let failure = StoredFailure::new(request.clone(), code.as_deref());
                    return Err(ForkFailure::Stored(failure));
                }
                Err(failure) => failure,
            };

            let CallFailure::Call(CallError::Transient(fault)) = &failure else {
                return Err(ForkFailure::Call(failure));
            };
            let declined = matches!(
                fault,
                StoreFault::Transient(TransientCause::Declined { scopes })
                    if scopes.as_slice() == std::slice::from_ref(&source_scope)
            );
            if let Some(refusal) = refused.filter(|_| declined) {
                return Err(ForkFailure::from(refusal));
            }

            if attempt == Self::ATTEMPTS {
                return Err(ForkFailure::Call(failure));
            }
            attempt += 1;
        }
    }
}
