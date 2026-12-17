use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::state::{StateProduct, WrittenState, server_states};
use sync_conformance::names::CorpusPath;
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeKey;
use sync_core::jcs::Canonical;
use sync_memory::state::{KeptSection, ProductSection, ServerState};
use sync_memory::store::{MemoryStore, finished};
use sync_memory::tables::Tables;
use sync_probe::memory::MemoryProbeTables;
use sync_probe::tables::ProbeWrite;
use sync_server::ports::store::{ReadTransaction, Store, Tally};

use crate::database::with_database;

// What came back of the corpus's server states from one store, and each difference.
#[derive(Default)]
struct Returned {
    states: usize,
    sections_without_tables: usize,
    visible_tallies: usize,
    findings: usize,
    differences: Vec<String>,
}

// Each scope's hello reads in a store: whether it holds a visible row of any declared type, and each
// declared type's tally of its visible rows.
async fn hello_reads<S: Store>(store: &S, scopes: &[ScopeKey]) -> Vec<(bool, Vec<Tally>)> {
    let types: Vec<_> = store.registry().types().iter().map(|declared| declared.id()).collect();
    let mut read = store.read().await.unwrap();

    let mut reads = Vec::new();
    for scope in scopes {
        let holds = read.holds_visible(scope, &types).await.unwrap();
        let mut tallies = Vec::new();
        for type_id in &types {
            tallies.push(read.tally_visible(scope, *type_id).await.unwrap());
        }
        reads.push((holds, tallies));
    }
    reads
}

impl Returned {
    // Each state the corpus writes, once however many entries write it, through a store and back.
    async fn new<C>(stores: &C) -> Self
    where
        C: CorpusStore<MemoryProbeTables> + CorpusStore<KeptSection>,
    {
        let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
        let mut registries = BTreeMap::new();
        let mut seen = BTreeSet::new();

        let mut returned = Self::default();
        for path in corpus.files().unwrap() {
            let file = corpus.read(&path).unwrap();
            for written in server_states(&file).unwrap() {
                let text = Canonical::new(written.state()).as_str().to_string();
                if !seen.insert((written.product().clone(), text)) {
                    continue;
                }

                let product = written.product();
                let registry = registries
                    .entry(product.clone())
                    .or_insert_with(|| product.registry().unwrap());
                match product {
                    StateProduct::Probe => {
                        let probe: Tables<MemoryProbeTables> =
                            returned.put(stores, registry, &path, &written).await;
                        let found =
                            |write: &&ProbeWrite| matches!(write, ProbeWrite::Finding { .. });
                        let writes = probe.product().writes();
                        returned.findings += writes.iter().filter(found).count();
                    }
                    StateProduct::Kept(_) | StateProduct::Composed => {
                        let _kept: Tables<KeptSection> =
                            returned.put(stores, registry, &path, &written).await;
                    }
                }
            }
        }
        returned
    }

    // One state seeded, then read back whole, its hello reads as the memory store answers them.
    async fn put<P, C>(
        &mut self,
        stores: &C,
        registry: &Arc<Registry>,
        path: &CorpusPath,
        written: &WrittenState<'_>,
    ) -> Tables<P>
    where
        P: ProductSection + PartialEq,
        C: CorpusStore<P>,
    {
        let entry = format!("{} {}", path.as_str(), written.entry().as_str());
        let seeded = ServerState::<P>::seeded(written.state(), Arc::clone(registry)).unwrap();
        let clock = *seeded.clock();
        let tables = seeded.store().snapshot().unwrap();
        let scopes: Vec<ScopeKey> = tables.rows().scope_keys().cloned().collect();
        let expected = hello_reads(seeded.store(), &scopes).await;

        let store = stores.seed(seeded).await.unwrap();
        let state = stores.state(&store, clock).await.unwrap();
        let mut held = state.store().snapshot().unwrap();
        if held.product() != tables.product() {
            if written.product().has_tables() {
                self.differences.push(format!("{entry}: the product's tables"));
            } else {
                self.sections_without_tables += 1;
                held.replace_product(Arc::clone(tables.shared_product()));
            }
        }

        let read_back = MemoryStore::new(Arc::clone(registry), held.clone());
        let from_store = hello_reads(&store, &scopes).await;
        let from_tables = hello_reads(&read_back, &scopes).await;
        if from_store != expected || from_tables != expected {
            let found = format!("{from_store:?}, read back {from_tables:?}, for {expected:?}");
            self.differences.push(format!("{entry}: hello reads {found}"));
        }

        let dumped = ServerState::new(read_back, clock).dump().unwrap();
        if dumped != Canonical::new(written.state()) {
            self.differences.push(format!("{entry}: {}", dumped.as_str()));
        }

        let tallies = from_store.iter().flat_map(|(_, tallies)| tallies);
        self.visible_tallies += tallies.filter(|tally| tally.count() > 0).count();
        self.states += 1;
        held
    }
}

#[test]
fn every_server_state_in_the_corpus_round_trips_through_the_memory_store() {
    let returned = finished(Returned::new(&InMemory));

    assert_eq!(returned.differences, Vec::<String>::new());
    assert_eq!(returned.states, 646);
    assert_eq!(returned.sections_without_tables, 0);
    assert_eq!(returned.visible_tallies, 3218);
    assert_eq!(returned.findings, 243);
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn every_server_state_in_the_corpus_round_trips_through_postgres() {
    with_database("corpus_states", async |options, _| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();

        let returned = Returned::new(&stores).await;

        assert_eq!(returned.differences, Vec::<String>::new());
        assert_eq!(returned.states, 646);
        assert_eq!(returned.sections_without_tables, 282);
        assert_eq!(returned.visible_tallies, 3218);
        assert_eq!(returned.findings, 243);
        stores.close().await;
    })
    .await;
}
