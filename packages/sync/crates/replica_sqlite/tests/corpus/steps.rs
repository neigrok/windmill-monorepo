use std::collections::BTreeSet;
use std::path::PathBuf;

use sync_conformance::corpus::{ACCOUNT_CHANGES, Corpus, GOLDEN_CORPUS};
use sync_conformance::ledger::LEDGER;
use sync_conformance::names::CorpusPath;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::StepRunner;
use sync_conformance::runner::{Answer, Run};
use sync_conformance::scratch_folder::ScratchFolder;
use sync_replica::replica::Replica;

use crate::sqlite_host::SqliteHosts;

// A claim claims every kind of host, so a vector none of these hosts answered is as red as one they answered wrongly.
#[test]
fn every_claimed_vector_of_client_steps_passes_over_a_store_in_a_file() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());
    let hosts = SqliteHosts::new(replica, ScratchFolder::new("client_steps").unwrap());

    let service = LEDGER.step(&corpus, &hosts).unwrap();

    assert_eq!(service.findings(), []);
    assert_eq!(service.answered(), LEDGER.claimed_steps(&corpus).unwrap());
}

#[test]
fn each_step_a_store_takes_in_a_change_over_several_passes_over_a_store_in_a_file() {
    let vectors = Corpus::new(PathBuf::from(ACCOUNT_CHANGES));
    let steps = vectors.read(&CorpusPath::new("steps.json")).unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let hosts = SqliteHosts::new(replica, ScratchFolder::new("account_steps").unwrap());

    let stepped = StepRunner::new(&hosts).stepped(&steps, &BTreeSet::new()).unwrap();

    let answers = stepped
        .iter()
        .map(|stepped| Answer::new(stepped.vector().clone(), stepped.answer().clone()));
    let run = Run::new(answers.collect());
    assert_eq!(run.findings(&steps).unwrap(), []);
    assert_eq!(run.entries().len(), 12);
}

// The corpus answers every throw alike, so why a step threw is held to the host in memory, whose reasons the proof of the calls names.
#[test]
fn a_step_that_throws_does_so_for_the_reason_it_throws_over_a_store_in_memory() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let in_memory = Replica::new(load_probe_registry().unwrap());
    let replica = Replica::new(load_probe_registry().unwrap());
    let on_disk = SqliteHosts::new(replica, ScratchFolder::new("throws").unwrap());
    let waiting = LEDGER.waiting().unwrap();

    let mut thrown = 0;
    for path in LEDGER.claimed_steps(&corpus).unwrap().keys() {
        let file = corpus.read(path).unwrap();
        let waits = waiting.get(path).cloned().unwrap_or_default();
        let over_memory = StepRunner::new(&in_memory).stepped(&file, &waits).unwrap();
        let over_a_file = StepRunner::new(&on_disk).stepped(&file, &waits).unwrap();

        for (expected, stepped) in over_memory.iter().zip(&over_a_file) {
            assert_eq!(
                stepped.thrown(),
                expected.thrown(),
                "{}",
                stepped.vector().as_str()
            );
            thrown += stepped.thrown().len();
        }
    }

    assert_ne!(thrown, 0);
}
