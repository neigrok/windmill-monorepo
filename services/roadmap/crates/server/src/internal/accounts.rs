use std::future::Future;
use std::sync::Arc;

use actions::calls::CallCeiling;
use sync_core::id::AccountId;
use sync_core::seq::{FenceOrder, NameOrder};
use sync_server::actions::put_account::Named;
use sync_server::engine::Engine;
use sync_server::fence::Released;
use sync_server::ports::product::Projection;
use sync_server::ports::store::{Footprint, ReadTransaction, Store};
use sync_server::threads::EngineThreads;

use crate::errors::{EngineFailure, FenceFailure, PutAccountFailure};
use crate::internal::erasures::ErasureTurns;

// What the internal doors ask of an account: the engine answers, a fake in the doors' tests.
pub trait Accounts: Send + Sync + 'static {
    fn put(
        &self,
        account: &AccountId,
        name: &str,
        order: NameOrder,
    ) -> impl Future<Output = Result<Named, PutAccountFailure>> + Send;

    fn erase(&self, account: &AccountId) -> impl Future<Output = Result<(), EngineFailure>> + Send;

    fn footprint(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Footprint, EngineFailure>> + Send;

    fn fence(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> impl Future<Output = Result<Footprint, FenceFailure>> + Send;

    fn release_fence(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> impl Future<Output = Result<Released, EngineFailure>> + Send;
}

// The engine's account operations, each run on its threads as the sync doors' work is, an account's erasures in turn.
pub struct EngineAccounts<S, R, C, I, E, P, Rt> {
    threads: Arc<EngineThreads>,
    engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
    erasures: ErasureTurns,
    ceiling: Arc<CallCeiling>,
}

impl<S, R, C, I, E, P, Rt> EngineAccounts<S, R, C, I, E, P, Rt> {
    pub fn new(
        threads: Arc<EngineThreads>,
        engine: Arc<Engine<S, R, C, I, E, P, Rt>>,
        ceiling: Arc<CallCeiling>,
    ) -> Self {
        Self {
            threads,
            engine,
            erasures: ErasureTurns::new(),
            ceiling,
        }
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
    // Upserted, on sign-up and on each rename, unless the platform sent a later name first.
    async fn put(
        &self,
        account: &AccountId,
        name: &str,
        order: NameOrder,
    ) -> Result<Named, PutAccountFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();
        let name = name.to_owned();

        let put = self
            .threads
            .run(async move { engine.put_account(&account, &name, order).await })
            .await?;
        Ok(put?)
    }

    // Its place and turns held until the erasure ends, even once its caller is gone.
    async fn erase(&self, account: &AccountId) -> Result<(), EngineFailure> {
        let Some(place) = self.ceiling.take() else {
            return Err(EngineFailure::Crowded {
                most: self.ceiling.most(),
            });
        };

        let engine = Arc::clone(&self.engine);
        let turn = self.erasures.take(account).await;
        let account = account.clone();

        let erased = self
            .threads
            .run(async move {
                let erased = engine.erase_account(&account).await;
                drop(turn);
                drop(place);
                erased.map(|_removals| ())
            })
            .await?;
        Ok(erased?)
    }

    // Anything the engine holds of the account is roadmap data, as the platform's own footprint counts it.
    async fn footprint(&self, account: &AccountId) -> Result<Footprint, EngineFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();

        let footprint = self
            .threads
            .run(async move {
                let mut read = engine.store().read().await?;
                read.find_footprint(&account).await
            })
            .await?;
        Ok(footprint?)
    }

    // What the account holds, and its fence at the link's order where it holds nothing, under its turn as a push takes it.
    async fn fence(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> Result<Footprint, FenceFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();

        let fenced =
            self.threads.run(async move { engine.fence_account(&account, order).await }).await?;
        Ok(fenced?)
    }

    async fn release_fence(
        &self,
        account: &AccountId,
        order: FenceOrder,
    ) -> Result<Released, EngineFailure> {
        let engine = Arc::clone(&self.engine);
        let account = account.clone();

        let released =
            self.threads.run(async move { engine.release_fence(&account, order).await }).await?;
        Ok(released?)
    }
}
