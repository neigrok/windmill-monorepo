use std::path::PathBuf;

use sync_conformance::corpus::{Corpus, GOLDEN_CORPUS};
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::act_readings::ActsRead;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_replica::replica::Replica;

use crate::sqlite_host::SqliteHosts;

#[test]
fn what_is_read_through_the_first_gestures_of_an_act_over_a_file_is_what_their_commit_leaves() {
    let corpus = Corpus::new(PathBuf::from(GOLDEN_CORPUS));
    let registry = load_probe_registry().unwrap();
    let folder = ScratchFolder::new("sync-acts").unwrap();
    let hosts = SqliteHosts::new(Replica::new(load_probe_registry().unwrap()), folder);

    let read = ActsRead::over(&corpus, "commit/", &hosts, &registry).unwrap();

    let expected = ActsRead {
        committed: 162,
        unwritten: 163,
        refused: 9,
        thrown: 53,
        answers: 5339,
    };
    assert_eq!(read, expected);
}
