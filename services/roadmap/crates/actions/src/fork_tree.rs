use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use binding::calls::built::CallAnswer;
use binding::calls::fork::ForkCall;
use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::ids::{AccountId, IdSeed, RequestId, TreeId, TreeSeq};
use domain::plans::fork::{self, ForkRead, ForkRequest, Forked, SourceHeads};
use domain::plans::planned::{Caller, Grant};
use sync_server::errors::{CallError, StoreFault, TransientCause};
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::ServerCalls;
use crate::errors::{CallFailure, ForkFailure, StoredFailure};

// How many forks run at once: a quarter of the engine's workers and never less than one, so long calls leave the rest.
pub struct ForkCeiling {
    most: usize,
    running: AtomicUsize,
}

impl ForkCeiling {
    pub fn new(workers: usize) -> ForkCeiling {
        ForkCeiling {
            most: (workers / 4).max(1),
            running: AtomicUsize::new(0),
        }
    }

    pub fn most(&self) -> usize {
        self.most
    }

    // A place for one fork while fewer than `most` run, given back as it is dropped.
    pub fn take(self: &Arc<Self>) -> Option<ForkPlace> {
        let taken = self.running.try_update(Ordering::SeqCst, Ordering::SeqCst, |running| {
            (running < self.most).then_some(running + 1)
        });

        taken.ok().map(|_| ForkPlace {
            ceiling: Arc::clone(self),
        })
    }
}

// One running fork's place under the ceiling.
pub struct ForkPlace {
    ceiling: Arc<ForkCeiling>,
}

impl Drop for ForkPlace {
    fn drop(&mut self) {
        self.ceiling.running.fetch_sub(1, Ordering::SeqCst);
    }
}

// Forks a readable root's branch into the caller's account: read, planned and called again while the source moves.
pub struct ForkTree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
    ceiling: Arc<ForkCeiling>,
}

impl<S: Store, C: ServerCalls> ForkTree<S, C> {
    pub const ATTEMPTS: usize = 3;

    pub fn new(
        store: Arc<S>,
        calls: C,
        codec: Arc<RecordCodec>,
        ceiling: Arc<ForkCeiling>,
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

        let Some(_place) = self.ceiling.take() else {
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

            let failure = match self.calls.call(caller, request, Arc::new(call)).await {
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
                StoreFault::Transient(TransientCause::Moved { scopes })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ceiling_holds_a_quarter_of_the_workers_and_one_at_least_and_frees_a_place_as_its_fork_ends()
     {
        let eight = Arc::new(ForkCeiling::new(8));
        let three = Arc::new(ForkCeiling::new(3));

        let taken_of_eight =
            [eight.take(), eight.take(), eight.take()].map(|place| place.is_some());
        let freed = eight.take().is_some();
        let taken_of_three = [three.take(), three.take()].map(|place| place.is_some());

        assert_eq!([eight.most(), three.most()], [2, 1]);
        assert_eq!(taken_of_eight, [true, true, false]);
        assert!(freed);
        assert_eq!(taken_of_three, [true, false]);
    }
}
