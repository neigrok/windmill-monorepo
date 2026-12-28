use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sync_core::id::ProductName;
use sync_core::json::Json;
use sync_replica::hooks::answered_push::{
    HeardResult, HeardResults, KeptRow, RenamedRecord, ResultEdits,
};
use sync_replica::hooks::questions::{Hook, Hooks, MetRows, ProductHooks, RowValues};

// What becomes of the rows a product keeps on this phone alone, which stand in no queue, as its store changes hands or the service gives a record another name.
pub trait OwnRows: Send + Sync {
    // The kinds of row a hook is about, none where it is about none. Every row of a kind that is pending counts as work.
    fn kinds(&self, hook: Hook) -> &'static [&'static str];

    // How many texts stand in a row of a kind that is pending, each of which a person typed by itself: what a question says would be lost.
    fn drafts(&self, row_key: &str, row: &Json) -> usize;

    // What two rows under one key become. The first is the one that stood there, and no word of either is lost.
    fn met(&self, row_key: &str, stood: &Json, came: &Json) -> Json;

    // What a row becomes once the service knows a record under another name.
    fn renamed(&self, record: &RenamedRecord, row_key: &str, value: &Json) -> KeptRow;
}

// Of a product that keeps none a change of hands could lose.
pub struct NoOwnRows;

impl OwnRows for NoOwnRows {
    fn kinds(&self, _hook: Hook) -> &'static [&'static str] {
        &[]
    }

    fn drafts(&self, _row_key: &str, _row: &Json) -> usize {
        unreachable!("no kind is named, so no row is asked about")
    }

    fn met(&self, _row_key: &str, _stood: &Json, _came: &Json) -> Json {
        unreachable!("no kind is named, so no row is asked about")
    }

    fn renamed(&self, _record: &RenamedRecord, _row_key: &str, _value: &Json) -> KeptRow {
        unreachable!("no kind is named, so no row is asked about")
    }
}

// One product's own rows, as its store's engine asks about them.
pub struct StoreHooks {
    product: ProductName,
    rows: Arc<dyn OwnRows>,
}

impl StoreHooks {
    pub fn new(product: ProductName, rows: Arc<dyn OwnRows>) -> StoreHooks {
        StoreHooks { product, rows }
    }
}

impl ProductHooks for StoreHooks {
    fn hooks(&self) -> Hooks {
        let named = Hook::ALL.into_iter().map(|hook| (hook, self.rows.kinds(hook)));
        let named = named.filter(|(_, kinds)| !kinds.is_empty());

        named.fold(Hooks::default(), |hooks, (hook, kinds)| {
            hooks.with_hook(hook, self.product.clone(), kinds)
        })
    }

    fn pending_rows(&self, _product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        rows.rows().keys().cloned().collect()
    }

    fn adopted_rows(&self, _product: &ProductName, met: &MetRows) -> RowValues {
        let mut rows: BTreeMap<Box<str>, Json> = met.kept().rows().clone();
        for (row_key, came) in met.incoming().rows() {
            let row = match rows.get(row_key) {
                Some(stood) => self.rows.met(row_key, stood, came),
                None => came.clone(),
            };
            rows.insert(row_key.clone(), row);
        }

        RowValues::new(rows)
    }

    fn ending_rows(&self, _product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        rows.rows().keys().cloned().collect()
    }

    // No product here changes its rows by an answer yet.
    fn push_result(
        &self,
        _product: &ProductName,
        _result: &HeardResult,
        _over: &HeardResults,
    ) -> ResultEdits {
        ResultEdits::default()
    }

    fn renamed_row(
        &self,
        _product: &ProductName,
        renamed: &RenamedRecord,
        row_key: &str,
        value: &Json,
    ) -> KeptRow {
        self.rows.renamed(renamed, row_key, value)
    }

    fn landed_row(&self, _product: &ProductName, row_key: &str, kept: &Json, moved: &Json) -> Json {
        self.rows.met(row_key, kept, moved)
    }
}
