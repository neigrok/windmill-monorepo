use std::future::Future;
use std::sync::Arc;

use sync_core::id::AccountId;
use sync_server::engine::Engine;
use sync_server::ports::product::Projection;
use sync_server::ports::store::{ReadTransaction, Store};
use sync_server::threads::EngineThreads;

use crate::errors::AccountFailure;

// What the internal doors ask of an account (roadmap-service.md §8.5): its name kept, its erasure, whether it holds
// roadmap data. The engine answers it in the service, a fake in the doors' tests.
pub trait Accounts: Send + Sync + 'static {
    fn put(
        &self,
        account: &AccountId,
        name: &str,
    ) -> impl Future<Output = Result<(), AccountFailure>> + Send;

    fn erase(&self, account: &AccountId)
    -> impl Future<Output = Result<(), AccountFailure>> + Send;

    fn holds_data(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<bool, AccountFailure>> + Send;
}

// The engine's account operations, each run on the engine's threads as the sync doors' work is, so each takes its
// turn there and its store's connections stay on the runtime that opened them.
pub struct EngineAccounts<S, R, C, I, E, P, Rt> {
    threads: Arc<EngineThreads>,
    engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
}

impl<S, R, C, I, E, P, Rt> EngineAccounts<S, R, C, I, E, P, Rt> {
    pub fn new(threads: Arc<EngineThreads>, engine: Arc<Engine<S, R, C, I, E, P, Rt>>) -> Self {
        Self { threads, engine }
    }
}

impl<S, R, C, I, E, P, Rt> Accounts for EngineAccounts<S, R, C, I, E, P, Rt>
where
    S: Store,
    R: Send + Sync + 'static,
    C: Send + Sync + 'static,
    I: Send + Sync + 'static,
    E: Send + Sync + 'static,
    P: Projection<S::ProductStorage> + 'static,
    Rt: Send + Sync + 'static,
{
    // sync-server.md §9.4: upserted, on sign-up and on each rename.
    async fn put(&self, account: &AccountId, name: &str) -> Result<(), AccountFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();
        let name = name.to_owned();

        let put =
            self.threads.run(async move { engine.put_account(&account, &name).await }).await?;
        Ok(put?)
    }

    // sync-server.md §9.4: the engine's rows, and the product's in each act's own commit through the projection; the
    // account's sockets close as the first act commits.
    async fn erase(&self, account: &AccountId) -> Result<(), AccountFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();

        let erased = self.threads.run(async move { engine.erase_account(&account).await }).await?;
        erased?;
        Ok(())
    }

    // Any scope the account owns is roadmap data, alive or dead: its own roadmaps' and its overlays of others'.
    async fn holds_data(&self, account: &AccountId) -> Result<bool, AccountFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();

        let owns = self
            .threads
            .run(async move {
                let mut read = engine.store().read().await?;
                read.owns_scopes(&account).await
            })
            .await?;
        Ok(owns?)
    }
}
