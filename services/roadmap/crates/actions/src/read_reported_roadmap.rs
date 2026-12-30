use std::collections::BTreeSet;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_account::StoredAccount;
use binding::stored_headings::StoredHeadings;
use binding::stored_tree::StoredTree;
use domain::branches::Branches;
use domain::closed_roadmaps::ReportedRoadmap;
use domain::gallery::Fork;
use domain::ids::TreeId;
use domain::repositories::{ClosedRoadmapRepository, ForkRepository};
use domain::values::PageAsk;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;

// How a roadmap named by a report stands, from its root, with a page of its public copies, from one snapshot.
pub struct ReadReportedRoadmap<S, C, F> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    closed_roadmaps: C,
    forks: F,
}

impl<S, C, F> ReadReportedRoadmap<S, C, F>
where
    S: Store,
    C: ClosedRoadmapRepository<S::Read, Fault = StoreFault>,
    F: ForkRepository<S::Read, Fault = StoreFault>,
{
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, closed_roadmaps: C, forks: F) -> Self {
        Self {
            store,
            codec,
            closed_roadmaps,
            forks,
        }
    }

    pub async fn run(&self, tree: TreeId, asked: PageAsk) -> Result<ReportedRoadmap, ReadFailure> {
        let mut read = self.store.read().await?;
        let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        let trees = StoredAccount::find_trees(&self.codec, &mut read, stored.owner()).await?;
        let root = Branches::new(trees.iter().collect()).root(tree);

        let closed = self.closed_roadmaps.find(&mut read, &[root]).await?;
        let forks = self.forks.find_by_source(&mut read, root).await?;
        let copies = forks.iter().map(Fork::fork).collect();
        let copies = StoredHeadings::find(&self.codec, &mut read, &copies).await?;
        let reported =
            StoredHeadings::find(&self.codec, &mut read, &BTreeSet::from([root])).await?;
        drop(read);

        let reported = reported.into_headings();
        let Some(heading) = reported.first() else {
            return Err(ReadFailure::NoSuchTree(root));
        };
        let closed = closed.into_iter().next();

        Ok(ReportedRoadmap::new(
            heading,
            closed,
            &copies.into_headings(),
            asked,
        ))
    }
}
