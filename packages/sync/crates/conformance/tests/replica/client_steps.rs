use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::ledger::LEDGER;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepHosts, StepRunner};
use sync_replica::door::Door;
use sync_replica::replica::Replica;

use crate::corpus_devices::{CorpusDevice, CorpusDevices};

// The runner's frame: it takes its host, gives each vector one of its own, and runs no step yet.
#[test]
fn each_step_vectors_device_is_seeded_and_read_back_by_a_host_of_the_calls_and_by_one_of_the_door()
{
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    // The device each vector of the library's corpus starts from, by where it stands.
    let corpora = CorpusDevices::all();
    let given = corpora[0].devices().iter().map(|device| (device.place(), device));
    let given: BTreeMap<&str, &CorpusDevice> = given.collect();

    let mut seeded = Vec::new();
    let mut named_active_by_no_state = Vec::new();
    for hosts in [&replica as &dyn StepHosts, &door] {
        let runner = StepRunner::new(hosts);

        let mut step_files = 0;
        let mut vectors = 0;
        for (path, _) in LEDGER.pending(&corpus).unwrap() {
            // A pending file whose vectors hold no steps is a pure family's, which another runner takes.
            let file = corpus.read(&path).unwrap();
            if file.vectors().unwrap().iter().any(|vector| vector.input().get("steps").is_none()) {
                continue;
            }
            step_files += 1;

            for (vector, read_back) in runner.seeded_devices(&file).unwrap() {
                let place = format!("sync/{} · {} · input", path.as_str(), vector.as_str());
                let device = given[place.as_str()];
                vectors += 1;
                if read_back == device.canonical() {
                    continue;
                }

                // A meta its type does not read gives no state to name an active replica by, so the device reads back naming none.
                assert_eq!(read_back, device.naming_none(), "{place}");
                named_active_by_no_state.push(place);
            }
        }

        seeded.push((step_files, vectors));
    }

    let a_meta_that_does_not_decode = "sync/refusal/undecodable.json · a replica's meta that does not decode stops the engine too · input";
    assert_eq!(seeded, [(31, 663), (31, 663)]);
    assert_eq!(
        named_active_by_no_state,
        [a_meta_that_does_not_decode, a_meta_that_does_not_decode]
    );
}
