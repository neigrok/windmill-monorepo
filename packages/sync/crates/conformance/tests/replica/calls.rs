use sync_conformance::errors::HostError;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_conformance::replica::rounds::Rounds;
use sync_core::json::Json;
use sync_replica::call::{Call, Request};
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::errors::Refusal;
use sync_replica::model::device::Device;
use sync_replica::outcome::Decision;
use sync_replica::replica::Replica;
use sync_replica::store::batch::StoreWrite;
use sync_replica::store::key::Table;
use sync_replica::store::selection::{KeySet, Selection};
use sync_replica::store::slice::Slice;

// The calls a host makes, each followed from its first evaluation to its last by hand.

#[test]
fn a_decision_lacks_what_it_reads_gives_its_slice_back_and_decides_over_the_answers() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
        "device":{"probe":{"draft":"First draft"}}}]}"#;
    let device = Device::decode(&Json::parse(device).unwrap(), replica.registry()).unwrap();
    let call = Call::new(Request::SeedDevice(SeedDevice::new(device)));
    let store = MemoryStore::new();

    let Decision::Lacks(lacks, read) = replica.decide(&call, Slice::default()) else {
        panic!("nothing is loaded, so the first evaluation lacks");
    };
    assert_eq!(lacks.rows().len(), Table::ALL.len());
    assert_eq!(read, Slice::default());

    let answered = lacks.rows().iter().map(|selection| store.load(selection).unwrap());
    let loaded = read.with(answered.collect());
    let decision = replica.decide(&call, loaded.clone());
    let Decision::Decided(decided) = &decision else {
        panic!("every selection the first evaluation named is answered, so the second decides");
    };
    let tables = decided.writes().iter().map(|write| match write {
        StoreWrite::Put(record) => record.body().key().table(),
        StoreWrite::Delete(_) => panic!("a seed deletes nothing"),
    });
    assert_eq!(
        tables.collect::<Vec<Table>>(),
        [Table::DeviceMeta, Table::ReplicaMeta, Table::DeviceRow]
    );

    // The same call over the same slice answers the same, and so it does over a slice that holds more than it reads.
    let whole_tables = Table::ALL.map(|table| Selection::new(KeySet::table(table)));
    let more = whole_tables.iter().map(|selection| store.load(selection).unwrap());
    let again = replica.decide(&call, loaded.clone());
    let over_more = replica.decide(&call, loaded.with(more.collect()));
    assert_eq!(again, decision);
    assert_eq!(over_more, decision);
}

#[test]
fn a_device_is_seeded_into_a_store_that_holds_nothing_and_a_second_seed_is_refused_whole() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let device = |draft: &str| {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
                "meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                        "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                        "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                "device":{{"probe":{{"draft":"{draft}"}}}}}}]}}"#
        );
        Device::decode(&Json::parse(device.as_bytes()).unwrap(), replica.registry()).unwrap()
    };

    let mut host = MemoryHost::new(&replica);
    host.seed(device("First draft")).unwrap();
    let seeded = host.store().bodies();

    let second = host.seed(device("Second draft"));

    let first_table_held = Refusal::StoreNotEmpty {
        table: Table::DeviceMeta,
    };
    assert_eq!(second, Err(HostError::Refused(first_table_held)));
    assert_eq!(host.store().bodies(), seeded);
    assert_eq!(seeded.len(), 3);
}

// The wrong call that still compiles: a host that hands the slice back without what the `Lacks` named.
#[test]
fn a_round_that_loaded_nothing_is_asked_the_same_again_and_ends_its_transaction() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let empty = Device::decode(
        &Json::parse(br#"{"replicas":[]}"#).unwrap(),
        replica.registry(),
    );
    let call = Call::new(Request::SeedDevice(SeedDevice::new(empty.unwrap())));
    let mut rounds = Rounds::new(call.request().name());

    let Decision::Lacks(first, read) = replica.decide(&call, Slice::default()) else {
        panic!("nothing is loaded, so the first evaluation lacks");
    };
    let opened = rounds.open(first.rows());

    let Decision::Lacks(again, _) = replica.decide(&call, read) else {
        panic!("the slice came back as it went, so the evaluation lacks as before");
    };
    let nothing_new = rounds.open(again.rows());

    assert_eq!(opened, Ok(()));
    assert_eq!(again, first);
    assert_eq!(
        nothing_new,
        Err(HostError::NothingNew {
            call: "seedDevice",
            round: 2
        })
    );
}
