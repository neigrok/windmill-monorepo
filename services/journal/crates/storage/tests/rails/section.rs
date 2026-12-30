use std::collections::BTreeMap;
use std::sync::Arc;

use binding::binding::JournalBinding;
use binding::page_codec::PageCodec;
use echoes::echo_page::{BodyHash, EchoPage};
use echoes::ids::{AccountId, Version};
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::Source;
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopePlace;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, ServerState, StateObject};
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

    // The page as a store that saved it holds it.
    pub fn at_version(page: &EchoPage, version: Version) -> EchoPage {
        let held = EchoPage::held(
            page.account().clone(),
            page.day(),
            *page.content(),
            page.derivation(),
            version,
        );
        held.with_record(
            page.cut().cloned(),
            page.derived().cloned(),
            page.judged().clone(),
            page.attempts(),
            page.unanswered(),
        )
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

// Every other test reads its pages through the same codec as the service, so a mistake in it would agree with itself.
#[test]
fn a_page_says_what_its_row_does_and_one_that_tells_no_source_was_typed() {
    let state = br#"{"epoch": "ep-1", "clock": {"ms": 3000, "counter": 0}, "accounts": {"John": {"name": "John Doe"}},
        "scopes": {"acct:John/journal": {"kind": "product", "owner": "John", "state": "alive", "seq": 4, "counters": {},
            "digest": "0000000000000000000000000000000000000000000000000000000000000000"}},
        "rows": {"acct:John/journal": [
            {"t": "page", "id": "2026-10-01", "seq": 1, "rc": 100, "ru": 100,
             "x": {"body": {"text": "Big task", "rev": 1, "merged": false}}, "f": {"source": ["typed", "1000:0:r_aaaaaaaaaaaa"]}},
            {"t": "page", "id": "2026-10-02", "seq": 2, "rc": 100, "ru": 100,
             "x": {"body": {"text": "Small task", "rev": 1, "merged": false}}, "f": {"source": ["spoken", "1000:0:r_aaaaaaaaaaaa"]}},
            {"t": "page", "id": "2026-10-03", "seq": 3, "rc": 100, "ru": 100,
             "x": {"body": {"text": "Old task", "rev": 1, "merged": false}}},
            {"t": "page", "id": "2026-10-04", "seq": 4, "rc": 100, "ru": 100,
             "f": {"mood": [4, "1000:0:r_aaaaaaaaaaaa"]}}]}}"#;
    let state = Json::parse(state).unwrap();
    let registry = Arc::clone(JournalBinding::new().unwrap().registry());

    let seeded = ServerState::<JournalSection>::seeded(&state, registry).unwrap();

    let snapshot = seeded.store().snapshot().unwrap();
    let contents = snapshot.product().contents();
    let told: Vec<(String, (bool, Source, BodyHash))> =
        contents.iter().map(|((_, day), content)| (day.text(), *content)).collect();
    let content = |day: &str, has_writing, source, body: &str| {
        (day.to_owned(), (has_writing, source, BodyHash::new(body)))
    };
    assert_eq!(
        told,
        [
            content("2026-10-01", true, Source::Typed, "Big task"),
            content("2026-10-02", true, Source::Spoken, "Small task"),
            content("2026-10-03", true, Source::Typed, "Old task"),
            content("2026-10-04", false, Source::Typed, ""),
        ]
    );
}
