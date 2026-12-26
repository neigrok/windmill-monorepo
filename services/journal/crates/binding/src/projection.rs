use std::collections::{BTreeMap, BTreeSet};

use echoes::errors::BatchError;
use echoes::ids::AccountId as EchoAccountId;
use echoes::page_saves::PageSaves;
use echoes::ports::{BatchWriter, EchoAccountRepository};
use product_journal::clock::EpochMillis;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection, ResolvedPart};

use crate::binding::JournalBinding;
use crate::errors::CodecError;
use crate::page_codec::PageCodec;

// Each page saved, as Echoes knows it, written in the admission's own commit by the writer the worker's steps go through.
pub struct JournalProjection<T> {
    codec: PageCodec,
    tables: T,
}

impl<T> JournalProjection<T> {
    pub fn new(codec: PageCodec, tables: T) -> Self {
        Self { codec, tables }
    }

    pub fn page_saves(&self, committed: &Committed) -> Result<PageSaves, CodecError> {
        let mut documents = BTreeMap::new();
        for change in committed.changes() {
            documents.extend(self.codec.page(change.scope(), change.after())?);
        }

        let mut forgotten = BTreeSet::new();
        for text in committed.forgotten_texts() {
            forgotten.insert(PageCodec::row_day(text.row())?);
        }

        let account = EchoAccountId::new(committed.caller().as_str());
        let now = EpochMillis::new(committed.server_now().get());
        Ok(PageSaves::new(account, now, documents, forgotten))
    }
}

impl<T> ResolvedPart for JournalProjection<T> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.codec.registry_fingerprint())
    }
}

impl<H, T> Projection<H> for JournalProjection<T>
where
    H: Send,
    T: EchoAccountRepository<H, Fault = StoreFault> + BatchWriter<H, Fault = StoreFault>,
{
    type Writes = Result<PageSaves, CodecError>;

    fn project(&self, committed: &Committed) -> Self::Writes {
        self.page_saves(committed)
    }

    async fn write(&self, writes: Self::Writes, storage: &mut H) -> Result<(), StoreFault> {
        let saves = writes?;

        // The pages first: an answer that turns Echoes off holds them too, so the account read after them says off, or its sweep finds what is saved here.
        let held = self.tables.lock_pages(storage, saves.account(), &saves.locks()).await?;
        let account = self.tables.find_account(storage, saves.account()).await?;
        let batch = saves.follow(account.as_ref(), held);

        // The pages are held since they were read, so none of them moves.
        self.tables.write(storage, &batch).await.map_err(|error| match error {
            BatchError::Conflict(moved) => StoreFault::adapter(JournalBinding::PRODUCT, &moved),
            BatchError::Fault(fault) => fault,
        })
    }

    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut H) -> Result<(), StoreFault> {
        for scope in scopes {
            match scope.place() {
                ScopePlace::Product { account, .. } => {
                    Projection::<H>::account_erased(self, &account, storage).await?;
                }
                ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => {}
            }
        }
        Ok(())
    }

    async fn account_erased(&self, account: &AccountId, storage: &mut H) -> Result<(), StoreFault> {
        self.tables.erase(storage, &EchoAccountId::new(account.as_str())).await
    }
}
