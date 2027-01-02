use std::future::Future;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::{AccountRead, StoredAccount};
use product_roadmap::agents::agent::{AccountAgents, SentAgent};
use product_roadmap::agents::assignments::{AccountAssignments, AgentSteps};
use product_roadmap::agents::standings::StepStandings;
use product_roadmap::errors::{AgentRefusal, BatchError};
use product_roadmap::plans::planned::Caller;
use product_roadmap::repositories::{AgentRepository, AssignmentRepository, BatchWriter};
use product_roadmap::time::EpochMillis;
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
        ready: bool,
    ) -> impl Future<Output = Result<AgentSteps, TakeFailure>> + Send;
}

// An agent's request: it makes the agent or changes it, renews its lease, and hands a ready one that is free a step.
pub struct TakeNode<S, A, H, W> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    agents: A,
    assignments: H,
    writer: W,
    clock: Arc<dyn Clock>,
}

impl<S, A, H, W> TakeNode<S, A, H, W> {
    pub fn new(
        store: Arc<S>,
        codec: Arc<RecordCodec>,
        agents: A,
        assignments: H,
        writer: W,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            codec,
            agents,
            assignments,
            writer,
            clock,
        }
    }
}

impl<S, A, H, W> Takes for TakeNode<S, A, H, W>
where
    S: Store,
    A: AgentRepository<S::Read, Fault = StoreFault>,
    H: AssignmentRepository<S::Read, Fault = StoreFault>,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault>,
{
    // Read and decided in one snapshot, saved under the account's lock. A save refused means another landed: again whole.
    async fn take_node(
        &self,
        caller: &Caller,
        sent: &SentAgent,
        ready: bool,
    ) -> Result<AgentSteps, TakeFailure> {
        let Some(owner) = self.codec.engine_account(caller.account()) else {
            let folder = sent.served().folder();
            return Err(AgentRefusal::FolderGone { folder }.into());
        };

        loop {
            let mut read = self.store.read().await?;
            let epoch = read.find_epoch().await?;
            let taken = AccountRead::RoadmapsAndFolders;
            let stored = StoredAccount::find(&self.codec, &mut read, &owner, taken).await?;
            let agents = self.agents.find_by_owner(&mut read, caller.account()).await?;
            let assignments = self.assignments.find_by_owner(&mut read, caller.account()).await?;
            drop(read);

            let now = EpochMillis::new(self.clock.now().get());
            let account_agents = AccountAgents::new(caller.account().clone(), agents);
            let asked = account_agents.ask(stored.account().folders(), sent.clone(), now)?;

            let standings = StepStandings::new(stored.account());
            let account_assignments = AccountAssignments::new(account_agents, assignments);
            let answered = account_assignments.answer(&standings, stored.dates(), &asked, ready);

            let write = self.store.write(&owner, &epoch).await?;
            match commit_batch(&self.writer, write, answered.batch()).await {
                Ok(()) => return Ok(answered.into_steps()),
                Err(BatchError::Conflict(_)) => continue,
                Err(BatchError::Fault(fault)) => return Err(fault.into()),
            }
        }
    }
}
