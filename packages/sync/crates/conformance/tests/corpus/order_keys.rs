use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::names::CorpusPath;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;

// The library makes the key after a list's last one alone, so it claims the vectors whose upper end is open.
#[test]
fn a_key_after_the_last_one_is_the_reference_s() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let file = corpus.read(&CorpusPath::new("fracindex/between.json")).unwrap();

    let vectors = file.vectors().unwrap();
    let open = vectors.iter().filter(|vector| vector.input().get("b") == Some(&Json::Null));

    let mut answered = Vec::new();
    let mut expected = Vec::new();
    for vector in open {
        let last = vector.input().get("a").and_then(Json::as_str).map(OrderKey::new).transpose();
        let after = last.map(|last| OrderKey::after(last.as_ref()));

        let name = vector.name().as_str().to_owned();
        answered.push((name.clone(), after.ok().map(|key| key.as_str().to_owned())));
        expected.push((
            name,
            vector.expect().get("key").and_then(Json::as_str).map(str::to_owned),
        ));
    }

    assert_eq!(answered.len(), 15);
    assert_eq!(answered, expected);
}
