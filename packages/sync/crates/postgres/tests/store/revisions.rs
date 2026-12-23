use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, ProductName, RecordId, RecordKey};
use sync_core::json::{Json, Object};
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;
use sync_memory::store::MemoryStore;
use sync_memory::tables::{AccountTable, Tables};
use sync_postgres::store::PgStore;
use sync_server::ports::store::{
    Batch, Epoch, Revision, RevisionKey, RowAddress, ScopeHead, Store, TextField, WriteTransaction,
};
use sync_server::revisions::{BudgetPrune, RevisionBudget, RevisionPrune, WeighedRevision};

use crate::database::{probe_scope, with_registry_store, with_store};

fn empty_memory(store: &PgStore) -> MemoryStore<()> {
    let tables = Tables::new(Epoch::new("ep-1").unwrap(), AccountTable::default(), ());
    MemoryStore::new(Arc::clone(store.registry()), tables).unwrap()
}

// Every revision each store holds, by its key, once both committed the same batches.
async fn held_by_both(
    memory: &MemoryStore<()>,
    store: &PgStore,
    batches: impl Fn() -> Vec<Batch>,
) -> [Vec<Revision>; 2] {
    for batch in batches() {
        memory.maintain().await.unwrap().commit(batch).await.unwrap();
    }
    for batch in batches() {
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    let tables = memory.snapshot().unwrap();
    let in_memory = tables.revisions().all().cloned().collect();
    let mut write = store.maintain().await.unwrap();
    let in_postgres = write.revisions().find_all().await.unwrap();
    write.rollback().await.unwrap();
    [in_memory, in_postgres]
}

// A case of the journal's own vectors: what its account held, one text just replaced, and the revs it keeps.
struct JournalCase {
    name: Box<str>,
    revisions: Vec<Revision>,
    replaced: BTreeSet<TextField>,
    empties_a_day: bool,
    server_now: EpochMs,
    kept: Vec<u64>,
}

impl JournalCase {
    fn new(registry: &Registry, head: &ScopeHead, case: &Json) -> Self {
        let page = registry.type_decl("page").unwrap();
        let body = page.field("body").unwrap().id();
        let day_body = |day: &Json| {
            let key = RecordKey::new(page.id(), RecordId::new(day).unwrap());
            TextField::new(RowAddress::new(head.key().clone(), key), body)
        };
        let count = |told: &Json| told.as_number().unwrap().safe_count().unwrap();
        let input = case.get("input").unwrap();
        let revisions = input.get("revisions").unwrap().as_array().unwrap().iter().map(|told| {
            let rev = Seq::new(count(told.get("rev").unwrap())).unwrap();
            let bytes = usize::try_from(count(told.get("bytes").unwrap())).unwrap();
            let archived_at = EpochMs::new(count(told.get("archivedAt").unwrap())).unwrap();
            let key = RevisionKey::new(day_body(told.get("day").unwrap()), rev);
            Revision::new(key, &"x".repeat(bytes), Object::default(), archived_at)
        });
        let days = input.get("days").unwrap().as_array().unwrap();
        let emptied = input.get("emptied").unwrap().as_array().unwrap();
        let kept = case.get("expect").unwrap().get("kept").unwrap().as_array().unwrap();

        Self {
            name: case.get("name").and_then(Json::as_str).unwrap().into(),
            revisions: revisions.collect(),
            replaced: days.iter().map(day_body).collect(),
            empties_a_day: !emptied.is_empty(),
            server_now: EpochMs::new(count(input.get("serverNow").unwrap())).unwrap(),
            kept: kept.iter().map(count).collect(),
        }
    }

    // All but the first told stand, and one admission adds that one and prunes.
    fn batches(&self, head: &ScopeHead, budget: RevisionBudget) -> Vec<Batch> {
        let (added, standing) = self.revisions.split_first().unwrap();
        let mut seeded = Batch::new();
        seeded.put_scope(head.clone());
        for revision in standing {
            seeded.keep_revision(revision.clone());
        }

        let mut admitted = Batch::new();
        admitted.keep_revision(added.clone());
        let prune = BudgetPrune::new(budget, self.replaced.clone(), self.server_now);
        admitted.prune_revisions(RevisionPrune::Within(prune));

        vec![seeded, admitted]
    }
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn both_stores_keep_of_a_journals_replaced_texts_what_its_vectors_keep() {
    let registry = include_bytes!("../../../../../api-contract/sync/journal.registry.json");
    let registry = Arc::new(Registry::load(&Json::parse(registry).unwrap()).unwrap());
    let cases = include_bytes!("../../../../../api-contract/sync/corpus/journal/revisions.json");
    let cases = Json::parse(cases).unwrap();

    let john = AccountId::new("John Doe").unwrap();
    let head = ScopeHead::product(john, ProductName::new("journal").unwrap());
    let ninety_days = Duration::from_secs(90 * 24 * 60 * 60);
    let budget = RevisionBudget::new(10, 500, ByteCount::new(8 << 20), ninety_days);

    with_registry_store("journal_revisions", registry, async |store, pool| {
        let mut kept = Vec::new();
        let mut expected = Vec::new();
        let mut left_to_the_binding = Vec::new();
        for case in cases.as_array().unwrap() {
            let case = JournalCase::new(store.registry(), &head, case);
            if case.empties_a_day {
                left_to_the_binding.push(case.name.into_string());
                continue;
            }

            let memory = empty_memory(&store);
            sqlx::raw_sql("truncate sync.text_revisions").execute(&pool).await.unwrap();

            let held = held_by_both(&memory, &store, || case.batches(&head, budget)).await;

            for held in &held {
                let newest_first: BTreeSet<WeighedRevision<'_>> =
                    held.iter().map(WeighedRevision::new).collect();
                let revs = newest_first.iter().map(|revision| revision.key().rev().get());
                kept.push((case.name.clone(), revs.collect()));
                expected.push((case.name.clone(), case.kept.clone()));
            }
        }

        assert_eq!(kept.len(), 12);
        assert_eq!(kept, expected);
        assert_eq!(
            left_to_the_binding,
            ["an emptied day keeps none and every other day keeps all it had"]
        );
    })
    .await;
}

// Each bound alone, then all: ties of time and rev, a clock set back, texts put again, dropped and forgotten, two scopes.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_budget_keeps_the_same_texts_in_both_stores_through_random_lives() {
    with_store("revision_budgets", async |store, pool| {
        let heads = [probe_scope("John Doe"), probe_scope("Jane Doe")];
        let mut fields = Vec::new();
        for head in &heads {
            for (type_name, id, field) in [
                ("card", "big-task", "body"),
                ("card", "big-task", "title"),
                ("card", "Small-task", "title"),
                ("meta", "big-task", "title"),
            ] {
                let type_decl = store.registry().type_decl(type_name).unwrap();
                let id = RecordId::new(&Json::String(id.into())).unwrap();
                let key = RecordKey::new(type_decl.id(), id);
                let row = RowAddress::new(head.key().clone(), key);
                fields.push(TextField::new(row, type_decl.field(field).unwrap().id()));
            }
        }

        let whole_time = Duration::from_millis(u64::MAX);
        let budgets = [
            RevisionBudget::new(2, 1000, ByteCount::new(1000), whole_time),
            RevisionBudget::new(1000, 5, ByteCount::new(1000), whole_time),
            RevisionBudget::new(1000, 1000, ByteCount::new(20), whole_time),
            RevisionBudget::new(1000, 1000, ByteCount::new(1000), Duration::from_millis(6)),
            RevisionBudget::new(3, 8, ByteCount::new(40), Duration::from_millis(12)),
        ];

        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = |bound: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % bound
        };

        let mut mismatches = Vec::new();
        let mut pruned = [0; 5];
        let mut forgotten_count = 0;
        for (at, budget) in budgets.iter().enumerate() {
            let memory = empty_memory(&store);
            sqlx::raw_sql("truncate sync.text_revisions").execute(&pool).await.unwrap();

            let mut now = 1000;
            let mut held: Vec<Revision> = Vec::new();
            for step in 1..=60 {
                now = now + next(4) - next(2) * next(4);
                let archived_at = EpochMs::new(now).unwrap();
                let rev = Seq::new(1 + step / 2).unwrap();

                let mut puts = BTreeMap::new();
                for _ in 0..=next(3) {
                    let field = &fields[usize::try_from(next(8)).unwrap()];
                    let key = RevisionKey::new(field.clone(), rev);
                    let text = "x".repeat(usize::try_from(next(9)).unwrap());
                    let put = Revision::new(key.clone(), &text, Object::default(), archived_at);
                    puts.insert(key, put);
                }
                let dropped = held.get(usize::try_from(next(60)).unwrap()).map(Revision::key);
                let dropped = dropped.filter(|key| !puts.contains_key(key));

                let mut replaced: BTreeSet<TextField> =
                    puts.keys().map(|key| key.field().clone()).collect();
                if next(4) == 0 {
                    replaced.insert(fields[usize::try_from(next(8)).unwrap()].clone());
                }
                let is_pruned = next(5) > 0;

                let mut forgotten = BTreeSet::new();
                if next(6) == 0 {
                    forgotten.insert(fields[usize::try_from(next(8)).unwrap()].clone());
                    forgotten.insert(fields[usize::try_from(next(8)).unwrap()].clone());
                }

                let batches = || {
                    let mut batch = Batch::new();
                    for head in &heads {
                        batch.put_scope(head.clone());
                    }
                    for revision in puts.values() {
                        batch.keep_revision(revision.clone());
                    }
                    if let Some(key) = dropped {
                        batch.drop_revision(key.clone());
                    }
                    for field in &forgotten {
                        batch.forget_text(field.clone());
                    }
                    if is_pruned {
                        let prune = BudgetPrune::new(*budget, replaced.clone(), archived_at);
                        batch.prune_revisions(RevisionPrune::Within(prune));
                    }
                    vec![batch]
                };
                let [in_memory, in_postgres] = held_by_both(&memory, &store, batches).await;

                if in_memory != in_postgres {
                    mismatches.push(format!("budget {at} at step {step}"));
                }
                let mut standing: BTreeSet<&RevisionKey> =
                    held.iter().map(Revision::key).chain(puts.keys()).collect();
                standing.retain(|key| dropped != Some(*key));
                let standing_count = standing.len();
                standing.retain(|key| !forgotten.contains(key.field()));
                forgotten_count += standing_count - standing.len();
                pruned[at] += standing.len() - in_memory.len();
                held = in_memory;
            }
        }

        assert_eq!(mismatches, Vec::<String>::new());
        assert!(pruned.iter().all(|pruned| *pruned > 20), "{pruned:?}");
        assert!(forgotten_count > 100, "{forgotten_count}");
    })
    .await;
}
