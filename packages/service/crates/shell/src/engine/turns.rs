use std::sync::Arc;

use sync_core::id::AccountId;
use sync_http::allowance::Allowance;
use sync_http::errors::ShareRefusal;
use sync_server::client::Client;
use sync_server::errors::EngineRefusal;
use sync_server::threads::EngineThreads;

use crate::errors::Unturned;

// Server-origin work on the engine's threads, each account's in the turns its share has: half the threads at most.
pub struct AccountTurns {
    threads: Arc<EngineThreads>,
    allowance: Arc<Allowance>,
}

impl AccountTurns {
    pub fn new(threads: Arc<EngineThreads>, allowance: Arc<Allowance>) -> Self {
        Self { threads, allowance }
    }

    // The account's work on a turn of its share, run on the threads to its end, its caller gone or not.
    pub async fn run<A: Send + 'static>(
        &self,
        account: &AccountId,
        work: impl Future<Output = A> + Send + 'static,
    ) -> Result<A, Unturned> {
        let share = match self.allowance.share(Client::Account(account.clone())) {
            Ok(share) => share,
            Err(ShareRefusal::ClientExchanges { most }) => {
                return Err(Unturned::Exchanges { most });
            }
            Err(ShareRefusal::ClientHeld { .. } | ShareRefusal::DoorsHeld { .. }) => {
                unreachable!("a share holds no bytes until it is told to")
            }
        };
        let turn = tokio::select! {
            turn = share.turn() => turn,
            () = self.threads.closed() => return Err(Unturned::Threads(EngineRefusal::Closed)),
        };

        // The work keeps its turn to its end, as the threads run it on after its caller is gone.
        let ran = self.threads.run(async move {
            let _share = share;
            let _turn = turn;
            work.await
        });
        ran.await.map_err(Unturned::Threads)
    }
}
