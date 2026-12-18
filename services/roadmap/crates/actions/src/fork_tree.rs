use std::sync::Arc;

use binding::calls::built::CallAnswer;
use binding::calls::fork::ForkCall;
use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use domain::errors::ForkError;
use domain::ids::{AccountId, Entropy, IdSeed, RequestId};
use domain::plans::fork::{self, ForkRequest, Forked};
use domain::plans::planned::Grant;
use sync_server::errors::CallError;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::calls::ServerCalls;
use crate::errors::{CallFailure, ForkFailure};

// Forks a readable root's branch into the caller's account, read, planned and called again while the source moves.
pub struct ForkTree<S, C> {
    store: Arc<S>,
    calls: C,
    codec: Arc<RecordCodec>,
}

impl<S: Store, C: ServerCalls> ForkTree<S, C> {
    pub const ATTEMPTS: usize = 3;

    pub fn new(store: Arc<S>, calls: C, codec: Arc<RecordCodec>) -> Self {
        Self {
            store,
            calls,
            codec,
        }
    }

    pub async fn run(
        &self,
        caller: &AccountId,
        grants: &[Grant],
        request: Option<&RequestId>,
        entropy: Entropy,
        asked: &ForkRequest,
    ) -> Result<Forked, ForkFailure> {
        let seed = IdSeed::new(caller, request, entropy);

        let mut attempt = 1;
        loop {
            let mut read = self.store.read().await?;
            let source_scope = self.codec.tree_scope(asked.source());
            let Some(source_head) = read.find_scopes(&[source_scope]).await?.into_iter().next()
            else {
                let tree = asked.source();
                return Err(ForkFailure::from(ForkError::NoSuchTree { tree }));
            };
            let owner = source_head.owner().clone();
            let stored = StoredAccount::find(&self.codec, &mut read, &owner, AccountRead::Roadmaps);
            let source = stored.await?.into_account();
            let branch = source.branch(asked.source());
            let scopes: Vec<_> = branch.keys().map(|&tree| self.codec.tree_scope(tree)).collect();
            let heads = read.find_scopes(&scopes).await?;
            drop(read);

            let planned = fork::plan(&source, caller, grants, &seed, asked)?;
            let call = ForkCall::new(&self.codec, &source, caller, &heads, asked.clone(), planned);

            let answer = match self.calls.call(caller, request, Arc::new(call)).await {
                Ok(answer) => answer,
                Err(CallFailure::Call(CallError::Transient(_))) if attempt < Self::ATTEMPTS => {
                    attempt += 1;
                    continue;
                }
                Err(failure) => return Err(ForkFailure::Call(failure)),
            };

            return match answer {
                CallAnswer::Done(forked) => Ok(forked),
                CallAnswer::Refused(refusal) => Err(ForkFailure::Refused(refusal)),
                CallAnswer::Unread(unread) => Err(ForkFailure::Unread(unread)),
            };
        }
    }
}
