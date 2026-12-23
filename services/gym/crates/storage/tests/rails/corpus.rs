use std::path::PathBuf;

use binding::binding::GymTables;
use sync_conformance::corpus::{Corpus, CorpusFile};
use sync_conformance::families::admit::{AdmitProduct, AdmitVector};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::SentIntent;
use sync_conformance::names::CorpusPath;
use sync_conformance::stores::InMemory;
use sync_core::clock::EpochMs;
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_server::ports::product::Origin;

use crate::log::Log;
use crate::memory_tables::MemoryTables;
use crate::section::GymSection;
use crate::support::{GymAdmission, claim};

fn corpus() -> CorpusFile {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/api-contract/gym/sync/corpus"
    );
    Corpus::new(PathBuf::from(root)).read(&CorpusPath::new("admit.json")).unwrap()
}

#[tokio::test]
async fn the_corpus_answers_and_leaves_its_state_on_the_memory_store() {
    let file = corpus();
    let vectors: Vec<_> = file.vectors().unwrap().iter().collect();

    let tables = || GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables);
    let differing = claim(&file, &vectors, &InMemory, tables).await;

    assert_eq!(vectors.len(), 413);
    assert_eq!(differing, Vec::<String>::new());
}

#[cfg(postgres_tests)]
#[tokio::test]
async fn the_corpus_answers_and_leaves_its_state_on_postgres() {
    let file = corpus();
    let vectors: Vec<_> = file.vectors().unwrap().iter().collect();

    let differing = crate::postgres::with_postgres("corpus", async |stores| {
        claim(&file, &vectors, stores, crate::postgres::tables).await
    })
    .await;

    assert_eq!(vectors.len(), 413);
    assert_eq!(differing, Vec::<String>::new());
}

// The corpus holds no creation without its routine, though one outlives it.
#[tokio::test]
async fn a_routine_coach_made_once_is_not_made_again_over_the_creation_it_left() {
    let creation = r#"{"t": "routineCreation", "id": "john-routine-1", "seq": 1, "rc": 1700000000000, "ru": 1700000000000, "f": {
        "snapshot": [{"id": "john-routine-1", "name": "Legs", "position": 0, "revision": 1,
            "entries": [{"exerciseId": "back-squat", "position": 1}]}, "1700000000000:0:srv"]}}"#;
    let log = Log::new("john", 0, false);
    let state = Log::state_beside(&[log], &[creation.to_owned()]);
    let seeds = Json::parse(Log::SEEDS.as_bytes()).unwrap();
    let admission = GymAdmission::new(&seeds, || {
        GymTables::new(MemoryTables, MemoryTables, MemoryTables, MemoryTables)
    });
    let now = EpochMs::new(Log::start(1)).unwrap();
    let engine: CorpusEngine<'_, _, _, _, _, _, _, GymSection> =
        CorpusEngine::new(&InMemory, &state, admission.binding().unwrap(), now).await.unwrap();

    let john = AccountId::new("john").unwrap();
    let origin = Origin::Server { request: None };
    let mut answers = Vec::new();
    for id in ["john-routine-1", "john-routine-2"] {
        let intent = format!(
            r#"{{"scope": "self/gym", "d": [{{"t": "routine", "id": "{id}", "born": null, "life": ["alive", null], "f": {{
                "name": ["Arms", null], "entries": [[{{"exerciseId": "back-squat"}}], null], "createdDoor": ["ask", null]}}}}]}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let admitted = SentIntent::new(&john, &origin, &intent).admit(engine.engine()).await;
        let (_, answer) = AdmitVector::answer(&admitted);
        answers.push(Canonical::new(&answer).as_str().to_owned());
    }

    assert_eq!(
        answers,
        [
            r#"{"code":"invalid","s":"refused"}"#,
            r#"{"s":"ok","seq":2}"#
        ]
    );
}
