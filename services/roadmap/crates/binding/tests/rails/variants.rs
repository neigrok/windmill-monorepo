use std::collections::BTreeMap;
use std::process::Command;

use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::families::admit::{AdmitVector, admitted};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::InMemory;
use sync_core::jcs::Canonical;

use crate::support::{RailsAdmission, claim};

// The cases `variants.mjs` derives from rails vectors, each expecting the reference's own admission.
fn variants() -> CorpusFile {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/rails/variants.mjs");
    let derived = Command::new("node").arg(script).output().unwrap();
    assert!(
        derived.status.success(),
        "{}",
        String::from_utf8_lossy(&derived.stderr)
    );

    let path = CorpusPath::new("variants.json");
    CorpusFile::new(path.clone(), Document::new(&path, &derived.stdout).unwrap())
}

// Discovery declares a dead subtree of his own nowhere, so the Undo skips it as changed rather than refusing it dead.
#[tokio::test]
async fn an_undo_of_a_subtree_dead_since_its_creation_skips_it_as_the_reference_does() {
    let file = variants();
    let vectors = file.vectors().unwrap();
    let undo = &vectors[0];

    let differing = claim(&file, &[undo], &BTreeMap::new(), &InMemory).await;

    assert_eq!(
        undo.expect().get("result").map(|result| Canonical::new(result).as_str().to_owned()),
        Some(r#"{"detail":{"command":{"inverse":{"outcomes":[{"code":"record-changed","index":0,"s":"skipped"}]}},"windmillKit":{"effects":[{"beforeSeq":7,"rows":[],"scope":"self/roadmap","seq":7},{"beforeSeq":5,"rows":[],"scope":"tree/t_0000000000000001","seq":5}],"v":1}},"s":"ok","seq":7,"write":[]}"#.to_owned())
    );
    assert_eq!(differing, Vec::<String>::new());
}

// Listed until the replay is answered before the locks: the engine holds a replay to guards the reference skips.
#[tokio::test]
async fn a_replay_past_a_guard_that_no_longer_holds_is_refused_stale_where_the_reference_replays() {
    let file = variants();
    let vectors = file.vectors().unwrap();
    let replay = &vectors[1];

    let admission = AdmitVector::new(&file, replay).unwrap();
    let answered = admitted(&RailsAdmission, &admission, replay, &InMemory).await;

    let results = [answered.get("result"), replay.expect().get("result")]
        .map(|result| result.map(|result| Canonical::new(result).as_str().to_owned()));
    assert_eq!(
        results,
        [
            Some(r#"{"code":"stale","detail":{"current":null,"field":"folder","id":"t_0000000000000001","t":"tree"},"s":"refused"}"#.to_owned()),
            Some(r#"{"detail":{"windmillKit":{"effects":[{"beforeSeq":6,"rows":[],"scope":"self/roadmap","seq":6},{"beforeSeq":1,"rows":[],"scope":"self/overlay/t_0000000000000001","seq":1},{"beforeSeq":4,"rows":[],"scope":"tree/t_0000000000000001","seq":4},{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000002","seq":2},{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000003","seq":2},{"beforeSeq":null,"rows":[],"scope":"tree/t_00000000000000a1","seq":null}],"v":1}},"s":"ok","seq":6,"write":[{"born":"2000:0:srv","from":"t_00000000000000a1","id":"t_0000000000000002","t":"tree"}]}"#.to_owned()),
        ]
    );
}
