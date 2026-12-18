use std::collections::BTreeSet;
use std::sync::Arc;

use binding::codec::RecordCodec;
use binding::stored_sources::StoredSources;
use domain::errors::AskError;
use domain::gallery::{Asker, Fork, Gallery, GalleryAsk};
use domain::plans::planned::Reader;
use domain::repositories::{ForkRepository, ListingRepository};
use sync_server::errors::StoreFault;
use sync_server::ports::store::{ReadTransaction, Store};

use crate::errors::GalleryFailure;

// One page of the public listings in rank order after its cursor, from one snapshot, as its asker sees it.
pub struct ReadGallery<S, L, F> {
    store: Arc<S>,
    codec: Arc<RecordCodec>,
    listings: L,
    forks: F,
}

impl<S: Store, L, F> ReadGallery<S, L, F> {
    pub fn new(store: Arc<S>, codec: Arc<RecordCodec>, listings: L, forks: F) -> Self {
        Self {
            store,
            codec,
            listings,
            forks,
        }
    }

    pub async fn run(&self, reader: &Reader, asked: GalleryAsk) -> Result<Gallery, GalleryFailure>
    where
        L: ListingRepository<S::Read, Fault = StoreFault>,
        F: ForkRepository<S::Read, Fault = StoreFault>,
    {
        let mut read = self.store.read().await?;
        let gallery = self.run_in(&mut read, reader, asked).await?;
        drop(read);

        Ok(gallery)
    }

    // The same read in a transaction it is handed, which a tool proving what it wrote reads before it commits.
    pub async fn run_in<R: ReadTransaction>(
        &self,
        read: &mut R,
        reader: &Reader,
        asked: GalleryAsk,
    ) -> Result<Gallery, GalleryFailure>
    where
        L: ListingRepository<R, Fault = StoreFault>,
        F: ForkRepository<R, Fault = StoreFault>,
    {
        let count = self.listings.count_public(read).await?;
        let after = match asked.cursor() {
            None => None,
            Some(cursor) => {
                let Some(listing) = self.listings.find_public(read, cursor).await? else {
                    return Err(GalleryFailure::Asked(AskError::Cursor {
                        got: cursor.text(),
                    }));
                };
                Some(listing)
            }
        };
        let listed = self.listings.find_public_after(read, after.as_ref(), asked.listed()).await?;

        let forked = match reader.account() {
            None => BTreeSet::new(),
            Some(account) => {
                let forks = self.forks.find_by_owner(read, account).await?;
                forks.iter().map(Fork::source).collect()
            }
        };

        let asker = Asker::new(reader.account().cloned(), forked);
        let gallery = Gallery::new(listed, asked.limit(), count, asker);

        let sources = StoredSources::find(&self.codec, read, &gallery.forked_from()).await?;

        Ok(gallery.with_sources(sources.into_sources()))
    }
}
