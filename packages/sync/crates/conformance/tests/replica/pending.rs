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

    // The step runner runs 185 vectors of fifteen files, the nine of commit/guards, the ten of commit/ids and the thirteen of commit/supersede among them, so those three files wait no longer. All twelve of lineage/signout are too. Five of lineage/start's six are among them, and its other one waits for the sender; thirteen of lineage/signin's seventeen, whose other four cancel a sign-in or count its work alone; and three of lineage/binding's four, whose other one re-identifies a replica. Five of hold/release and six of hold/undo are among them too, and both files still wait in part, for the push. So are twelve of commit/retire, whose last one waits for the push: that file is counted still. One of refusal/fold's thirty is, the one that reads and dismisses notices and sends nothing.
    let vectors: usize = pending.iter().map(|(_, vectors)| vectors).sum();
    assert_eq!(pending.len(), 28);
    assert_eq!(vectors, 485);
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
