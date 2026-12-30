use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::byte_store::ByteRecord;
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_replica::call::{Call, Query, Request};
use sync_replica::decisions::dismiss::Dismiss;
use sync_replica::door::Door;
use sync_replica::errors::FrameFault;
use sync_replica::model::device::Device;
use sync_replica::model::notice::{Notice, ReadNotice};
use sync_replica::model::replica_meta::ReplicaMeta;
use sync_replica::model::unread::Unread;
use sync_replica::outcome::{DecidedAnswer, Reading};
use sync_replica::queries::notices::NoticesQuery;
use sync_replica::replica::Replica;
use sync_replica::store::batch::StoreWrite;
use sync_replica::store::body::Body;
use sync_replica::store::entity::{Entity, Stored, StoredRecord};
use sync_replica::store::key::{Handle, Key, KeyPart, SearchKey, Table};
use sync_replica::store::selection::KeySet;
use sync_replica::store::slice::Slice;

use crate::corpus_devices::CorpusDevices;

// What the corpus pins of a product's notices no test here repeats: the forms that do not decode, each passed over and counted, and a dismissal that hides one. These hold what no claimed vector reaches: every device of the corpora, the scopes a product is shown, bytes that do not parse, a dismissal of several, the rounds of each, and the arguments each refuses.

// A refusal a person was told of, in the law's form: what a gesture wrote of one record of its scope, with any member more.
fn notice(gesture: &str, scope: &str, delta: &str, more: &str) -> String {
    format!(
        r#"{{"id":"notice:{gesture}/0","scope":"{scope}","code":"invalid","at":1000,"content":{{"d":[{delta}]}}{more}}}"#
    )
}

// A card of the probe's own scope as a gesture wrote it.
fn card() -> &'static str {
    r#"{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]}}"#
}

// A tag of a tree as a gesture wrote it.
fn tag() -> &'static str {
    r#"{"t":"tag","id":"ash","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"label":["Ash","1000:0:r_aaaaaaaaaaaa"]}}"#
}

// John Doe's bound replica of the probe with these notices, and Jane Doe's beside it, which lies dormant and holds one of its own.
fn two_replicas(johns: &[String]) -> Json {
    let janes = notice("g_jane", "self/probe", card(), "");
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[
            {{"meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                      "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                      "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
              "notices":[{}]}},
            {{"meta":{{"replica":"rp_00000000000000000000000000000002","state":"dormant","account":"Jane Doe","nextN":1,
                      "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                      "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
              "notices":[{janes}]}}]}}"#,
        johns.join(",")
    );
    Json::parse(device.as_bytes()).unwrap()
}

// What a product's read answers, from the law's forms of the notices it shows.
fn shown(notices: &[&String], unread: u64) -> Canonical {
    let notices = notices.iter().map(|notice| Json::parse(notice.as_bytes()).unwrap());
    let answer = ObjectBuilder::new()
        .json("notices", Json::Array(notices.collect()))
        .count("unread", unread);
    Canonical::new(&answer.object())
}

// John's handle, which is the id his replica was created with.
fn johns_handle() -> Handle {
    Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap())
}

// A host of the calls over what another holds, with one notice more whose bytes no build wrote: kept as stored, under its key and by nothing else.
fn with_torn_notice<'r>(replica: &'r Replica, seeded: &MemoryHost<'_>, id: &str) -> MemoryHost<'r> {
    let torn = Body::stored(Notice::key(&johns_handle(), id), br#"{"notice":"#);
    let error = Notice::read(&torn, &[], replica.registry()).unwrap_err();
    let torn = Unread::kept(&torn, error).unwrap().stored();

    let held = seeded.store().records().into_iter().cloned();
    let records: Vec<StoredRecord> = held.chain(torn).collect();
    MemoryHost::reopened(replica, MemoryStore::holding(records))
}

// The same notice in a store of the door's host, where a store that was damaged in place still holds its position.
fn torn_notice(id: &str, position: u64) -> ByteRecord {
    let handle = johns_handle();
    ByteRecord::new(
        Notice::key(&handle, id).bytes().to_vec(),
        br#"{"notice":"#.to_vec(),
        vec![SearchKey::position(&handle, position).bytes(Table::Notice)],
    )
}

// The read is held to the raw device over every device of the corpora: a product is shown each notice its active replica lists that its type reads, that is of one of its scopes and that the device does not mark dismissed, whole as the device has it and in the order it lists them, and is told how many the type does not read. Through the door it is the same bytes.
#[test]
fn over_every_corpus_device_a_product_is_shown_the_notices_its_active_replica_tells_of_its_scopes_and_the_rest_are_counted()
 {
    let mut read = 0;
    let mut shown = 0;
    let mut unread = 0;
    let mut stopped: BTreeSet<(&str, &str)> = BTreeSet::new();

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        let registry = corpus.registry();

        for device in corpus.devices() {
            let by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();

            // The active replica's notices as the raw device lists them, each beside what its type reads of it.
            let decoded = Device::decode(device.device(), registry).unwrap();
            let active = decoded.active();
            let replicas = device.device().get("replicas").and_then(Json::as_array).unwrap();
            let held = decoded.replicas().iter().zip(replicas).find(|(tables, _)| {
                let replica = tables.meta().map(ReplicaMeta::replica);
                replica.is_some() && replica == active
            });
            let listed = held.and_then(|(_, raw)| raw.get("notices")?.as_array());
            let listed = listed.unwrap_or_default();
            let told = held.map(|(tables, _)| tables.notices()).unwrap_or_default();
            let hidden = told.iter().filter(|notice| notice.is_hidden()).count();

            for product in registry.products() {
                let asked = by_calls.query(&StepCall::notices(product.name().as_str()));
                let answered = through_the_door.query(&StepCall::notices(product.name().as_str()));
                read += 1;

                let asked = match (asked, answered) {
                    (Ok(asked), Ok(answered)) => {
                        assert_eq!(answered, asked, "{}", device.place());
                        asked
                    }
                    // A body that does not decode and is no notice: the door tells its table, and the calls the error that names it.
                    (Err(HostError::Corrupt(error)), Err(HostError::DoorCorrupt { table })) => {
                        assert_eq!(table, error.table().name(), "{}", device.place());
                        stopped.insert((error.table().name(), device.place()));
                        continue;
                    }
                    (asked, answered) => panic!(
                        "{}: the calls answer {asked:?} and the door {answered:?}",
                        device.place()
                    ),
                };

                let of_product = listed.iter().zip(told).filter(|(raw, notice)| {
                    let scope = raw.get("scope").and_then(Json::as_str);
                    let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
                    let owning = scope.and_then(|scope| registry.owning_product(&scope));
                    let is_its_own = owning.is_some_and(|owning| owning.name() == product.name());
                    let is_dismissed = raw.get("dismissed") == Some(&Json::Bool(true));

                    !notice.is_hidden() && is_its_own && !is_dismissed
                });
                let of_product: Vec<Json> = of_product.map(|(raw, _)| raw.clone()).collect();
                shown += of_product.len();
                unread += hidden;

                let expected = ObjectBuilder::new()
                    .json("notices", Json::Array(of_product.into()))
                    .count("unread", hidden as u64);
                assert_eq!(
                    asked,
                    Canonical::new(&expected.object()),
                    "{}",
                    device.place()
                );
            }
        }
    }

    // A replica's meta that does not decode stops every reading of its store, as it stops the engine.
    let a_meta_that_does_not_decode = "sync/refusal/undecodable.json · a replica's meta that does not decode stops the engine too";
    let at_its_end = format!("{a_meta_that_does_not_decode} · expect");
    let at_its_start = format!("{a_meta_that_does_not_decode} · input");
    let stopped: Vec<(&str, &str)> = stopped.into_iter().collect();
    assert_eq!(
        stopped,
        [
            ("ReplicaMeta", at_its_end.as_str()),
            ("ReplicaMeta", at_its_start.as_str())
        ]
    );

    // The reference's own reads count the same over the same devices: 85 notices shown and 24 that do not decode.
    assert_eq!((read, shown, unread), (1370, 85, 24));
}

// A registry may declare several products, and each is shown the notices of its own scopes alone. The probe's registry with a product more, which declares no type, is such a registry: what one product is shown the other is not, and neither counts it.
#[test]
fn of_a_registry_of_two_products_each_is_shown_the_notices_of_its_own_scopes_alone() {
    let probe = Json::parse(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let members = |part: &Json| -> BTreeMap<Box<str>, Json> {
        part.as_object().unwrap().members().iter().cloned().collect()
    };
    let mut products = members(probe.get("products").unwrap());
    products.insert("other".into(), Json::Object(Object::new(BTreeMap::new())));
    let mut document = members(&probe);
    document.insert("products".into(), Json::Object(Object::new(products)));
    let two_products = Json::Object(Object::new(document));

    let replica = Replica::new(Registry::load(&two_products).unwrap());
    let door = Door::new(Canonical::new(&two_products).as_str().as_bytes()).unwrap();

    let probes = notice("g_probe", "self/probe", card(), "");
    let others = notice("g_other", "self/other", card(), "");
    let device = two_replicas(&[probes.clone(), others.clone()]);

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    by_calls.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();

    let read = [
        by_calls.query(&StepCall::notices("probe")),
        through_the_door.query(&StepCall::notices("probe")),
        by_calls.query(&StepCall::notices("other")),
        through_the_door.query(&StepCall::notices("other")),
    ];
    assert_eq!(
        read,
        [
            Ok(shown(&[&probes], 0)),
            Ok(shown(&[&probes], 0)),
            Ok(shown(&[&others], 0)),
            Ok(shown(&[&others], 0)),
        ]
    );
}

// A product is shown what its replica was told in the order it was written, which is not the order of its keys, whatever scope of the product's it was told in: its own, a tree's whatever tree, and its device's. A notice of a product the registry does not declare is one no product reads, so it is counted with those that do not decode. The read is two rounds: the replicas, then every body the active one keeps as a notice.
#[test]
fn a_product_is_shown_its_replicas_notices_as_they_were_written_in_two_rounds_and_counts_one_of_no_product_it_declares()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let dismissed = r#","dismissed":true"#;
    let johns = [
        notice("g_second", "self/probe", card(), ""),
        notice("g_first", "self/probe", card(), ""),
        notice("g_seen", "self/probe", card(), dismissed),
        notice("g_tree", "tree/elsewhere", tag(), ""),
        notice("g_device", "device/probe", card(), ""),
        notice("g_other", "self/other", card(), ""),
    ];
    let device = two_replicas(&johns);

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    by_calls.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();

    let read = [
        by_calls.query(&StepCall::notices("probe")).unwrap(),
        through_the_door.query(&StepCall::notices("probe")).unwrap(),
    ];
    let told = shown(&[&johns[0], &johns[1], &johns[3], &johns[4]], 1);
    assert_eq!(read, [told.clone(), told]);

    // What each round lacked, by its table and by how it asked.
    let query = Query::Notices(NoticesQuery::new(replica.registry(), "probe").unwrap());
    let mut loaded = Slice::default();
    let mut lacked = Vec::new();
    loop {
        let lacks = match replica.read(&query, &loaded) {
            Reading::Answered(_) => break,
            Reading::Lacks(lacks) => lacks,
            Reading::Refused(refusal) => panic!("{refusal}"),
            Reading::ActRefused(refusal) => panic!("{refusal:?}"),
            Reading::Forgets(unread) => panic!("{}", unread.canonical().as_str()),
            Reading::Corrupt(error) => panic!("{error}"),
        };
        let asked = lacks.rows().iter().map(|selection| match selection.key_set() {
            KeySet::Keys(keys) => format!("{} by key", keys.len()),
            KeySet::KeyRange { table, .. } => format!("a range of {}", table.name()),
            KeySet::SearchRange { table, .. } => format!("a search of {}", table.name()),
        });
        lacked.push(asked.collect::<Vec<String>>());

        let answered = lacks.rows().iter().map(|selection| by_calls.store().load(selection));
        loaded = loaded.with(answered.collect::<Result<_, _>>().unwrap());
    }
    assert_eq!(
        lacked,
        [vec!["a range of ReplicaMeta"], vec!["a range of Notice"]]
    );
}

// A notice whose bytes do not parse hides itself alone, as one whose form its type does not read: the read counts it and passes over it, and the whole device is read past it, where it has no form and is left out. A notice under a key its table does not write is another matter: no store of this build holds one, and every reading of its store ends at it.
#[test]
fn a_notice_whose_bytes_do_not_parse_is_counted_and_ends_no_reading_and_one_under_another_key_ends_them()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let johns = [notice("g_first", "self/probe", card(), "")];
    let device = two_replicas(&johns);

    let mut seeded = MemoryHost::new(&replica);
    seeded.request(&StepCall::seed_device(&device)).unwrap();
    let by_calls = with_torn_notice(&replica, &seeded, "notice:g_torn/0");

    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.hold(Table::Notice, torn_notice("notice:g_torn/0", 1));

    let as_seeded = seeded.query(&StepCall::device()).unwrap();
    let read = [
        by_calls.query(&StepCall::notices("probe")).unwrap(),
        through_the_door.query(&StepCall::notices("probe")).unwrap(),
    ];
    let devices = [
        by_calls.query(&StepCall::device()).unwrap(),
        through_the_door.query(&StepCall::device()).unwrap(),
    ];

    let told = shown(&[&johns[0]], 1);
    assert_eq!(read, [told.clone(), told]);
    assert_eq!(devices, [as_seeded.clone(), as_seeded]);

    // A key with a part more than a notice's.
    let handle = johns_handle();
    let parts = ["notice:g_far/0", "more"].map(KeyPart::text);
    let parts = [KeyPart::text(handle.as_str())].into_iter().chain(parts).collect();
    let misplaced = ByteRecord::new(
        Key::new(Table::Notice, parts).bytes().to_vec(),
        br#"{"notice":"#.to_vec(),
        Vec::new(),
    );
    through_the_door.hold(Table::Notice, misplaced);

    let ended = [
        through_the_door.query(&StepCall::notices("probe")),
        through_the_door.query(&StepCall::device()),
    ];
    let at_a_notice = || -> Result<Canonical, HostError> {
        Err(HostError::DoorCorrupt {
            table: "Notice".into(),
        })
    };
    assert_eq!(ended, [at_a_notice(), at_a_notice()]);
}

// A dismissal answers for each notice it names, in their order, whether the active replica holds it. It holds neither another replica's nor one that does not decode, bytes that do not parse among them, and leaves both alone. So of three it writes one body: the notice it holds, dismissed, in its place. Dismissed again it is held still, and nothing is written. A dismissal is two rounds: the replicas, then the notices it names.
#[test]
fn a_dismissal_of_three_answers_for_each_and_writes_and_names_the_one_its_replica_holds_and_dismissed_again_does_neither()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let johns = [
        notice("g_first", "self/probe", card(), ""),
        notice("g_second", "self/probe", card(), ""),
    ];
    let device = two_replicas(&johns);
    let three = ["notice:g_first/0", "notice:g_jane/0", "notice:g_torn/0"];

    let mut seeded = MemoryHost::new(&replica);
    seeded.request(&StepCall::seed_device(&device)).unwrap();
    let mut by_calls = with_torn_notice(&replica, &seeded, "notice:g_torn/0");

    let mut through_the_door = DoorHost::new(&door);
    through_the_door.request(&StepCall::seed_device(&device)).unwrap();
    through_the_door.hold(Table::Notice, torn_notice("notice:g_torn/0", 2));

    // By the calls, where a decision's writes are in hand.
    let dismissal = |notices: &[&str]| {
        let notices = notices.iter().map(|id| ReadNotice::whole(id)).collect();
        Call::new(Request::Dismiss(Dismiss::new(notices).unwrap()))
    };
    let written = |writes: &[StoreWrite]| -> Vec<Key> {
        let keys = writes.iter().map(|write| match write {
            StoreWrite::Put(record) => record.body().key().clone(),
            StoreWrite::Delete(_) => panic!("a dismissal deletes nothing"),
        });
        keys.collect()
    };
    let first = by_calls.decide(&dismissal(&three)).unwrap();
    let again = by_calls.decide(&dismissal(&["notice:g_first/0"])).unwrap();

    assert_eq!(
        [first.answer(), again.answer()],
        [
            Some(&DecidedAnswer::Dismissed(vec![true, false, false])),
            Some(&DecidedAnswer::Dismissed(vec![true])),
        ]
    );
    assert_eq!(
        [written(first.writes()), written(again.writes())],
        [
            vec![Notice::key(&johns_handle(), "notice:g_first/0")],
            vec![]
        ]
    );
    assert_eq!(by_calls.most_rounds().get("dismiss"), Some(&2));

    // Its change names the scope of the notice a read showed before it, and the second dismissal, which moved nothing, names none.
    let named = r#"{"ended":[],"entries":[],"notices":["self/probe"],"rows":[],"scopes":[]}"#;
    let told: Vec<&str> = by_calls.changes().iter().map(Canonical::as_str).collect();
    assert_eq!(told, [named]);

    // Through the door the same is answered, and both stores hold the same device after: the first notice dismissed where it stood, the second as it was.
    let answered = [
        through_the_door.request(&StepCall::dismiss(&three)).unwrap(),
        through_the_door.request(&StepCall::dismiss(&["notice:g_first/0"])).unwrap(),
    ];
    assert_eq!(
        answered.map(Canonical::into_string),
        ["[true,false,false]", "[true]"]
    );
    assert_eq!(through_the_door.most_rounds().get("dismiss"), Some(&2));
    assert_eq!(through_the_door.changes(), by_calls.changes());

    let dismissed = notice("g_first", "self/probe", card(), r#","dismissed":true"#);
    let left = two_replicas(&[dismissed, johns[1].clone()]);
    let left = Device::decode(&left, replica.registry()).unwrap().canonical();
    let devices = [
        by_calls.query(&StepCall::device()).unwrap(),
        through_the_door.query(&StepCall::device()).unwrap(),
    ];
    assert_eq!(devices, [left.clone(), left]);

    let read = [
        by_calls.query(&StepCall::notices("probe")).unwrap(),
        through_the_door.query(&StepCall::notices("probe")).unwrap(),
    ];
    let told = shown(&[&johns[1]], 1);
    assert_eq!(read, [told.clone(), told]);
}

// A product the registry does not declare is shown nothing and asks for nothing, and a notice named twice would be answered twice and dismissed once: both are faults of the call at their place, through the calls and through the door, and of the constructor a host in Rust makes them by.
#[test]
fn a_product_its_registry_does_not_declare_and_a_notice_named_twice_are_faults_of_the_call_and_of_the_constructor()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let twice = ["notice:g_first/0", "notice:g_first/0"];
    let no_product = FrameFault::shape("args.product", "a product its registry declares");
    let no_ids = FrameFault::shape(
        "args.notices",
        "the ids of notices or notices as they were read, each once",
    );
    let unreadable = |place: &str| HostError::DoorUnreadable {
        frame: 0,
        fault: "shape".into(),
        place: Some(place.into()),
    };

    let by_the_calls = [
        by_calls.query(&StepCall::notices("other")),
        by_calls.request(&StepCall::dismiss(&twice)),
    ];
    let by_the_door = [
        through_the_door.query(&StepCall::notices("other")),
        through_the_door.request(&StepCall::dismiss(&twice)),
    ];
    let made = (
        NoticesQuery::new(replica.registry(), "other").err(),
        Dismiss::new(twice.map(ReadNotice::whole).to_vec()).err(),
    );

    assert_eq!(
        by_the_calls,
        [
            Err(HostError::Arguments(no_product.clone())),
            Err(HostError::Arguments(no_ids.clone())),
        ]
    );
    assert_eq!(
        by_the_door,
        [
            Err(unreadable("args.product")),
            Err(unreadable("args.notices"))
        ]
    );
    assert_eq!(made, (Some(no_product), Some(no_ids)));
}
