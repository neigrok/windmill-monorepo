use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{ProductName, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};

use crate::lineage::counted::Counted;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::references::RecordName;

// How many records entries create or change, by type: each record once in each scope it lives in, whatever command or projection of another scope wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordCount(BTreeMap<Box<str>, u64>);

impl RecordCount {
    pub fn new(entries: &[&OutboxEntry]) -> Self {
        let effects = entries.iter().flat_map(|entry| entry.effects());
        let records: BTreeSet<(String, &RecordName)> =
            effects.map(|(scope, delta)| (scope.to_string(), delta.name())).collect();

        let mut count: BTreeMap<Box<str>, u64> = BTreeMap::new();
        for (_, name) in records {
            *count.entry(name.type_name().into()).or_default() += 1;
        }
        Self(count)
    }

    pub fn to_json(&self) -> Json {
        let count = self.0.iter().fold(ObjectBuilder::new(), |count, (type_name, records)| {
            count.count(type_name, *records)
        });
        count.object()
    }
}

// What a sign-in asks of one product: the work made in it while nobody was signed in, which is added to the account or discarded whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOutWork {
    product: ProductName,
    count: RecordCount,
    counted: Counted,
}

impl SignedOutWork {
    // The work a queue holds of a product, in the order it was committed; none where it holds none.
    pub fn new(
        registry: &Registry,
        product: &ProductName,
        entries: &[OutboxEntry],
    ) -> Option<Self> {
        let entries: Vec<&OutboxEntry> = entries
            .iter()
            .filter(|entry| Self::is_of(registry, entry.intent().scope(), product))
            .collect();
        if entries.is_empty() {
            return None;
        }

        let counted = entries.iter().map(|entry| entry.local_id().text().into());
        Some(Self {
            product: product.clone(),
            count: RecordCount::new(&entries),
            counted: Counted::new(counted.collect()),
        })
    }

    // Whether what was written in a scope is a product's work: its own scope's, or a tree's of the type it governs trees by. An entry is one product's whole, wherever else a command of it wrote.
    pub fn is_of(registry: &Registry, scope: &ScopeRef, product: &ProductName) -> bool {
        registry.owning_product(scope).is_some_and(|owning| owning.name() == product)
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn counted(&self) -> &Counted {
        &self.counted
    }

    // The corpus's form of a decision due.
    pub fn to_json(&self) -> Json {
        ObjectBuilder::new()
            .str("kind", "signed-out")
            .str("product", self.product.as_str())
            .json("count", self.count.to_json())
            .json("counted", self.counted.to_json())
            .object()
    }
}
