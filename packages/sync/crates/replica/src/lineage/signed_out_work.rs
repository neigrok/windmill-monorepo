use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;
use sync_core::json::{Json, ObjectBuilder};

use crate::lineage::pending_work::PendingWork;
use crate::model::counted::Counted;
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

    pub fn by_type(&self) -> &BTreeMap<Box<str>, u64> {
        &self.0
    }

    pub fn to_json(&self) -> Json {
        let count = self.0.iter().fold(ObjectBuilder::new(), |count, (type_name, records)| {
            count.count(type_name, *records)
        });
        count.object()
    }
}

// What a sign-in asks of one product: the work made in it while nobody was signed in, in its entries and in its device rows, which is added to the account or discarded whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOutWork {
    product: ProductName,
    count: RecordCount,
    pending: u64,
    counted: Counted,
}

impl SignedOutWork {
    // The work a queue holds of a product, in the order it was committed, and then what its device rows hold; none where neither holds any.
    pub fn new(
        registry: &Registry,
        product: &ProductName,
        entries: &[OutboxEntry],
        pending: &PendingWork,
    ) -> Option<Self> {
        let entries: Vec<&OutboxEntry> =
            entries.iter().filter(|entry| registry.owns(product, entry.intent().scope())).collect();
        let pending = pending.pins(product);
        if entries.is_empty() && pending.is_empty() {
            return None;
        }

        let counted = entries.iter().map(|entry| entry.local_id().text().into());
        Some(Self {
            product: product.clone(),
            count: RecordCount::new(&entries),
            pending: pending.len() as u64,
            counted: Counted::new(counted.chain(pending).collect()),
        })
    }

    pub fn product(&self) -> &ProductName {
        &self.product
    }

    pub fn count(&self) -> &RecordCount {
        &self.count
    }

    pub fn counted(&self) -> &Counted {
        &self.counted
    }

    // The corpus's form of a decision due.
    pub fn to_json(&self) -> Json {
        let due = ObjectBuilder::new()
            .str("kind", "signed-out")
            .str("product", self.product.as_str())
            .json("count", self.count.to_json())
            .json("counted", self.counted.to_json());
        match self.pending {
            0 => due.object(),
            pending => due.count("pending", pending).object(),
        }
    }
}
