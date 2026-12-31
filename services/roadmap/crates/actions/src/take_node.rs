use std::future::Future;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use domain::agents::agent::{AccountAgents, SentAgent};
use domain::errors::{AgentRefusal, BatchError};
use domain::plans::planned::Caller;
use domain::repositories::{AgentRepository, BatchWriter};
use domain::time::EpochMillis;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Clock;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::TakeFailure;
use crate::transactions::commit_batch;

// What agents ask for steps through, whatever store keeps them: the port a door holds the action by.
pub trait Takes: Send + Sync {
    fn take_node(
        &self,
        caller: &Caller,
        sent: &SentAgent,
    ) -> impl Future<Output = Result<(), TakeFailure>> + Send;
}

// An agent's request: it makes the agent or changes it, and renews its lease. It hands out no step yet.
pub struct TakeNode<S, A, W> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    agents: A,
    writer: W,
    clock: Arc<dyn Clock>,
}

impl<S, A, W> TakeNode<S, A, W> {
    pub fn new(
        store: Arc<S>,
        codec: Arc<RecordCodec>,
        agents: A,
        writer: W,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            codec,
            agents,
            writer,
            clock,
        }
    }
}

impl<S, A, W> Takes for TakeNode<S, A, W>
where
    S: Store,
    A: AgentRepository<S::Read, Fault = StoreFault>,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    // Read and decided in one snapshot, saved under the account's lock. A save refused means another landed: again whole.
    async fn take_node(&self, caller: &Caller, sent: &SentAgent) -> Result<(), TakeFailure> {
        let Some(owner) = self.codec.engine_account(caller.account()) else {
            let folder = sent.served().folder();
            return Err(AgentRefusal::FolderGone { folder }.into());
        };

        loop {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let folders = StoredAccount::find_folders(&self.codec, &mut read, &owner).await?;
            let agents = self.agents.find_by_owner(&mut read, caller.account()).await?;
            drop(read);

            let now = EpochMillis::new(self.clock.now().get());
            let account_agents = AccountAgents::new(caller.account().clone(), agents);
            let batch = account_agents.ask(&folders, sent.clone(), now)?;

            let write = self.store.write(&owner, &epoch).await?;
            match commit_batch(&self.writer, write, &batch).await {
                Ok(()) => return Ok(()),
                Err(BatchError::Conflict(_)) => continue,
                Err(BatchError::Fault(fault)) => return Err(fault.into()),
            }
        }
    }
}
