use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::PROBE_REGISTRY;
use sync_conformance::replica::byte_store::{ByteRecord, ByteStore};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::{GestureId, ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::store::key::Table;

// A disk that lost some bytes: the record's key and what finds it stand, and its body is no record at all. What nothing else holds stops the store, and what only its product reads hides itself.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// The probe as an older build declared it and as today's does, with a diary beside it, whose device keeps one draft.
fn door(version: u64) -> Door {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let diary = r#""products": {"diary": {"surfaces": ["web"], "device": {"draft": {"keyPattern": "^draft$", "value": {"type": "json"}}}},"#;
    let page = r#""types": [{"type": "page", "scope": "product:diary", "identity": "keyed", "idPattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$",
                   "life": true, "deadRows": "spent", "origins": ["replica", "server"],
                   "fields": {"line": {"kind": "lww", "writer": "client", "domain": {"type": "string"}, "unit": "chars", "max": 40}}},"#;
    let declared = probe
        .replace(r#""version": 6"#, &format!(r#""version": {version}"#))
        .replace(r#""products": {"#, diary)
        .replace(r#""types": ["#, page);
    let door = Door::new(declared.as_bytes()).unwrap();
    let hooks = br#"{"pendingRows":{"probe":["rack","picture"]},"adoptedRows":{"probe":["rack"]},"endingRows":{"probe":["picture"]}}"#;
    door.with_hooks(hooks).unwrap()
}

// A replica with an entry and two pictures of its own, and what else it holds.
fn replica(id: &str, state: &str, name: &str, rest: &str) -> String {
    let (account, lineage) = match state {
        "anon" => (String::new(), "anon"),
        _ => (format!(r#""account":"{name}","#), name),
    };
    format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}",{account}"nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{{"localId":"g{id}/0","gestureId":"g{id}","scope":"self/probe","state":"ready","commitOrder":1,
                         "lineage":"{lineage}","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                         "intent":{{"scope":"self/probe","gestureId":"g{id}",
                                   "d":[{{"t":"card","id":"card00{id}","f":{{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]
             {rest}}}"#
    )
}

fn seeded<'d>(door: &'d Door, active: &str, replicas: &[String]) -> DoorHost<'d> {
    let mut host = DoorHost::new(door);
    let device = format!(
        r#"{{"active":"rp_000000000000000000000000000000{active}","replicas":[{}]}}"#,
        replicas.join(",")
    );
    host.request(&StepCall::seed_device(&json(&device))).unwrap();
    host
}

// Tears each record of a table whose key holds these texts, and answers how many there were.
fn tear(host: &mut DoorHost<'_>, table: Table, key_holds: &[&str]) -> usize {
    let records = host.store().records().into_iter();
    let met = records.filter(|(name, record)| {
        let key = String::from_utf8_lossy(record.key());
        *name == table.name() && key_holds.iter().all(|held| key.contains(held))
    });
    let met: Vec<ByteRecord> = met.map(|(_, record)| record.clone()).collect();
    for record in &met {
        let search_keys = record.search_keys().to_vec();
        let torn = ByteRecord::new(record.key().to_vec(), br#"{"torn"#.to_vec(), search_keys);
        host.hold(table, torn);
    }
    met.len()
}

// The records whose bytes are torn, each by its table and by how many search keys find it.
fn torn_records(store: &ByteStore) -> Vec<(String, usize)> {
    let torn = store.records().into_iter().filter(|(_, record)| record.body() == br#"{"torn"#);
    torn.map(|(table, record)| (table.to_owned(), record.search_keys().len())).collect()
}

fn pictures(host: &DoorHost<'_>) -> String {
    let own = ScopeRef::new("self/probe").unwrap();
    let pictures = host.query(&StepCall::device_rows_of_kind(&own, "picture"));
    pictures.unwrap().into_string()
}

fn started(host: &mut DoorHost<'_>) -> Result<String, HostError> {
    let step = json(r#"{"op":"engineStart"}"#);
    let started = host.request(&StepCall::engine_start(
        &step,
        &[],
        &[starting_actor()],
        &[],
    ));
    started.map(|started| started.into_string())
}

fn pushed(host: &mut DoorHost<'_>) -> Result<String, HostError> {
    let clocks = ClockReading::new(5000, 1000, "first boot");
    let pushed = host.request(&StepCall::push(&json("{}"), starting_actor(), clocks));
    pushed.map(|pushed| pushed.into_string())
}

// The server's answer to a push of one entry, which took it.
fn taken(host: &mut DoorHost<'_>) -> Result<String, HostError> {
    let clocks = ClockReading::new(5001, 1001, "first boot");
    let step = json(
        r#"{"response":{"status":200,"body":{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":1,"results":[{"n":1,"s":"ok","seq":1}]}}}"#,
    );
    let answer = StepCall::push_response(&step, starting_actor(), clocks, &[], &[], &[0; 8]);
    host.request(&answer).map(|taken| taken.into_string())
}

// A build of another registry keys the store again, which reads every record. A torn device row and a torn row of the server's are passed over: they keep their bytes, no list leads to them any longer, and the person's other rows open.
#[test]
fn a_store_that_holds_torn_rows_is_keyed_again_and_keeps_them_out_of_its_lists() {
    let older = door(5);
    let todays = door(6);
    let row = |id: &str| {
        format!(
            r#"{{"t":"card","id":"{id}","seq":1,"rc":1000,"ru":1000,"born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                 "f":{{"ord":["a0","1000:0:r_aaaaaaaaaaaa"]}}}}"#
        )
    };
    let rows = ["card0001", "card0002"].map(row);
    let hashes = rows.iter().map(|row| RowHash::new(&Canonical::new(&json(row))));
    let digest = hashes.fold(Digest::ZERO, Digest::add_hash);
    let rest = format!(
        r#","cursors":{{"self/probe":{{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","booted":true,"digest":"{digest}"}}}},
            "confirmed":{{"self/probe":[{},{}]}},
            "device":{{"probe":{{"picture:card0001":"First photo","picture:card0002":"Second photo"}}}}"#,
        rows[0], rows[1]
    );
    let mut host = seeded(&older, "b1", &[replica("b1", "bound", "John Doe", &rest)]);
    assert_eq!(tear(&mut host, Table::DeviceRow, &["picture:card0001"]), 1);
    assert_eq!(tear(&mut host, Table::ConfirmedRow, &["card0001"]), 1);
    let found_before = torn_records(host.store());

    let mut host = DoorHost::reopened(&todays, host.store().clone());
    let answer = started(&mut host).unwrap();

    assert_eq!(answer, r#"{"actor":"r_aaaaaaaaaaaa","reidentified":false}"#);
    assert_eq!(
        found_before,
        [("ConfirmedRow".into(), 1), ("DeviceRow".into(), 1)]
    );
    assert_eq!(
        torn_records(host.store()),
        [("ConfirmedRow".into(), 0), ("DeviceRow".into(), 0)]
    );
    assert_eq!(pictures(&host), r#"{"picture:card0002":"Second photo"}"#);
}

// A torn row found by its kind still, as a store of today's build holds one, is in no answer either, and its product's next write stands in its place.
#[test]
fn a_torn_device_row_is_in_no_answer_until_its_product_writes_it_again() {
    let door = door(6);
    let rest = r#","device":{"probe":{"picture:card0001":"First photo","picture:card0002":"Second photo"}}"#;
    let mut host = seeded(&door, "b1", &[replica("b1", "bound", "John Doe", rest)]);
    tear(&mut host, Table::DeviceRow, &["picture:card0001"]);
    let without = pictures(&host);

    let binding = json(host.query(&StepCall::binding()).unwrap().as_str());
    let write = json(
        r#"{"op":"commit","scope":"self/probe","changes":[],"opts":{"local":{"picture:card0001":"Next photo"}}}"#,
    );
    let moment = ClockReading::new(5000, 5000, "first boot");
    let minted = [GestureId::new("g1")];
    let write = StepCall::commit(&write, &binding, starting_actor(), moment, &minted, &[]);
    host.request(&write).unwrap();

    assert_eq!(without, r#"{"picture:card0002":"Second photo"}"#);
    assert_eq!(
        pictures(&host),
        r#"{"picture:card0001":"Next photo","picture:card0002":"Second photo"}"#
    );
}

// The work made signed out joins the account's own replica, and its torn rows with it, as they are. Under a key both hold, a row that has a value stands: the account's own over a torn one, and what was made signed out over a torn one of the account's.
#[test]
fn a_sign_in_moves_a_torn_device_row_and_lets_it_give_way_to_a_whole_one() {
    let door = door(6);
    let nobodys = r#","device":{"probe":{"picture:card0001":"First photo","picture:card0002":"Second photo","picture:card0003":"Third photo","rack":{"next":"Next rack"}}}"#;
    let janes = r#","device":{"probe":{"picture:card0002":"Janes photo","picture:card0003":"Janes photo","rack":{"own":"Janes rack"}}}"#;
    let mut host = seeded(
        &door,
        "a1",
        &[
            replica("a1", "anon", "", nobodys),
            replica("c1", "dormant", "Jane Roe", janes),
        ],
    );
    let [nobodys, janes] = ["a1", "c1"].map(|id| format!("rp_000000000000000000000000000000{id}"));
    let row = |replica: &str, row_key: &str, host: &DoorHost<'_>| {
        let records = host.store().records().into_iter();
        let held = records.filter(|(table, record)| {
            let key = String::from_utf8_lossy(record.key());
            *table == "DeviceRow" && key.contains(replica) && key.contains(row_key)
        });
        held.map(|(_, record)| String::from_utf8_lossy(record.body()).into_owned())
            .collect::<Vec<String>>()
    };
    tear(&mut host, Table::DeviceRow, &[&nobodys, "picture:card0001"]);
    tear(&mut host, Table::DeviceRow, &[&nobodys, "picture:card0002"]);
    tear(&mut host, Table::DeviceRow, &[&janes, "picture:card0003"]);
    tear(&mut host, Table::DeviceRow, &[&janes, "rack"]);

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    let of_jane = [
        "picture:card0001",
        "picture:card0002",
        "picture:card0003",
        "rack",
    ]
    .map(|row_key| row(&janes, row_key, &host).join(", "));
    assert_eq!(
        of_jane,
        [
            r#"{"torn"#,
            r#""Janes photo""#,
            r#""Third photo""#,
            r#"{"next":"Next rack"}"#
        ]
    );
    assert_eq!(row(&nobodys, "", &host), [] as [String; 0]);
}

// A torn row leaves with the product that is discarded, as its other rows do, and an Undo leaves one alone: what it holds is not what the act wrote.
#[test]
fn a_torn_device_row_goes_with_a_discarded_product_and_no_undo_writes_over_it() {
    let door = door(6);
    let rest = r#","device":{"probe":{"picture:card0001":"First photo"}},
        "journal":[{"version":1,"actId":"ga1","retained":true,"sourceEntries":[],
                    "local":[{"product":"probe","key":"picture:card0001","before":"Old photo","written":"First photo"}]}]"#;
    let held = replica("a1", "anon", "", rest).replace(r#""state":"ready""#, r#""state":"held""#);
    let mut undone = seeded(&door, "a1", std::slice::from_ref(&held));
    tear(&mut undone, Table::DeviceRow, &["picture:card0001"]);
    let undo = undone.request(&StepCall::undo("ga1")).unwrap();

    // Beside the product that is discarded, a page of the diary joins the account.
    let page = r#""outbox":[{"localId":"gd1/0","gestureId":"gd1","scope":"self/diary","state":"ready","commitOrder":2,
        "lineage":"anon","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
        "intent":{"scope":"self/diary","gestureId":"gd1",
                  "d":[{"t":"page","id":"2025-01-31","f":{"line":["Dear diary","1000:0:r_aaaaaaaaaaaa"]}}]}},"#;
    let of_two_products = held.replace(r#""outbox":["#, page);
    let janes = replica("c1", "dormant", "Jane Roe", "");
    let mut discarded = seeded(&door, "a1", &[of_two_products, janes]);
    tear(&mut discarded, Table::DeviceRow, &["picture:card0001"]);
    let sign_in = json(
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"probe":true},"decisions":{"probe":"discard"}}"#,
    );
    discarded.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    assert_eq!(undo.as_str(), "true");
    assert_eq!(torn_records(undone.store()), [("DeviceRow".into(), 1)]);
    assert_eq!(torn_records(discarded.store()), []);
}

// A torn entry is a person's work that nothing else holds. A start that keys the store and every change of account read the whole queue, so they stop, naming the table, and write nothing. A start that keys nothing reads only what is held: it does not meet a torn entry that is ready, which stops the call that reads it.
#[test]
fn a_torn_entry_stops_each_call_that_reads_it_and_loses_nothing() {
    let older = door(5);
    let todays = door(6);
    let stopped = Err(HostError::DoorCorrupt {
        table: "OutboxEntry".into(),
    });
    let mut signed_out = seeded(&todays, "a1", &[replica("a1", "anon", "", "")]);
    let mut signed_in = seeded(&todays, "b1", &[replica("b1", "bound", "John Doe", "")]);
    let mut kept_by_older = seeded(&older, "a1", &[replica("a1", "anon", "", "")]);
    for host in [&mut signed_out, &mut signed_in, &mut kept_by_older] {
        assert_eq!(tear(host, Table::OutboxEntry, &["g"]), 2);
    }
    let minted = [ReplicaId::new("rp_000000000000000000000000000000a2").unwrap()];

    let ordinary_start = started(&mut signed_out);
    let before = signed_out.store().clone();
    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    let sign_in = signed_out.request(&StepCall::sign_in(&sign_in, &minted));
    assert_eq!(signed_out.store().records(), before.records());

    let before = signed_in.store().clone();
    let keep = json(r#"{"op":"signOut","choice":"keep"}"#);
    let discard = json(r#"{"op":"signOut","choice":"discard"}"#);
    let sign_outs =
        [keep, discard].map(|said| signed_in.request(&StepCall::sign_out(&said, &minted)));
    assert_eq!(signed_in.store().records(), before.records());

    let mut newer = DoorHost::reopened(&todays, kept_by_older.store().clone());
    let keying_start = started(&mut newer);
    assert_eq!(newer.store().records(), kept_by_older.store().records());

    assert_eq!(
        ordinary_start.unwrap(),
        r#"{"actor":"r_aaaaaaaaaaaa","reidentified":false}"#
    );
    assert_eq!(sign_in, stopped);
    assert_eq!(sign_outs, [stopped.clone(), stopped]);
    assert_eq!(
        keying_start,
        Err(HostError::DoorCorrupt {
            table: "OutboxEntry".into()
        })
    );
}

// The sender meets a torn entry where it would number it, and where it would take the answer of one it sent. It stops either time and says so: it sends nothing past the entry, takes no result, and what the person made stays where it lies for a build that can read it.
#[test]
fn a_torn_entry_stops_the_sender_which_neither_passes_it_nor_loses_it() {
    let todays = door(6);
    let stopped = Err(HostError::DoorCorrupt {
        table: "OutboxEntry".into(),
    });
    let mut unsent = seeded(&todays, "b1", &[replica("b1", "bound", "John Doe", "")]);
    let mut sent = seeded(&todays, "b1", &[replica("b1", "bound", "John Doe", "")]);
    let request = pushed(&mut sent).unwrap();
    assert!(request.contains(r#""gestureId":"gb1""#), "{request}");
    for host in [&mut unsent, &mut sent] {
        assert_ne!(tear(host, Table::OutboxEntry, &["g"]), 0);
    }
    let before = [&unsent, &sent].map(|host| host.store().clone());

    let numbering = pushed(&mut unsent);
    let answer = taken(&mut sent);
    let sending_again = pushed(&mut sent);

    assert_eq!(
        [numbering, answer, sending_again],
        [stopped.clone(), stopped.clone(), stopped]
    );
    assert_eq!(unsent.store().records(), before[0].records());
    assert_eq!(sent.store().records(), before[1].records());
}
