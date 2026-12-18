use std::collections::BTreeMap;
use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::{CorpusStore, InMemory};
use sync_core::json::Json;
use sync_memory::state::KeptSection;

use crate::support::claim;

// The rails corpus over the store; the listed vector's death declares a branch-owning opener the reference does not.
async fn claim_rails<C: CorpusStore<KeptSection>>(stores: &C) -> Vec<String> {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/roadmap/sync/corpus"
    );
    let file: CorpusFile =
        Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap();
    let vectors: Vec<_> = file.vectors().unwrap().iter().collect();

    let unchanged = [
        r#"{"beforeSeq":2,"rows":[],"scope":"self/overlay/t_0000000000000001","seq":2}"#,
        r#"{"beforeSeq":4,"rows":[],"scope":"tree/t_0000000000000001","seq":4}"#,
        r#"{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000002","seq":2}"#,
        r#"{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000003","seq":2}"#,
    ];
    let listed = BTreeMap::from([(
        "undoCreateRoadmap kills it while the only step that points at it owns a subtree, whose pointer is not read, and deletes no step".to_owned(),
        unchanged.iter().map(|entry| Json::parse(entry.as_bytes()).unwrap()).collect(),
    )]);

    claim(&file, &vectors, &listed, stores).await
}

#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_the_memory_store_but_for_a_pointer_s_receipt()
 {
    let differing = claim_rails(&InMemory).await;

    assert_eq!(differing, Vec::<String>::new());
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn the_rails_corpus_answers_and_leaves_its_state_on_postgres_but_for_a_pointer_s_receipt() {
    let differing =
        crate::support::with_postgres("rails", async |stores| claim_rails(stores).await).await;

    assert_eq!(differing, Vec::<String>::new());
}
