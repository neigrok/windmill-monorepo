use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::id::ScopeKey;
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;

use crate::ports::store::{Revision, RevisionKey, TextField};
use crate::retention::Horizon;

// What a scope keeps of its replaced texts: each field's newest, then the scope's newest within a count, bytes and an age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevisionBudget {
    latest_per_field: usize,
    latest_per_scope: usize,
    bytes_per_scope: ByteCount,
    age: Duration,
}

impl RevisionBudget {
    pub fn new(
        latest_per_field: usize,
        latest_per_scope: usize,
        bytes_per_scope: ByteCount,
        age: Duration,
    ) -> Self {
        Self {
            latest_per_field,
            latest_per_scope,
            bytes_per_scope,
            age,
        }
    }

    pub fn latest_per_field(&self) -> usize {
        self.latest_per_field
    }

    pub fn latest_per_scope(&self) -> usize {
        self.latest_per_scope
    }

    pub fn bytes_per_scope(&self) -> ByteCount {
        self.bytes_per_scope
    }

    pub fn age(&self) -> Duration {
        self.age
    }
}

// What an admission makes of one text's history: the head it replaced joins it, or all of it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryChange {
    Archived(Revision),
    Forgotten,
}

// G6: how a batch cuts the histories it adds to, once its own revisions are in: by one policy, its binding's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevisionPrune {
    // Each field to its newest by rev.
    Latest(BTreeMap<TextField, usize>),
    Within(BudgetPrune),
}

// The texts a batch replaced, and the budget their fields and then their scopes are cut to, as of its admission's time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetPrune {
    budget: RevisionBudget,
    replaced: BTreeSet<TextField>,
    now: EpochMs,
}

impl BudgetPrune {
    pub fn new(budget: RevisionBudget, replaced: BTreeSet<TextField>, now: EpochMs) -> Self {
        Self {
            budget,
            replaced,
            now,
        }
    }

    pub fn budget(&self) -> &RevisionBudget {
        &self.budget
    }

    pub fn replaced(&self) -> &BTreeSet<TextField> {
        &self.replaced
    }

    pub fn scopes(&self) -> BTreeSet<&ScopeKey> {
        self.replaced.iter().map(|field| field.row().scope()).collect()
    }

    // None where the budget keeps a text longer than all the time there has been.
    pub fn horizon(&self) -> Option<Horizon> {
        Horizon::new(self.now, self.budget.age)
    }

    // Of all one scope holds, what goes: past the newest of a replaced field, then past the scope's newest within its budget.
    pub fn find_past(&self, newest_first: &BTreeSet<WeighedRevision<'_>>) -> Vec<RevisionKey> {
        let horizon = self.horizon();
        let mut field_counts: BTreeMap<&TextField, usize> = BTreeMap::new();
        let mut scope_count = 0_usize;
        let mut scope_bytes = 0_usize;

        let mut past = Vec::new();
        for revision in newest_first {
            if self.replaced.contains(revision.field) {
                let field_count = field_counts.entry(revision.field).or_default();
                *field_count += 1;
                if *field_count > self.budget.latest_per_field {
                    past.push(revision.key());
                    continue;
                }
            }

            scope_count += 1;
            scope_bytes = scope_bytes.saturating_add(revision.bytes);
            let Reverse(archived_at) = revision.archived_at;
            let expired = horizon.and_then(|horizon| horizon.expired(revision, Some(archived_at)));
            if scope_count > self.budget.latest_per_scope
                || scope_bytes > self.budget.bytes_per_scope.get()
                || expired.is_some()
            {
                past.push(revision.key());
            }
        }
        past
    }
}

// A kept revision as a budget weighs it, ordered newest first: by when it was replaced, its rev, then its text's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WeighedRevision<'r> {
    archived_at: Reverse<EpochMs>,
    rev: Reverse<Seq>,
    field: &'r TextField,
    bytes: usize,
}

impl<'r> WeighedRevision<'r> {
    pub fn new(revision: &'r Revision) -> Self {
        Self {
            archived_at: Reverse(revision.archived_at()),
            rev: Reverse(revision.key().rev()),
            field: revision.key().field(),
            bytes: revision.text().len(),
        }
    }

    pub fn key(&self) -> RevisionKey {
        let Reverse(rev) = self.rev;
        RevisionKey::new(self.field.clone(), rev)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{RecordId, RecordKey};
    use sync_core::json::{Json, Object};

    use super::*;
    use crate::ports::store::RowAddress;

    fn probe() -> Registry {
        let document = include_bytes!("../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn text_field(registry: &Registry, type_name: &str, id: &str, field: &str) -> TextField {
        let scope = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let type_decl = registry.type_decl(type_name).unwrap();
        let id = RecordId::new(&Json::String(id.into())).unwrap();
        let row = RowAddress::new(scope, RecordKey::new(type_decl.id(), id));
        TextField::new(row, type_decl.field(field).unwrap().id())
    }

    fn revision(field: &TextField, rev: u64, archived_at: u64, bytes: usize) -> Revision {
        let key = RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let archived_at = EpochMs::new(archived_at).unwrap();
        Revision::new(key, &"x".repeat(bytes), Object::default(), archived_at)
    }

    fn named(registry: &Registry, keys: &[RevisionKey]) -> Vec<String> {
        let names = keys.iter().map(|key| {
            let row = key.field().row().key();
            let type_decl = registry.type_decl_by_id(row.type_id());
            let field = type_decl.field_by_id(key.field().field()).unwrap();
            let id = row.id().canonical().as_str();
            format!(
                "{} {id} {} at {}",
                type_decl.name(),
                field.name(),
                key.rev().get()
            )
        });
        names.collect()
    }

    // A clock set back before rev 3 leaves it older than rev 2; one admission replaced the four texts at rev 5.
    #[test]
    fn the_newest_is_the_last_replaced_then_the_highest_rev_then_the_first_by_type_id_and_field() {
        let registry = probe();
        let title = text_field(&registry, "card", "big-task", "title");
        let body = text_field(&registry, "card", "big-task", "body");
        let small_body = text_field(&registry, "card", "small-task", "body");
        let memo = text_field(&registry, "mark", "big-task", "memo");
        let kept = [
            revision(&title, 2, 4000, 1),
            revision(&title, 3, 1000, 1),
            revision(&title, 4, 4000, 1),
            revision(&memo, 5, 5000, 1),
            revision(&small_body, 5, 5000, 2),
            revision(&title, 5, 5000, 3),
            revision(&body, 5, 5000, 4),
        ];

        let newest_first: BTreeSet<WeighedRevision<'_>> =
            kept.iter().map(WeighedRevision::new).collect();

        let keys: Vec<RevisionKey> = newest_first.iter().map(WeighedRevision::key).collect();
        assert_eq!(
            named(&registry, &keys),
            [
                r#"card "big-task" body at 5"#,
                r#"card "big-task" title at 5"#,
                r#"card "small-task" body at 5"#,
                r#"mark "big-task" memo at 5"#,
                r#"card "big-task" title at 4"#,
                r#"card "big-task" title at 2"#,
                r#"card "big-task" title at 3"#,
            ]
        );
    }

    // The field's cut comes first, so what it drops takes none of its scope's count or bytes.
    #[test]
    fn a_replaced_field_is_cut_to_its_newest_and_then_the_scope_to_its_newest_within_each_bound() {
        let registry = probe();
        let replaced = text_field(&registry, "card", "big-task", "title");
        let untouched = text_field(&registry, "card", "small-task", "title");
        let kept = [
            revision(&replaced, 9, 9000, 10),
            revision(&replaced, 8, 8000, 10),
            revision(&replaced, 7, 7000, 1000),
            revision(&untouched, 6, 6000, 10),
            revision(&untouched, 5, 5000, 10),
            revision(&untouched, 4, 4000, 10),
        ];
        let newest_first: BTreeSet<WeighedRevision<'_>> =
            kept.iter().map(WeighedRevision::new).collect();

        let past_revs = |latest_per_scope: usize, bytes_per_scope: usize, age: u64| {
            let budget = RevisionBudget::new(
                2,
                latest_per_scope,
                ByteCount::new(bytes_per_scope),
                Duration::from_millis(age),
            );
            let replaced = BTreeSet::from([replaced.clone()]);
            let prune = BudgetPrune::new(budget, replaced, EpochMs::new(9000).unwrap());
            let past = prune.find_past(&newest_first);
            past.iter().map(|key| key.rev().get()).collect::<Vec<u64>>()
        };

        assert_eq!(past_revs(5, 50, 5000), [7]);
        assert_eq!(past_revs(4, 50, 5000), [7, 4]);
        assert_eq!(past_revs(5, 49, 5000), [7, 4]);
        assert_eq!(past_revs(5, 50, 4999), [7, 4]);
        assert_eq!(past_revs(3, 20, 5000), [7, 6, 5, 4]);
        assert_eq!(past_revs(5, 50, 9001), [7]);
    }
}
