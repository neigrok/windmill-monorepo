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

    // The step runner runs 373 vectors of twenty-six files. Fifteen of those wait no longer, and each of the others waits for what its vectors ask that no request answers yet: a pull, a frame of the live channel or a set of scopes brought in line, which is the puller's (step 7); an act and its Undo (step 4's J); a command's predictions in scopes beside its own and a product's push hooks (step 6's B). Of refusal/undecodable none runs: what a damaged row costs its scope is the puller's too, as refusal/pull-faults is, which holds no steps.
    let vectors: usize = pending.iter().map(|(_, vectors)| vectors).sum();
    assert_eq!(pending.len(), 16);
    assert_eq!(vectors, 297);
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
