use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_memory::state::KeptSection;

use crate::support::claim;

// The rails corpus's admit vectors over the store, the names of those it does not reproduce.
async fn claim_rails<C: CorpusStore<KeptSection>>(stores: &C) -> Vec<String> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus"
    );
    let file: CorpusFile =
        Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap();
    let vectors: Vec<_> = file.vectors().unwrap().iter().collect();

    claim(&file, &vectors, stores).await
}

#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_the_memory_store_but_for_dead_wearers() {
    let differing = claim_rails(&InMemory).await;

    assert_eq!(
        differing,
        [
            "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none"
        ]
    );
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_postgres_but_for_dead_wearers() {
    let differing =
        crate::support::with_postgres("rails", async |stores| claim_rails(stores).await).await;

    assert_eq!(
        differing,
        [
            "recolourKind writes the kind's hue and the colour of every step wearing it, present or not, and revives none"
        ]
    );
}
