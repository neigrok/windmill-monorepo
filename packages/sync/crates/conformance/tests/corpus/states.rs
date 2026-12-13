use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::families::state::round_trips;

#[test]
fn every_server_state_in_the_corpus_round_trips_through_the_memory_store() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

    let mut carrying = Vec::new();
    let mut mismatched = Vec::new();
    for path in corpus.files().unwrap() {
        let file = corpus.read(&path).unwrap();
        let trips = round_trips(&file).unwrap();
        if !trips.is_empty() {
            carrying.push(path.as_str().to_string());
        }

        let failing = trips.iter().filter(|trip| !trip.holds());
        mismatched
            .extend(failing.map(|trip| format!("{} {}", path.as_str(), trip.entry().as_str())));
    }

    assert_eq!(mismatched, Vec::<String>::new());
    assert_eq!(
        carrying,
        [
            "admit/access.json",
            "admit/caps.json",
            "admit/check.json",
            "admit/commands.json",
            "admit/cross-scope.json",
            "admit/guards.json",
            "admit/identity.json",
            "admit/lifecycle.json",
            "admit/record-bound.json",
            "admit/references.json",
            "admit/requests.json",
            "admit/restore.json",
            "admit/scoped-receipts.json",
            "admit/serial.json",
            "admit/server-stamps.json",
            "admit/shape.json",
            "admit/text.json",
            "gym/admit.json",
            "journal/admit.json",
            "live/death.json",
            "protocol/hello.jsonl",
            "protocol/join.jsonl",
            "protocol/live.jsonl",
            "protocol/pull.jsonl",
            "protocol/push.jsonl",
            "protocol/skew.jsonl",
            "protocol/whole.jsonl",
            "pull/hello.json",
            "pull/serve.json",
            "push/serve.json",
            "roadmap/admit.json",
        ]
    );
}
