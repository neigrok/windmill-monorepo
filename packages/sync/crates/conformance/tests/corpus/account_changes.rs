use std::collections::BTreeSet;
use std::path::PathBuf;

use sync_conformance::corpus::{ACCOUNT_CHANGES, Corpus};
use sync_conformance::names::CorpusPath;
use sync_conformance::probe::{load_probe_door, load_probe_registry};
use sync_conformance::replica::client_steps::{StepHosts, StepRunner};
use sync_conformance::runner::{Answer, Run, Runner};
use sync_replica::replica::Replica;

#[test]
fn a_change_over_several_stores_takes_the_step_the_reference_does_from_wherever_they_stand() {
    let vectors = Corpus::new(PathBuf::from(ACCOUNT_CHANGES));
    let order = vectors.read(&CorpusPath::new("order.json")).unwrap();

    let run = Runner::AccountChange.run(&order).unwrap();

    assert_eq!(run.findings(&order).unwrap(), []);
    assert_eq!(run.entries().len(), 411);
    assert_eq!(
        vectors.files().unwrap(),
        ["order.json", "steps.json"].map(CorpusPath::new)
    );
}

#[test]
fn each_step_a_store_takes_in_such_a_change_passes_over_every_kind_of_host() {
    let vectors = Corpus::new(PathBuf::from(ACCOUNT_CHANGES));
    let steps = vectors.read(&CorpusPath::new("steps.json")).unwrap();
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = load_probe_door().unwrap();

    let hosts: [&dyn StepHosts; 2] = [&replica, &door];
    for hosts in hosts {
        let stepped = StepRunner::new(hosts).stepped(&steps, &BTreeSet::new()).unwrap();
        let answers = stepped
            .iter()
            .map(|stepped| Answer::new(stepped.vector().clone(), stepped.answer().clone()));
        let run = Run::new(answers.collect());

        assert_eq!(run.findings(&steps).unwrap(), []);
        assert_eq!(run.entries().len(), 12);
    }
}
