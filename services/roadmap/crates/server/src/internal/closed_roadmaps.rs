use std::future::Future;

use actions::calls::ServerCalls;
use actions::close_roadmap::CloseRoadmap;
use actions::errors::{ClosingFailure, ReadFailure};
use actions::read_reported_roadmap::ReadReportedRoadmap;
use actions::reopen_roadmap::ReopenRoadmap;
use domain::closed_roadmaps::ReportedRoadmap;
use domain::ids::TreeId;
use domain::repositories::{BatchWriter, ClosedRoadmapRepository, ForkRepository};
use domain::values::PageAsk;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

// What the doors to closed roadmaps ask: the actions in the service, a fake in the doors' tests.
pub trait ClosedRoadmaps: Send + Sync + 'static {
    fn read(
        &self,
        tree: TreeId,
        asked: PageAsk,
    ) -> impl Future<Output = Result<ReportedRoadmap, ReadFailure>> + Send;

    fn close(&self, tree: TreeId) -> impl Future<Output = Result<(), ClosingFailure>> + Send;

    fn reopen(&self, tree: TreeId) -> impl Future<Output = Result<(), ClosingFailure>> + Send;
}

// The three actions behind the doors.
pub struct ActionClosings<S, R, F, C, W> {
    read: ReadReportedRoadmap<S, R, F>,
    close: CloseRoadmap<S, C, W>,
    reopen: ReopenRoadmap<S, C, W>,
}

impl<S, R, F, C, W> ActionClosings<S, R, F, C, W> {
    pub fn new(
        read: ReadReportedRoadmap<S, R, F>,
        close: CloseRoadmap<S, C, W>,
        reopen: ReopenRoadmap<S, C, W>,
    ) -> Self {
        Self {
            read,
            close,
            reopen,
        }
    }
}

impl<S, R, F, C, W> ClosedRoadmaps for ActionClosings<S, R, F, C, W>
where
    S: Store + 'static,
    R: ClosedRoadmapRepository<S::Read, Fault = StoreFault> + 'static,
    F: ForkRepository<S::Read, Fault = StoreFault> + 'static,
    C: ServerCalls + 'static,
    W: BatchWriter<S::ProductStorage, Fault = StoreFault> + 'static,
{
    async fn read(&self, tree: TreeId, asked: PageAsk) -> Result<ReportedRoadmap, ReadFailure> {
        self.read.run(tree, asked).await
    }

    async fn close(&self, tree: TreeId) -> Result<(), ClosingFailure> {
        self.close.run(tree).await
    }

    async fn reopen(&self, tree: TreeId) -> Result<(), ClosingFailure> {
        self.reopen.run(tree).await
    }
}
