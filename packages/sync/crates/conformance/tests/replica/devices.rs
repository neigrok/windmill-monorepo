use std::collections::BTreeMap;

use sync_replica::errors::DeviceError;
use sync_replica::model::device::Device;

use crate::corpus_devices::CorpusDevices;

#[test]
fn every_device_seeded_into_a_store_reads_back_from_its_bodies_as_itself() {
    let mut read_back = 0;
    let mut differing: Vec<&str> = Vec::new();
    let mut unseeded: BTreeMap<String, usize> = BTreeMap::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let store = match device.seeded(corpus.registry()) {
                Ok(store) => store,
                Err(error) => {
                    let why = match &error {
                        DeviceError::UndoTable { .. } => "holds an Undo table".to_string(),
                        DeviceError::Body(body) => {
                            format!("holds a {} that does not decode", body.table().name())
                        }
                        DeviceError::Shape { .. }
                        | DeviceError::Active { .. }
                        | DeviceError::Digest { .. }
                        | DeviceError::RowsWithoutCursor { .. } => {
                            format!("{}: {error}", device.place())
                        }
                    };
                    *unseeded.entry(why).or_default() += 1;
                    continue;
                }
            };

            let read = Device::read(&store.bodies(), corpus.registry()).unwrap();
            read_back += 1;
            if read.canonical() != device.canonical() {
                differing.push(device.place());
            }
        }
    }

    assert_eq!(differing, [] as [&str; 0]);
    assert_eq!(read_back, 1230);

    // What this step cannot seed yet: the Undo tables and a body its type does not read are the next step's.
    let unseeded: Vec<(&str, usize)> =
        unseeded.iter().map(|(why, devices)| (why.as_str(), *devices)).collect();
    let waiting = [
        ("holds a ConfirmedRow that does not decode", 3),
        ("holds a CursorRec that does not decode", 1),
        ("holds a Notice that does not decode", 12),
        ("holds a OutboxEntry that does not decode", 4),
        ("holds a ReplicaMeta that does not decode", 2),
        ("holds a SpentId that does not decode", 1),
        ("holds an Undo table", 117),
    ];
    assert_eq!(unseeded, waiting);
}
