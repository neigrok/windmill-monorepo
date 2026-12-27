use std::path::{Path, PathBuf};

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::ledger::LEDGER;
use sync_conformance::names::CorpusPath;
use sync_conformance::probe::CONTRACT;

// A pull request that claims a file or a product's client vectors changes its figure here in the same change.
#[test]
fn the_ledger_holds_how_much_of_the_client_corpus_still_waits_for_its_claim() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

    let pending = LEDGER.pending(&corpus).unwrap();

    // The step runner runs 135 vectors of twelve files, the nine of commit/guards and the ten of commit/ids among them, so those two files wait no longer. Four of lineage/start's six are among them, and its other two wait for the sender and for the sign-in. Five of hold/release and six of hold/undo are among them too, and both files still wait in part, for the push and for a command. So are eleven of commit/retire and eleven of commit/supersede, whose other two each wait for the push and for a command: those files are counted still. One of refusal/fold's thirty is, the one that reads and dismisses notices and sends nothing.
    let vectors: usize = pending.iter().map(|(_, vectors)| vectors).sum();
    assert_eq!(pending.len(), 30);
    assert_eq!(vectors, 535);
}

#[test]
fn each_products_client_vectors_wait_for_the_whole_replica() {
    let client_vectors = |product: &str| {
        let corpus = Corpus::new(Path::new(CONTRACT).join(product).join("sync/corpus"));
        corpus.read(&CorpusPath::new("client.json")).unwrap().vectors().unwrap().len()
    };

    assert_eq!(client_vectors("roadmap"), 16);
    assert_eq!(client_vectors("journal"), 6);
}
