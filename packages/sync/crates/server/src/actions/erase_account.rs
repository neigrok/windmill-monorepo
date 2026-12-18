use std::collections::BTreeSet;

use sync_core::id::{AccountId, ScopeKey};

use crate::admission::gates::Attempts;
use crate::engine::Engine;
use crate::erasure::{ClosedAccount, Erasure};
use crate::errors::{Panic, StoreFault};
use crate::ports::product::Projection;
use crate::ports::publisher::Frame;
use crate::ports::store::{
    AccountRepository, Batch, Removals, ReplicaRepository, RequestRepository, ScopeHead,
    ScopeRepository, Store, WriteTransaction,
};

impl<S, R, C, I, E, P, Rt> Engine<S, R, C, I, E, P, Rt>
where
    S: Store,
    P: Projection<S::ProductStorage>,
{
    // Everything of the account gone for good, and nothing of anyone else's.
    pub async fn erase_account(&self, account: &AccountId) -> Result<Removals, StoreFault> {
        EraseAccount::new(self).run(account).await
    }
}

// An erasure's three acts, a tree or scope a transaction: none waits for a tree with another, or for a gate with a row.
pub struct EraseAccount<'a, E> {
    engine: &'a E,
}

impl<'a, S, R, C, I, E, P, Rt> EraseAccount<'a, Engine<S, R, C, I, E, P, Rt>>
where
    S: Store,
    P: Projection<S::ProductStorage>,
{
    pub fn new(engine: &'a Engine<S, R, C, I, E, P, Rt>) -> Self {
        Self { engine }
    }

    // Idempotent: an account erased before or never known answers erased; a failure leaves the rest to a retry.
    pub async fn run(&self, account: &AccountId) -> Result<Removals, StoreFault> {
        let (closed, closing) = self.close(account).await?;
        let killed = self.kill(account).await?;
        let purged = self.purge(&closed).await?;

        let removals = closing.merged(purged);
        tracing::info!(
            trees_killed = killed,
            replicas = removals.replicas(),
            results = removals.results(),
            requests = removals.requests(),
            scopes = removals.scopes(),
            rows = removals.rows(),
            revisions = removals.revisions(),
            "an account is erased"
        );
        Ok(removals)
    }

    // Act 1, at the account's gate: its replicas, requests, row and product data go, and no write of it opens after.
    pub async fn close(
        &self,
        account: &AccountId,
    ) -> Result<(ClosedAccount, Removals), StoreFault> {
        let owners = BTreeSet::from([account.clone()]);
        let held = self.engine.gates().hold(&owners).await?;

        let committed = Panic::catch(async {
            let mut transaction = self.engine.store().maintain().await?;
            let decided = async {
                transaction.accounts().lock(account).await?;
                let replicas = transaction.replicas().lock_owned(account).await?;
                let requests = transaction.requests().lock_owned(account).await?;

                let (batch, closed) = Erasure::new(account).close(&replicas, &requests);
                let removals = transaction.count_removals(&batch).await?;
                let projection = self.engine.binding().projection();
                projection.account_erased(account, transaction.product_storage()).await?;
                Ok((batch, closed, removals))
            };
            let (batch, closed, removals) = match decided.await {
                Ok(decided) => decided,
                Err(fault) => return Err(Self::undone(transaction, fault).await),
            };

            transaction.commit(batch).await?;
            Ok((closed, removals))
        });
        let (closed, removals) = committed.await?;

        let erased = Frame::Erased {
            account: account.clone(),
        };
        self.engine.publisher().publish(&[erased]);
        drop(held);

        Ok((closed, removals))
    }

    // Act 2: each alive tree of the account dies with all its overlays, heard at once; brief, so no purge waits on it.
    pub async fn kill(&self, account: &AccountId) -> Result<usize, StoreFault> {
        let mut transaction = self.engine.store().maintain().await?;
        let owned = transaction.scopes().find_owned(account).await;
        transaction.rollback().await?;
        let alive_trees: Vec<ScopeHead> =
            owned?.into_iter().filter(|head| head.is_tree() && head.is_alive()).collect();

        let mut killed_trees = 0;
        for tree in &alive_trees {
            let killed = self.kill_tree(account, tree.key()).await?;
            killed_trees += usize::from(!killed.is_empty());
        }
        Ok(killed_trees)
    }

    // One tree of act 2, under the account's gate and, as step 15 takes them, those of the owners whose overlays die.
    pub async fn kill_tree(
        &self,
        account: &AccountId,
        tree: &ScopeKey,
    ) -> Result<Vec<ScopeHead>, StoreFault> {
        let at = self.engine.clock().server_now();
        let mut attempts = Attempts::new(account);
        loop {
            let mut held = self.engine.gates().hold(attempts.owners()).await?;
            let mut transaction = self.engine.store().maintain().await?;
            let locked = transaction.scopes().lock_with_overlays(tree).await;
            let locked = match locked {
                Ok(locked) => locked,
                Err(fault) => return Err(Self::undone(transaction, fault).await),
            };

            let killed = Erasure::new(account).kill(tree, &locked, at);
            if let Err(contention) = held.try_owners(&killed) {
                transaction.rollback().await?;
                drop(held);

                attempts = attempts.rerun_after(&contention)?;
                // Waits holding nothing: the rerun's ascending hold would wait with the lower gates taken.
                self.engine.gates().wait_out(contention.contended()).await?;
                continue;
            }

            let mut batch = Batch::new();
            for head in &killed {
                batch.put_scope(head.clone());
            }
            transaction.commit(batch).await?;

            self.engine.publisher().publish(&Erasure::deaths(&killed));
            drop(held);

            return Ok(killed);
        }
    }

    // Act 3: each tree with its overlays, then each other owned scope, goes; a death is retold for a lost COMMIT.
    pub async fn purge(&self, closed: &ClosedAccount) -> Result<Removals, StoreFault> {
        let mut transaction = self.engine.store().maintain().await?;
        let owned = transaction.scopes().find_owned(closed.account()).await;
        transaction.rollback().await?;
        let (trees, others): (Vec<ScopeHead>, Vec<ScopeHead>) =
            owned?.into_iter().partition(|head| head.is_tree());

        let mut removals = Removals::default();
        for scope in trees.iter().chain(&others) {
            let purged = Panic::catch(self.purge_scope(closed, scope.key()));
            removals = removals.merged(purged.await?);
        }
        Ok(removals)
    }

    // One scope of act 3 in its transaction, with its overlays when it is a tree.
    pub async fn purge_scope(
        &self,
        closed: &ClosedAccount,
        scope: &ScopeKey,
    ) -> Result<Removals, StoreFault> {
        let mut transaction = self.engine.store().maintain().await?;
        let decided = async {
            let held = transaction.scopes().lock_with_overlays(scope).await?;
            let deaths = Erasure::deaths(&held);
            let batch = closed.purge(scope, held)?;

            let removals = transaction.count_removals(&batch).await?;
            let purged: Vec<ScopeKey> = batch.purges().keys().cloned().collect();
            if !purged.is_empty() {
                let projection = self.engine.binding().projection();
                projection.scopes_purged(&purged, transaction.product_storage()).await?;
            }
            Ok((batch, removals, deaths))
        };
        let (batch, removals, deaths) = match decided.await {
            Ok(decided) => decided,
            Err(fault) => return Err(Self::undone(transaction, fault).await),
        };

        self.engine.publisher().publish(&deaths);
        transaction.commit(batch).await?;
        Ok(removals)
    }

    // Rolls the failed act back, its locks free on return, or its session is lost and the server ends it undone.
    pub async fn undone(transaction: S::Write, fault: StoreFault) -> StoreFault {
        if let Err(rollback) = transaction.rollback().await {
            tracing::warn!(%rollback, "an erasure's failed act's rollback failed too");
        }
        fault
    }
}
