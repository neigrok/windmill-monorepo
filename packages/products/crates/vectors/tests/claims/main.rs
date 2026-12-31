#![cfg(test)]

mod coach_message;
mod collation;
mod effects;
mod genesis;
mod written_plan;

use std::fs;
use std::path::Path;

use product_vectors::file::VectorFile;

#[test]
fn the_products_answer_every_case_they_claim_as_the_files_expect() {
    let mut claimed = Vec::new();
    let mut failures = Vec::new();
    for file in VectorFile::all() {
        let verdict = file.answer_cases().unwrap();
        claimed.push((file.path(), verdict.claimed()));
        failures.extend_from_slice(verdict.failures());
    }

    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        claimed,
        [
            ("gym/domain/training-reads.json", 59),
            ("gym/domain/units.json", 24),
            ("gym-note-text.json", 29),
            ("journal/domain/values.json", 42),
            ("journal/domain/echo-quotes.json", 17),
            ("roadmap/domain/account.json", 13),
            ("roadmap/domain/diagnostics.json", 7),
            ("roadmap/domain/folders.json", 27),
            ("roadmap/domain/graph.json", 13),
            ("roadmap/domain/guides.json", 3),
            ("roadmap/domain/landing.json", 6),
            ("roadmap/domain/legend.json", 6),
            ("roadmap/domain/pointers.json", 5),
            ("roadmap/domain/progress.json", 5),
            ("roadmap/domain/search.json", 5),
            ("sync/corpus/derive/slug.json", 20),
            ("roadmap-addresses.json", 24),
            ("roadmap-link-urls.json", 17),
        ]
    );
}

#[test]
fn every_other_file_of_the_journal_s_corpus_waits_by_name() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract");
    let claimed: Vec<&str> = VectorFile::all().map(VectorFile::path).to_vec();

    let mut waiting: Vec<String> = fs::read_dir(corpus.join("journal/domain"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".json"))
        .filter(|name| !claimed.contains(&format!("journal/domain/{name}").as_str()))
        .collect();
    waiting.sort();

    assert_eq!(waiting, ["page-actions.json", "rules.json"]);
}

#[test]
fn every_other_file_of_roadmap_s_corpus_is_a_device_s_by_name() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract");
    let claimed: Vec<&str> = VectorFile::all().map(VectorFile::path).to_vec();

    let mut unclaimed: Vec<String> = fs::read_dir(corpus.join("roadmap/domain"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".json"))
        .filter(|name| !claimed.contains(&format!("roadmap/domain/{name}").as_str()))
        .collect();
    unclaimed.sort();

    assert_eq!(
        unclaimed,
        [
            "activity.json",
            "apply-actions.json",
            "board.json",
            "conversation-actions.json",
            "effects.json",
            "folders-actions.json",
            "folders-undo.json",
            "kinds-actions.json",
            "landing-actions.json",
            "progress-actions.json",
            "proposal-review.json",
            "replica.json",
            "roadmaps-actions.json",
            "rules.json",
            "steps-actions.json",
            "turn-records-actions.json",
            "undo.json",
            "values.json",
            "workspace-actions.json",
        ]
    );
}
