#![cfg(test)]

mod account_changes;
mod budgets;
mod damaged_rows;
#[path = "../support/database.rs"]
mod database;
mod differential;
mod erasures;
mod registries;
mod statement_faults;
mod states;
mod sweeps;
#[path = "../support/swept.rs"]
mod swept;

use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::errors::CorpusError;
use sync_conformance::ledger::LEDGER;
use sync_conformance::stores::InMemory;
use sync_memory::store::finished;

#[test]
fn every_corpus_file_stands_within_its_role_and_every_claimed_vector_passes() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

    let findings = LEDGER.audit(&corpus).unwrap();

    assert_eq!(findings, []);
}

#[test]
fn every_vector_served_over_the_memory_store_passes() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));

    let service = finished(LEDGER.serve(&corpus, &InMemory)).unwrap();

    assert_eq!(service.findings(), []);
}

#[test]
fn the_parser_reads_every_corpus_file() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let files = corpus.files().unwrap();

    let unread: Vec<CorpusError> =
        files.iter().filter_map(|path| corpus.read(path).err()).collect();

    assert_eq!(unread, []);
}
