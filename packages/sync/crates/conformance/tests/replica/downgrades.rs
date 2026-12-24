use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::errors::{BodyError, BodyFault};
use sync_replica::model::device::Device;
use sync_replica::model::unread::Unread;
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
    store.apply(&batch.into_writes(Slice::default()));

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
    put_again.apply(&batch.into_writes(Slice::default()));
    assert_eq!(put_again.bodies(), store.bodies());
}

#[test]
fn a_newer_builds_member_anywhere_else_makes_a_body_its_type_does_not_read_which_is_kept_as_stored()
{
    let registry = load_probe_registry().unwrap();
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}]}"#;
    let written = Device::decode(&Json::parse(device).unwrap(), &registry).unwrap();

    let mut batch = Batch::new();
    written.seed(&mut batch);
    let mut store = MemoryStore::new();
    store.apply(&batch.into_writes(Slice::default()));

    let by_a_newer_build: Vec<Body> = store
        .bodies()
        .iter()
        .map(|body| {
            let text = body.text().as_str().replace(r#""nextN":1"#, r#""later":true,"nextN":1"#);
            let json = Json::parse(text.as_bytes()).unwrap();
            Body::new(body.key().clone(), Canonical::new(&json))
        })
        .collect();

    let read = Device::read(&by_a_newer_build, &registry).unwrap();
    let unknown_member = BodyFault::UnknownMember { place: "meta" };
    let unread: Vec<&BodyError> = read.replicas()[0].unread().iter().map(Unread::error).collect();
    assert_eq!(read.unread_tables(), ["ReplicaMeta"]);
    assert_eq!(
        unread,
        [&BodyError::new(Table::ReplicaMeta, unknown_member)]
    );

    let mut batch = Batch::new();
    read.seed(&mut batch);
    let mut put_again = MemoryStore::new();
    put_again.apply(&batch.into_writes(Slice::default()));
    assert_eq!(put_again.bodies(), by_a_newer_build);
}

// The journal never leaves the device: a newer build adds a member at the levels the law opens, and a shape the wire carries stays strict.
#[test]
fn an_undo_record_passes_over_a_newer_builds_member_at_its_open_levels_and_is_kept_unread_with_one_inside_a_wire_shape()
 {
    let registry = load_probe_registry().unwrap();
    let device = br#"{"active":"rp_00000000000000000000000000000001","replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false},
        "journal":[{"version":1,"actId":"g1","retained":true,
            "local":[{"product":"probe","key":"draft","before":null,"written":{"shelf":1}}],
            "sourceEntries":[{"localId":"g1/0","originScope":"self/probe",
                "recipes":[{"kind":"fields","restoreCommand":"probe.restore","targets":[
                    {"target":{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}}}]}],
                "preimages":[{"target":{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}},
                              "value":"Original title","rowSeq":1,"epoch":"ep-1"}],
                "written":[{"target":{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}},
                            "value":"Big task"}],
                "attempts":[{"epoch":"ep-1","n":1,"outcome":"ok","acceptedEffects":[
                    {"scope":"self/probe","beforeSeq":1,"seq":2,"rows":[
                        {"t":"card","id":"cardAAAA0001","beforeRowSeq":1,"rowSeq":2,"slots":[
                            {"slot":{"kind":"field","name":"title"},
                             "version":{"kind":"stamp","stamp":"5000:0:r_aaaaaaaaaaaa"}}]}]}]}]}]}],
        "inverses":[{"version":1,"requestId":"g2","sourceActId":"g1","inverseActId":"g3","state":"waiting","requestedAt":3000,
            "slots":[{"localId":"g3/0","commitOrder":2,"originScope":"self/probe","state":"waiting",
                "recipe":{"kind":"restore","command":"probe.restore","operations":[
                    {"kind":"field","before":"Original title",
                     "target":{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}}}]}}]}],
        "cancellations":[{"version":1,"inverseActId":"g5","cancelledActId":"g4",
            "local":[{"product":"probe","key":"draft","before":{"shelf":1},"written":null}],
            "sourceEntries":[{"localId":"g4/0","originScope":"self/probe"}],
            "units":[{"kind":"field","ownerLocalId":"g4/0","redoValue":"Small task",
                "target":{"scope":"self/probe","t":"card","id":"cardAAAA0001","slot":{"kind":"field","name":"title"}},
                "restored":{"kind":"accepted","epoch":"ep-1","version":{"kind":"stamp","stamp":"1000:0:r_aaaaaaaaaaaa"}}}]}]}]}"#;
    let written = Device::decode(&Json::parse(device).unwrap(), &registry).unwrap();

    let mut batch = Batch::new();
    written.seed(&mut batch);
    let mut store = MemoryStore::new();
    store.apply(&batch.into_writes(Slice::default()));

    let by_a_newer_build = |changes: &[(&str, &str)]| -> Vec<Body> {
        let bodies = store.bodies().into_iter().map(|body| {
            let mut text = body.text().as_str().to_string();
            for (own, newer) in changes {
                text = text.replace(own, newer);
            }
            let json = Json::parse(text.as_bytes()).unwrap();
            Body::new(body.key().clone(), Canonical::new(&json))
        });
        bodies.collect()
    };
    let put_again = |read: &Device| {
        let mut batch = Batch::new();
        read.seed(&mut batch);
        let mut put_again = MemoryStore::new();
        put_again.apply(&batch.into_writes(Slice::default()));
        put_again.bodies()
    };
    let faults = |read: &Device| -> Vec<BodyError> {
        read.replicas()[0].unread().iter().map(|kept| kept.error().clone()).collect()
    };

    // An act, its device rows, source entries, preimages, written values and attempts; a request and its slots; a cancellation and its entries.
    let at_each_open_level = by_a_newer_build(&[
        (r#""retained":true"#, r#""later":true,"retained":true"#),
        (r#""key":"draft""#, r#""key":"draft","later":true"#),
        (r#""recipes":["#, r#""later":true,"recipes":["#),
        (
            r#""rowSeq":1,"target""#,
            r#""later":true,"rowSeq":1,"target""#,
        ),
        (
            r#""value":"Big task""#,
            r#""later":true,"value":"Big task""#,
        ),
        (r#""outcome":"ok""#, r#""later":true,"outcome":"ok""#),
        (
            r#""requestedAt":3000"#,
            r#""later":true,"requestedAt":3000"#,
        ),
        (r#""commitOrder":2"#, r#""commitOrder":2,"later":true"#),
        (
            r#""cancelledActId":"g4""#,
            r#""cancelledActId":"g4","later":true"#,
        ),
        (
            r#""localId":"g4/0","originScope""#,
            r#""later":true,"localId":"g4/0","originScope""#,
        ),
    ]);
    let added = at_each_open_level.iter().map(|body| body.text().as_str().matches("later").count());
    assert_eq!(added.collect::<Vec<usize>>(), [0, 0, 6, 2, 3]);

    let read = Device::read(&at_each_open_level, &registry).unwrap();
    assert_eq!(read.unread_tables(), [] as [&str; 0]);
    assert_eq!(read.canonical(), written.canonical());
    assert_eq!(put_again(&read), store.bodies());

    let inside_a_target = by_a_newer_build(&[(
        r#""scope":"self/probe","slot""#,
        r#""later":true,"scope":"self/probe","slot""#,
    )]);
    let read = Device::read(&inside_a_target, &registry).unwrap();
    let unknown_member = BodyFault::UnknownMember { place: "target" };
    assert_eq!(
        faults(&read),
        [
            BodyError::new(Table::ReversibleAct, unknown_member.clone()),
            BodyError::new(Table::InverseRequest, unknown_member.clone()),
            BodyError::new(Table::CancellationReceipt, unknown_member),
        ]
    );
    assert_eq!(put_again(&read), inside_a_target);

    let inside_a_receipt =
        by_a_newer_build(&[(r#""beforeSeq":1"#, r#""beforeSeq":1,"later":true"#)]);
    let read = Device::read(&inside_a_receipt, &registry).unwrap();
    let not_receipts = BodyFault::NotA {
        member: "acceptedEffects",
        expected: "a list of scoped receipts",
    };
    assert_eq!(
        faults(&read),
        [BodyError::new(Table::ReversibleAct, not_receipts)]
    );
    assert_eq!(put_again(&read), inside_a_receipt);

    let of_a_later_version = by_a_newer_build(&[(r#""version":1"#, r#""version":2"#)]);
    let read = Device::read(&of_a_later_version, &registry).unwrap();
    let another_version = BodyFault::Version { read: 1 };
    assert_eq!(
        read.unread_tables(),
        ["ReversibleAct", "InverseRequest", "CancellationReceipt"]
    );
    assert_eq!(
        faults(&read),
        [
            BodyError::new(Table::ReversibleAct, another_version.clone()),
            BodyError::new(Table::InverseRequest, another_version.clone()),
            BodyError::new(Table::CancellationReceipt, another_version),
        ]
    );
    assert_eq!(put_again(&read), of_a_later_version);
}
