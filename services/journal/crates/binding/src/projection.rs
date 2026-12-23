use std::collections::BTreeMap;

use echoes::echo_page::EchoPage;
use echoes::ids::AccountId as EchoAccountId;
use pages::clock::EpochMillis;
use pages::day::Day;
use pages::document::Document;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{Committed, Projection, ResolvedPart};

use crate::echo_tables::{EchoPageTable, SpanTable};
use crate::errors::CodecError;
use crate::page_codec::PageCodec;

// The pages one admission changed, each as it stands now.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSaves {
    account: EchoAccountId,
    now: EpochMillis,
    documents: BTreeMap<Day, Document>,
}

impl PageSaves {
    pub fn new(
        account: EchoAccountId,
        now: EpochMillis,
        documents: BTreeMap<Day, Document>,
    ) -> Self {
        Self {
            account,
            now,
            documents,
        }
    }

    pub fn days(&self) -> Vec<Day> {
        self.documents.keys().copied().collect()
    }

    // What Echoes makes of them, given the pages it holds of these days.
    pub fn follow(&self, held: Vec<EchoPage>) -> EchoWrites {
        let mut held: BTreeMap<Day, EchoPage> =
            held.into_iter().map(|page| (page.day(), page)).collect();

        let mut writes = EchoWrites::default();
        for (day, document) in &self.documents {
            let (page, had_passages) = match held.remove(day) {
                Some(page) => {
                    let had_passages = page.cut().is_some();
                    (page.save(document, self.now), had_passages)
                }
                None => {
                    let first = EchoPage::first(self.account.clone(), *day, document, self.now);
                    (Some(first), false)
                }
            };

            if let Some(page) = page {
                writes.add(page, had_passages);
            }
        }
        writes
    }
}

// What one admission leaves in Echoes' tables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EchoWrites {
    saved: Vec<EchoPage>,
    // Of the saved, those left without writing: no word of theirs stays.
    emptied: Vec<Day>,
    // The first of them that had passages: a later page may have echoed one.
    first_forgotten: Option<Day>,
}

impl EchoWrites {
    // The pages come in the order of their days.
    pub fn add(&mut self, page: EchoPage, had_passages: bool) {
        if !page.content().has_writing() {
            self.emptied.push(page.day());
            if had_passages {
                self.first_forgotten.get_or_insert(page.day());
            }
        }

        self.saved.push(page);
    }

    pub fn saved(&self) -> &[EchoPage] {
        &self.saved
    }

    pub fn emptied(&self) -> &[Day] {
        &self.emptied
    }

    pub fn first_forgotten(&self) -> Option<Day> {
        self.first_forgotten
    }
}

// Each page saved, as Echoes knows it, written in the admission's own commit.
pub struct JournalProjection<P, S> {
    codec: PageCodec,
    pages: P,
    spans: S,
}

impl<P, S> JournalProjection<P, S> {
    pub fn new(codec: PageCodec, pages: P, spans: S) -> Self {
        Self {
            codec,
            pages,
            spans,
        }
    }

    pub fn page_saves(&self, committed: &Committed) -> Result<PageSaves, CodecError> {
        let mut documents = BTreeMap::new();
        for change in committed.changes() {
            documents.extend(self.codec.page(change.scope(), change.after())?);
        }

        let account = EchoAccountId::new(committed.caller().as_str());
        let now = EpochMillis::new(committed.server_now().get());
        Ok(PageSaves::new(account, now, documents))
    }
}

impl<P, S> ResolvedPart for JournalProjection<P, S> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.codec.registry_fingerprint())
    }
}

impl<T, P, S> Projection<T> for JournalProjection<P, S>
where
    T: Send,
    P: EchoPageTable<T>,
    S: SpanTable<T>,
{
    type Writes = Result<PageSaves, CodecError>;

    fn project(&self, committed: &Committed) -> Self::Writes {
        self.page_saves(committed)
    }

    async fn write(&self, writes: Self::Writes, storage: &mut T) -> Result<(), StoreFault> {
        let saves = writes?;
        let account = &saves.account;

        let held = self.pages.lock(storage, account, &saves.days()).await?;
        let writes = saves.follow(held);

        self.pages.save(storage, writes.saved()).await?;
        self.spans.clear(storage, account, writes.emptied()).await?;
        match writes.first_forgotten() {
            Some(day) => self.pages.reopen_later(storage, account, day, saves.now).await,
            None => Ok(()),
        }
    }

    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> Result<(), StoreFault> {
        for scope in scopes {
            match scope.place() {
                ScopePlace::Product { account, .. } => {
                    Projection::<T>::account_erased(self, &account, storage).await?;
                }
                ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => {}
            }
        }
        Ok(())
    }

    async fn account_erased(&self, account: &AccountId, storage: &mut T) -> Result<(), StoreFault> {
        self.pages.erase(storage, &EchoAccountId::new(account.as_str())).await
    }
}
