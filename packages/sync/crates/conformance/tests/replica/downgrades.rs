use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::errors::{BodyError, BodyFault};
use sync_replica::model::device::Device;
use sync_replica::store::batch::Batch;
use sync_replica::store::body::Body;
use sync_replica::store::key::Table;
use sync_replica::store::slice::Slice;

// A store a newer build wrote and an older one opens: a reading, a sample and a projection carry no version and may gain a member.
#[test]
fn a_newer_builds_member_is_passed_over_where_downgrades_allow_it_and_gone_at_the_next_put() {
    let registry = load_probe_registry().unwrap();
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":2,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":100,"offsetSamples":[{"offset":100,"rtt":20}],
                "clockReading":{"wall":3000,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
        "outbox":[{"localId":"g1/0","gestureId":"g1","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":1,"releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa","n":1,
                   "digest":"562c21bf7410c7b983e230b69fc927db6b9877b602e4a3bc09b3c990df04de36",
                   "intent":{"scope":"self/probe","cmd":{"name":"probe.capture","args":{}},"gestureId":"g1","n":1},
                   "predictions":[{"scope":"self/probe","d":[],"resultSeq":10}]}]}]}"#;
    let written = Device::decode(&Json::parse(device).unwrap(), &registry).unwrap();

    let mut batch = Batch::new();
    written.seed(&mut batch);
    let mut store = MemoryStore::new();
    store.apply(&batch.into_writes(&Slice::default()));

    let by_a_newer_build: Vec<Body> = store
        .bodies()
        .iter()
        .map(|body| {
            let text = body
                .text()
                .as_str()
                .replace(
                    r#""boot":"first boot""#,
                    r#""boot":"first boot","later":true"#,
                )
                .replace(r#""rtt":20"#, r#""later":true,"rtt":20"#)
                .replace(r#""resultSeq":10"#, r#""later":true,"resultSeq":10"#)
                .replace(r#""d":[]"#, r#""d":[],"later":true"#);
            let json = Json::parse(text.as_bytes()).unwrap();
            Body::new(body.key().clone(), Canonical::new(&json))
        })
        .collect();
    let own = store.bodies();
    let changed = by_a_newer_build.iter().zip(&own).filter(|(newer, own)| newer != own);
    let changed: Vec<Table> = changed.map(|(newer, _)| newer.key().table()).collect();
    assert_eq!(
        changed,
        [Table::ReplicaMeta, Table::OutboxEntry, Table::OutboxEntry]
    );

    let read = Device::read(&by_a_newer_build, &registry).unwrap();
    assert_eq!(read.canonical(), written.canonical());

    let mut batch = Batch::new();
    read.seed(&mut batch);
    let mut put_again = MemoryStore::new();
    put_again.apply(&batch.into_writes(&Slice::default()));
    assert_eq!(put_again.bodies(), store.bodies());
}

#[test]
fn a_newer_builds_member_anywhere_else_makes_a_body_its_type_does_not_read() {
    let registry = load_probe_registry().unwrap();
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}]}"#;
    let written = Device::decode(&Json::parse(device).unwrap(), &registry).unwrap();

    let mut batch = Batch::new();
    written.seed(&mut batch);
    let mut store = MemoryStore::new();
    store.apply(&batch.into_writes(&Slice::default()));

    let by_a_newer_build: Vec<Body> = store
        .bodies()
        .iter()
        .map(|body| {
            let text = body.text().as_str().replace(r#""nextN":1"#, r#""later":true,"nextN":1"#);
            let json = Json::parse(text.as_bytes()).unwrap();
            Body::new(body.key().clone(), Canonical::new(&json))
        })
        .collect();

    let refused = Device::read(&by_a_newer_build, &registry).unwrap_err();
    let unknown_member = BodyFault::UnknownMember { place: "meta" };
    assert_eq!(refused, BodyError::new(Table::ReplicaMeta, unknown_member));
}
