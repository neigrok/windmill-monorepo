use std::collections::BTreeMap;
use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::page_codec::PageCodec;
use echoes::echo_page::{BodyHash, EchoPage};
use echoes::ids::AccountId;
use pages::clock::EpochMillis;
use pages::day::Day;
use pages::document::Source;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopePlace;
use sync_core::json::Object;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, StateObject};
use sync_server::ports::product::{Change, TypeTable};

// The echo pages in memory. No corpus state writes one, so a state has them from its rows, each as if saved once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JournalSection {
    pub pages: BTreeMap<(AccountId, Day), EchoPage>,
}

impl JournalSection {
    // What each page holds. When it was saved and what is owed for it depend on more than the rows say.
    pub fn contents(&self) -> BTreeMap<(AccountId, Day), (bool, Source, BodyHash)> {
        let contents = self.pages.iter().map(|(key, page)| {
            let content = page.content();
            (
                key.clone(),
                (content.has_writing(), content.source(), content.body()),
            )
        });
        contents.collect()
    }
}

impl ProductSection for JournalSection {
    fn seeded(
        section: StateObject<'_>,
        registry: &Registry,
        rows: &[Change],
    ) -> Result<Self, StateError> {
        section.only(&[])?;
        let unread =
            |reason: String| StateError::new("state.rows", StateFault::Product(reason.into()));
        let declarations = TypeTable::new(JournalBinding::PRODUCT, Arc::new(registry.clone()))
            .map_err(|error| unread(error.to_string()))?;
        let codec = PageCodec::new(Arc::new(declarations));

        let mut held = Self::default();
        for change in rows {
            let ScopePlace::Product { account, .. } = change.scope().place() else {
                return Err(unread(format!("{} is no journal", change.scope())));
            };
            let account = AccountId::new(account.as_str());
            let page = codec.page(change.scope(), change.after());

            if let Some((day, document)) = page.map_err(|error| unread(error.to_string()))? {
                let saved_at = EpochMillis::new(change.after().ru().get());
                let page = EchoPage::first(account.clone(), day, &document, saved_at);
                held.pages.insert((account, day), page);
            }
        }
        Ok(held)
    }

    fn section(&self) -> Object {
        Object::new(BTreeMap::new())
    }
}
