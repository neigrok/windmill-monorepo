use echoes::ids::AccountId as EchoAccountId;
use pages::day::Day;
use pages::document::Document;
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

    pub async fn find_document<R: ReadTransaction>(
        &self,
        read: &mut R,
        account: &EchoAccountId,
        day: Day,
    ) -> Result<Option<Document>, StoreFault> {
        let page_type = self.codec.declarations().type_decl(JournalType::Page);
        let scope = self.codec.declarations().account_scope(&Self::account(account)?);
        let id = RecordId::named(&day.text());

        let rows = read.find_rows_by_ids(&scope, page_type, &[id]).await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };

        let page = self.codec.page(&scope, row)?;
        Ok(page.map(|(_, document)| document))
    }
}
