use std::collections::{BTreeMap, BTreeSet};

use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_replica::model::replica_tables::ReplicaTables;

use crate::corpus_devices::CorpusDevices;

#[test]
fn every_device_seeded_through_decide_reads_back_through_read_as_itself() {
    let mut read_back = 0;
    let mut unread: BTreeMap<&str, usize> = BTreeMap::new();
    let mut hidden = 0;
    let mut named_active_by_no_state: Vec<&str> = Vec::new();
    let mut rounds: BTreeSet<(&str, usize)> = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let host = device.seeded(corpus.replica());
            let read = host.device().unwrap();
            read_back += 1;
            rounds.extend(host.most_rounds().iter().map(|(request, most)| (*request, *most)));

            for table in read.unread_tables() {
                *unread.entry(table).or_default() += 1;
            }
            let notices = read.replicas().iter().flat_map(ReplicaTables::notices);
            hidden += notices.filter(|notice| notice.is_hidden()).count();

            let as_the_corpus_has_it = device.canonical();
            if read.canonical() == as_the_corpus_has_it {
                continue;
            }

            // A meta its type does not read gives no state to name an active replica by, so the device reads back naming none.
            let stated = Json::parse(as_the_corpus_has_it.as_str().as_bytes()).unwrap();
            let members = stated.as_object().unwrap().members().iter().cloned();
            let naming_none = members.filter(|(name, _)| &**name != "active").collect();
            let naming_none = Canonical::new(&Json::Object(Object::new(naming_none)));
            assert_eq!(read.canonical(), naming_none, "{}", device.place());
            named_active_by_no_state.push(device.place());
        }
    }

    assert_eq!(read_back, 1370);

    // A device of any size is seeded in one round: every table is asked for its first record at once.
    assert_eq!(rounds, BTreeSet::from([("seedDevice", 1)]));

    // A body its type does not read is kept as stored under its table's name, and a boot's staged row under `Staging`.
    let unread: Vec<(&str, usize)> = unread.into_iter().collect();
    let kept_as_stored = [
        ("ConfirmedRow", 2),
        ("CursorRec", 1),
        ("OutboxEntry", 4),
        ("ReplicaMeta", 2),
        ("ReversibleAct", 2),
        ("SpentId", 1),
        ("Staging", 1),
    ];
    assert_eq!(unread, kept_as_stored);
    assert_eq!(hidden, 24);

    let a_meta_that_does_not_decode = "sync/refusal/undecodable.json · a replica's meta that does not decode stops the engine too";
    assert_eq!(
        named_active_by_no_state,
        [
            format!("{a_meta_that_does_not_decode} · input"),
            format!("{a_meta_that_does_not_decode} · expect"),
        ]
    );
}
