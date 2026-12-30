use std::collections::BTreeSet;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_sources::StoredSources;
use binding::stored_tree::StoredTree;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::neighbourhood::Reach;
use product_roadmap::reads::reader::Reader;
use product_roadmap::reads::share::SharedRoadmap;
use product_roadmap::repositories::ForkRepository;
use sync_server::errors::StoreFault;
use sync_server::ports::store::Store;

use crate::errors::ReadFailure;

// What a roadmap's share page tells anyone with its link, from one snapshot: a closed one reads as one nobody holds.
pub struct ReadSharedRoadmap<S, F> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    forks: F,
}

impl<S: Store, F> ReadSharedRoadmap<S, F> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, forks: F) -> Self {
        Self {
            store,
            codec,
            forks,
        }
    }

    // A closed roadmap reads its head alone, as an absent one does, so the two cost the same.
    pub async fn run(&self, tree: TreeId) -> Result<SharedRoadmap, ReadFailure>
    where
        F: ForkRepository<S::Read, Fault = StoreFault>,
    {
        let mut read = self.store.read().await?;
        let Some(stored) = StoredTree::find(&self.codec, &mut read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        if !stored.head().is_readable_by(&Reader::Anonymous) {
            return Err(ReadFailure::NoSuchTree(tree));
        }

        let owner = stored.owner();
        let neighbourhood =
            StoredNeighbourhood::find(&self.codec, &mut read, owner, tree, Reach::Tree).await?;
        let forks = self.forks.count_by_source(&mut read, tree).await?;
        let forked_from: BTreeSet<TreeId> = stored.head().forked_from().into_iter().collect();
        let sources = StoredSources::find(&self.codec, &mut read, &forked_from).await?;
        drop(read);

        let sources = sources.into_sources();
        let Some(shared) = SharedRoadmap::new(neighbourhood.account(), tree, forks, &sources)
        else {
            return Err(ReadFailure::NoSuchTree(tree));
        };

        Ok(shared)
    }
}
