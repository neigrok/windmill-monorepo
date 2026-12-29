use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::ProductName;
use sync_core::jcs::Canonical;

use crate::errors::Stopped;
use crate::hooks::questions::AskedHooks;
use crate::store::key::Handle;
use crate::store::slice::SliceReader;

// The work of a replica that stands in its products' device rows and in no entry yet, which each product's hook names: a draft, a workout begun signed out. An account change counts each such row beside the entries, and pins it by its key and by all it holds, so one typed in since is other work.
#[derive(Debug)]
pub struct PendingWork(BTreeMap<ProductName, BTreeMap<Box<str>, RowHash>>);

impl PendingWork {
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        hooks: AskedHooks<'_>,
        handle: &Handle,
    ) -> Result<Self, Stopped> {
        let pending = hooks.pending_rows(reader, registry, handle)?.into_iter();

        let hashed = pending.map(|(product, rows)| {
            let rows = rows.rows().iter();
            let rows = rows.map(|(key, value)| (key.clone(), RowHash::new(&Canonical::new(value))));
            (product, rows.collect())
        });
        Ok(Self(hashed.collect()))
    }

    // The products that have some, in the order of their names.
    pub fn products(&self) -> impl Iterator<Item = &ProductName> {
        self.0.keys()
    }

    // Whether a device row is some of it.
    pub fn holds(&self, product: &str, row_key: &str) -> bool {
        let mut products = self.0.iter();
        products.any(|(named, rows)| named.as_str() == product && rows.contains_key(row_key))
    }

    // What a question counts a product's by: the row's product, its key and the hash of its value.
    pub fn pins(&self, product: &ProductName) -> Vec<Box<str>> {
        let rows = self.0.get(product).into_iter().flatten();
        let pins = rows.map(|(key, hash)| format!("device:{}:{key}:{hash}", product.as_str()));
        pins.map(Box::from).collect()
    }
}
