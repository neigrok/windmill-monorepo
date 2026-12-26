use std::collections::HashMap;

use echoes::ids::AccountId as EchoAccountId;
use product_journal::day::Day;
use product_journal::document::Document;
use sync_core::id::{AccountId, RecordId};
use sync_server::errors::StoreFault;
use sync_server::ports::store::ReadTransaction;

use crate::binding::JournalBinding;
use crate::declarations::JournalType;
use crate::page_codec::PageCodec;

// The pages as the engine holds them, for a step that reads one after its save.
pub struct StoredPages {
    codec: PageCodec,
}

impl StoredPages {
    pub fn new(codec: PageCodec) -> Self {
        Self { codec }
    }

    // The account of Echoes' rows as the engine names it, by which its writes open.
    pub fn account(account: &EchoAccountId) -> Result<AccountId, StoreFault> {
        AccountId::new(account.as_str())
            .map_err(|error| StoreFault::adapter(JournalBinding::PRODUCT, &error))
    }

    // The pages of these days as they stand. A day without one is left out.
    pub async fn find_documents<R: ReadTransaction>(
        &self,
        read: &mut R,
        account: &EchoAccountId,
        days: &[Day],
    ) -> Result<HashMap<Day, Document>, StoreFault> {
        let page_type = self.codec.declarations().type_decl(JournalType::Page);
        let scope = self.codec.declarations().account_scope(&Self::account(account)?);
        let ids: Vec<RecordId> = days.iter().map(|day| RecordId::named(&day.text())).collect();

        let mut documents = HashMap::new();
        for row in &read.find_rows_by_ids(&scope, page_type, &ids).await? {
            documents.extend(self.codec.page(&scope, row)?);
        }

        Ok(documents)
    }
}
