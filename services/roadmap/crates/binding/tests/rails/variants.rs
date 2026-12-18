use std::process::Command;

use sync_conformance::corpus::{CorpusFile, Document};
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::InMemory;
use sync_core::jcs::Canonical;
use sync_core::json::Json;

use crate::support::claim;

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

    let differing = claim(&file, &[undo], &InMemory).await;

    assert_eq!(
        undo.expect().get("result").map(|result| Canonical::new(result).as_str().to_owned()),
        Some(r#"{"detail":{"command":{"inverse":{"outcomes":[{"code":"record-changed","index":0,"s":"skipped"}]}},"windmillKit":{"effects":[{"beforeSeq":7,"rows":[],"scope":"self/roadmap","seq":7},{"beforeSeq":5,"rows":[],"scope":"tree/t_0000000000000001","seq":5}],"v":1}},"s":"ok","seq":7,"write":[]}"#.to_owned())
    );
    assert_eq!(differing, Vec::<String>::new());
}

// Step 7 finds the subtree the step owns before the guards, so a guard its first call passed refuses nothing.
#[tokio::test]
async fn a_replay_past_a_guard_that_no_longer_holds_answers_the_subtree_as_the_reference_does() {
    let file = variants();
    let vectors = file.vectors().unwrap();
    let replay = &vectors[1];

    let differing = claim(&file, &[replay], &InMemory).await;

    assert_eq!(
        replay.expect().get("result").map(|result| Canonical::new(result).as_str().to_owned()),
        Some(r#"{"detail":{"windmillKit":{"effects":[{"beforeSeq":6,"rows":[],"scope":"self/roadmap","seq":6},{"beforeSeq":1,"rows":[],"scope":"self/overlay/t_0000000000000001","seq":1},{"beforeSeq":4,"rows":[],"scope":"tree/t_0000000000000001","seq":4},{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000002","seq":2},{"beforeSeq":2,"rows":[],"scope":"tree/t_0000000000000003","seq":2},{"beforeSeq":null,"rows":[],"scope":"tree/t_00000000000000a1","seq":null}],"v":1}},"s":"ok","seq":6,"write":[{"born":"2000:0:srv","from":"t_00000000000000a1","id":"t_0000000000000002","t":"tree"}]}"#.to_owned())
    );
    assert_eq!(differing, Vec::<String>::new());
}

// A thread the intent moves onto a roadmap it kills is read by its id, since no stored ref names the roadmap yet.
#[tokio::test]
async fn a_thread_moved_onto_a_root_its_intent_kills_ends_with_its_messages() {
    let file = variants();
    let vectors = file.vectors().unwrap();
    let moved = vectors
        .iter()
        .find(|vector| {
            vector.name().as_str()
                == "a thread the dying root's intent moves onto it ends with its messages"
        })
        .unwrap();

    let differing = claim(&file, &[moved], &InMemory).await;

    let spent = moved.expect().get("state").and_then(|state| state.get("spent"));
    let account = spent.and_then(|spent| spent.get("acct:A/roadmap")).and_then(Json::as_array);
    let ended: Vec<&str> =
        account.unwrap().iter().map(|row| row.get("id").and_then(Json::as_str).unwrap()).collect();
    assert_eq!(
        ended,
        [
            "message0001",
            "message0002",
            "message0003",
            "message0004",
            "proposal001",
            "proposal002",
            "thread0001",
            "thread0003",
            "thread0004",
            "fate000001"
        ]
    );
    assert_eq!(differing, Vec::<String>::new());
}

// His step in a subtree under a roadmap that stays dies with the root its pointer opens, found in his overlay of it.
#[tokio::test]
async fn a_root_s_death_deletes_a_step_of_a_subtree_whose_pointer_opens_it_as_the_reference_does() {
    let file = variants();
    let vectors = file.vectors().unwrap();
    let nested = vectors
        .iter()
        .find(|vector| {
            vector.name().as_str()
                == "a root's death deletes a step of a subtree under a roadmap that stays whose pointer opens it"
        })
        .unwrap();

    let differing = claim(&file, &[nested], &InMemory).await;

    let rows = nested.expect().get("state").and_then(|state| state.get("rows"));
    let steps = rows.and_then(|rows| rows.get("tree:t_0000000000000008")).and_then(Json::as_array);
    let dead: Vec<&str> = steps
        .unwrap()
        .iter()
        .filter(|row| {
            let life = row.get("life").and_then(Json::as_array);
            life.and_then(|life| life.first()).and_then(Json::as_str) == Some("dead")
        })
        .map(|row| row.get("id").and_then(Json::as_str).unwrap())
        .collect();
    assert_eq!(dead, ["crate"]);
    assert_eq!(differing, Vec::<String>::new());
}
