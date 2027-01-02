use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_neighbourhood::StoredNeighbourhood;
use binding::stored_tree::StoredTree;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::activity::{ActivityAsk, ActivityEvent};
use product_roadmap::reads::neighbourhood::Reach;
use product_roadmap::reads::reader::Reader;
use product_roadmap::repositories::ActivityRepository;
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::ReadFailure;

// A roadmap's latest activity from one snapshot: one range read of its rows, each told by the roadmap as it stands.
pub struct ReadActivity<S, A> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    activity: A,
}

impl<S: Store, A> ReadActivity<S, A> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, activity: A) -> Self {
        Self {
            store,
            codec,
            activity,
        }
    }

    pub async fn run(
        &self,
        reader: &Reader,
        tree: TreeId,
        asked: ActivityAsk,
    ) -> Result<Vec<ActivityEvent>, ReadFailure>
    where
        A: ActivityRepository<S::Read, Fault = StoreFault>,
    {
        let mut read = self.store.read().await?;
        let events = self.run_in(&mut read, reader, tree, asked).await?;
        drop(read);

        Ok(events)
    }

    // The same read in a transaction it is handed, which a tool proving what it wrote reads before it commits.
    pub async fn run_in<R: ReadTransaction>(
        &self,
        read: &mut R,
        reader: &Reader,
        tree: TreeId,
        asked: ActivityAsk,
    ) -> Result<Vec<ActivityEvent>, ReadFailure>
    where
        A: ActivityRepository<R, Fault = StoreFault>,
    {
        let Some(stored) = StoredTree::find(&self.codec, read, tree).await? else {
            return Err(ReadFailure::NoSuchTree(tree));
        };
        if !stored.head().is_readable_by(reader) {
            return Err(ReadFailure::NoSuchTree(tree));
        }

        let owner = stored.owner();
        let neighbourhood =
            StoredNeighbourhood::find(&self.codec, read, owner, tree, Reach::Tree).await?;
        let account = neighbourhood.into_account();
        let Ok(roadmap) = reader.readable_roadmap(&account, tree) else {
            return Err(ReadFailure::NoSuchTree(tree));
        };

        let limit = asked.limit().count();
        let rows = self.activity.find_latest_after(read, tree, asked.since(), limit).await?;

        Ok(rows.iter().filter_map(|row| ActivityEvent::new(roadmap, row, reader)).collect())
    }
}
