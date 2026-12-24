use std::collections::BTreeMap;

use sync_core::id::ScopeKey;
use sync_core::json::{Json, ObjectBuilder};

// How many alive records and how many spent ids of one type a scope holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TypeCounts {
    alive: u64,
    spent: u64,
}

impl TypeCounts {
    pub fn alive(self) -> u64 {
        self.alive
    }

    pub fn spent(self) -> u64 {
        self.spent
    }
}

// The counts of each type a scope holds any of, by scope and type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordCounts {
    scopes: BTreeMap<ScopeKey, BTreeMap<Box<str>, TypeCounts>>,
}

impl RecordCounts {
    pub fn new() -> RecordCounts {
        RecordCounts::default()
    }

    pub fn add(&mut self, scope: &ScopeKey, type_name: &str, alive: u64, spent: u64) {
        let types = self.scopes.entry(scope.clone()).or_default();
        let counts = types.entry(type_name.into()).or_default();
        counts.alive += alive;
        counts.spent += spent;
    }

    pub fn type_counts(&self, scope: &ScopeKey, type_name: &str) -> TypeCounts {
        let types = self.scopes.get(scope);
        types.and_then(|types| types.get(type_name)).copied().unwrap_or_default()
    }

    // The first scope and type the two count otherwise, whichever of them holds it.
    pub fn find_difference<'c>(
        &'c self,
        other: &'c RecordCounts,
    ) -> Option<(&'c ScopeKey, &'c str)> {
        let places = [self, other].into_iter().flat_map(|counts| {
            let scopes = counts.scopes.iter();
            scopes.flat_map(|(scope, types)| types.keys().map(move |name| (scope, &**name)))
        });

        let mut differing = places.filter(|(scope, name)| {
            self.type_counts(scope, name) != other.type_counts(scope, name)
        });
        differing.next()
    }

    // One scope's counts, by type.
    pub fn scope_json(&self, scope: &ScopeKey) -> Json {
        let mut by_type = ObjectBuilder::new();
        for (type_name, counts) in self.scopes.get(scope).into_iter().flatten() {
            let counted = ObjectBuilder::new()
                .count("alive", counts.alive)
                .count("spent", counts.spent)
                .object();
            by_type = by_type.json(type_name, counted);
        }
        by_type.object()
    }
}
