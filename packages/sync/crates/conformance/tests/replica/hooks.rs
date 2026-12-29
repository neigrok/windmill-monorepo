use std::collections::{BTreeMap, BTreeSet};
use std::{fs, slice};

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::door_host::{DoorCall, DoorHost, DoorOutcome};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_conformance::replica::probe_hooks::ProbeHooks;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::{ProductName, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_replica::call::{Call, Request};
use sync_replica::door::Door;
use sync_replica::errors::Refusal;
use sync_replica::given::Given;
use sync_replica::hooks::answered_push::{
    HeardResult, HeardResults, KeptRow, RenamedRecord, ResultEdits,
};
use sync_replica::hooks::questions::{
    Hook, HookAnswer, Hooks, MetRows, ProductHooks, Question, RowValues,
};
use sync_replica::outcome::Decision;
use sync_replica::replica::Replica;
use sync_replica::store::slice::Slice;

// What a product is asked of its device rows at a change of account, and what becomes of its answer. The hosts here answer by the probe's own hooks: a row holds work where it says `work`, ends where it says `ends`, and two racks that meet become one.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn hooked() -> Replica {
    let replica = Replica::new(load_probe_registry().unwrap());
    replica.with_hooks(ProbeHooks.hooks()).unwrap()
}

fn replica(id: &str, state: &str, account: Option<&str>, parts: &str) -> String {
    let account = account.map(|account| format!(r#""account":"{account}","#)).unwrap_or_default();
    format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}",{account}"nextN":1,
                     "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}{parts}}}"#
    )
}

fn seeded<'r>(replica: &'r Replica, active: &str, replicas: &[String]) -> MemoryHost<'r> {
    let device = format!(
        r#"{{"active":"rp_000000000000000000000000000000{active}","replicas":[{}]}}"#,
        replicas.join(",")
    );
    let mut host = MemoryHost::new(replica);
    host.request(&StepCall::seed_device(&json(&device))).unwrap();
    host
}

fn device_rows(host: &MemoryHost<'_>) -> Vec<Option<String>> {
    let device = json(host.query(&StepCall::device()).unwrap().as_str());
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();
    let rows = replicas.iter().map(|replica| replica.get("device"));
    rows.map(|rows| rows.map(|rows| Canonical::new(rows).into_string())).collect()
}

fn pin(row_key: &str, value: &str) -> String {
    format!(
        "device:probe:{row_key}:{}",
        RowHash::new(&Canonical::new(&json(value)))
    )
}

// A call evaluated by hand to its first question, or to its end without one, with these answers given beforehand.
fn asked(
    replica: &Replica,
    store: &MemoryStore,
    call: &Call,
    answers: &[HookAnswer],
) -> Result<Option<Question>, Refusal> {
    let mut call = call.clone();
    for answer in answers {
        call = call.with_hook_answer(answer.clone());
    }

    let mut loaded = Slice::default();
    loop {
        match replica.decide(&call, loaded) {
            Decision::Lacks(lacks, read) => {
                if let Some(question) = lacks.question() {
                    return Ok(Some(question.clone()));
                }
                let answered = lacks.rows().iter();
                let answered = answered.map(|selection| store.load(selection).unwrap());
                loaded = read.with(answered.collect());
            }
            Decision::Refused(refusal) => return Err(refusal),
            Decision::Decided(_) => return Ok(None),
            Decision::Forgets(unread) => panic!("{}", unread.canonical().as_str()),
            Decision::Corrupt(error) => panic!("{error}"),
        }
    }
}

fn request(replica: &Replica, name: &str, args: &str) -> Call {
    let given = Given::new(None, None, None, None).with_minted(None, None, None);
    Call::new(Request::decode(replica.registry(), name, &json(args), given).unwrap())
}

// A draft no entry carries is work a person made: it is counted beside the entries and pinned by all it holds, so an answer to the question of an earlier draft is asked again, and the draft typed in since is not discarded by it.
#[test]
fn a_device_row_that_holds_work_is_asked_about_and_an_answer_pins_it_as_it_stood() {
    let hooked = hooked();
    let first = r#"{"text":"First draft","work":true}"#;
    let next = r#"{"text":"Next draft","work":true}"#;
    let nobodys = |draft: &str| {
        let rows = format!(
            r#","device":{{"probe":{{"picture:card0001":{draft},"picture:card0002":{{"text":"No work"}},"rack":{{"work":true}}}}}}"#
        );
        replica("a1", "anon", None, &rows)
    };
    let discard = |draft: &str| {
        let discard = format!(
            r#"{{"op":"signIn","account":"Jane Roe","holdsRecords":{{"probe":true}},"decisions":{{"probe":"discard"}},
                "counted":{{"probe":["{}","{}"]}}}}"#,
            pin("picture:card0001", draft),
            pin("rack", r#"{"work":true}"#)
        );
        StepCall::sign_in(
            &json(&discard),
            &[ReplicaId::new("rp_000000000000000000000000000000c1").unwrap()],
        )
    };
    let due = |draft: &str| {
        format!(
            r#""due":[{{"count":{{}},"counted":["{}","{}"],"kind":"signed-out","pending":2,"product":"probe"}}]"#,
            pin("picture:card0001", draft),
            pin("rack", r#"{"work":true}"#)
        )
    };

    let mut typed_in_since = seeded(&hooked, "a1", &[nobodys(next)]);
    let asked_again = typed_in_since.request(&discard(first)).unwrap();
    let mut as_it_stood = seeded(&hooked, "a1", &[nobodys(first)]);
    let discarded = as_it_stood.request(&discard(first)).unwrap();

    assert_eq!(
        asked_again.as_str(),
        format!(r#"{{"complete":false,{}}}"#, due(next))
    );
    assert_eq!(
        discarded.as_str(),
        format!(r#"{{"complete":true,{}}}"#, due(first))
    );
    assert_eq!(
        device_rows(&typed_in_since),
        [Some(format!(
            r#"{{"probe":{{"picture:card0001":{next},"picture:card0002":{{"text":"No work"}},"rack":{{"work":true}}}}}}"#
        ))]
    );
    assert_eq!(device_rows(&as_it_stood), [None, None]);
}

// Work in a device row alone makes nobody's replica the account's in place, and a sign-out counts it as work the server does not hold.
#[test]
fn work_in_a_device_row_alone_is_added_to_the_account_and_counted_as_it_leaves() {
    let hooked = hooked();
    let rows = r#"{"probe":{"picture:card0001":{"work":true}}}"#;
    let nobodys = replica("a1", "anon", None, &format!(r#","device":{rows}"#));
    let mut host = seeded(&hooked, "a1", &[nobodys]);

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    let sign_in = host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();
    let sign_out = host.request(&StepCall::sign_out(&json(r#"{"op":"signOut"}"#), &[])).unwrap();

    assert_eq!(sign_in.as_str(), r#"{"complete":true,"due":[]}"#);
    assert_eq!(
        sign_out.as_str(),
        format!(
            r#"{{"complete":false,"counted":["{}"],"pending":1,"ready":0,"sent":0,"unsent":1}}"#,
            pin("picture:card0001", r#"{"work":true}"#)
        )
    );
    assert_eq!(device_rows(&host), [Some(rows.to_string())]);
}

// Rows that no product calls work are nobody's reason to hand a replica over: the account gets one of its own, and they stay behind.
#[test]
fn device_rows_that_hold_no_work_stay_with_nobody() {
    let hooked = hooked();
    let rows = r#"{"probe":{"picture:card0001":"First photo","rack":{"plates":20}}}"#;
    let nobodys = replica("a1", "anon", None, &format!(r#","device":{rows}"#));
    let mut host = seeded(&hooked, "a1", &[nobodys]);

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"probe":true}}"#);
    let minted = [ReplicaId::new("rp_000000000000000000000000000000c1").unwrap()];
    let sign_in = host.request(&StepCall::sign_in(&sign_in, &minted)).unwrap();

    assert_eq!(sign_in.as_str(), r#"{"complete":true,"due":[]}"#);
    assert_eq!(device_rows(&host), [Some(rows.to_string()), None]);
}

// What is discarded meets nothing: the account's own rack stands as it was, though the other product's work joins the replica it is in.
#[test]
fn a_discarded_products_rows_are_not_merged_into_the_accounts() {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let diary = r#""products": {"diary": {"surfaces": ["web"], "device": {"draft": {"keyPattern": "^draft$", "value": {"type": "json"}}}},"#;
    let both = Registry::load(&json(&probe.replace(r#""products": {"#, diary))).unwrap();
    let hooks = ProbeHooks.hooks().with_hook(
        Hook::PendingRows,
        ProductName::new("diary").unwrap(),
        &["draft"],
    );
    let both = Replica::new(both).with_hooks(hooks).unwrap();
    let nobodys = replica(
        "a1",
        "anon",
        None,
        r#","device":{"diary":{"draft":{"work":true}},"probe":{"rack":{"bars":1,"work":true}}}"#,
    );
    let janes = replica(
        "c1",
        "dormant",
        Some("Jane Roe"),
        r#","device":{"probe":{"rack":{"plates":100}}}"#,
    );
    let mut host = seeded(&both, "a1", &[nobodys, janes]);

    let sign_in = json(
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"probe":true},"decisions":{"probe":"discard"}}"#,
    );
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    assert_eq!(
        device_rows(&host),
        [Some(
            r#"{"diary":{"draft":{"work":true}},"probe":{"rack":{"plates":100}}}"#.to_string()
        )]
    );
}

// The racks are the product's to merge, whole on both sides. Of a kind no hook merges the account's row stands, and a row the account does not have joins it.
#[test]
fn rows_that_meet_become_what_their_product_makes_of_them_and_the_others_stand_or_join() {
    let hooked = hooked();
    let nobodys = replica(
        "a1",
        "anon",
        None,
        r#","device":{"probe":{"picture:card0001":{"work":true},"picture:card0002":"First photo","rack":{"bars":1,"plates":20}}}"#,
    );
    let janes = replica(
        "c1",
        "dormant",
        Some("Jane Roe"),
        r#","device":{"probe":{"picture:card0002":"Janes photo","rack":{"plates":100}}}"#,
    );
    let mut host = seeded(&hooked, "a1", &[nobodys, janes]);

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    assert_eq!(
        device_rows(&host),
        [Some(
            r#"{"probe":{"picture:card0001":{"work":true},"picture:card0002":"Janes photo","rack":{"bars":1,"plates":100}}}"#
                .to_string()
        )]
    );
}

// Two drafts under one key are each a person's, and no hook makes one of them: nothing is adopted, and both stay where they are. The same draft on both sides is one.
#[test]
fn a_sign_in_whose_work_meets_other_work_under_one_key_changes_nothing() {
    let hooked = hooked();
    let nobodys = |draft: &str| {
        let row = format!(
            r#","device":{{"probe":{{"picture:card0001":{{"text":"{draft}","work":true}}}}}}"#
        );
        replica("a1", "anon", None, &row)
    };
    let janes = r#","device":{"probe":{"picture:card0001":{"text":"Janes draft","work":true}}}"#;
    let janes = replica("c1", "dormant", Some("Jane Roe"), janes);
    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);

    let mut differing = seeded(&hooked, "a1", &[nobodys("First draft"), janes.clone()]);
    let before = differing.store().bodies();
    let refused = differing.request(&StepCall::sign_in(&sign_in, &[]));
    let mut alike = seeded(&hooked, "a1", &[nobodys("Janes draft"), janes]);
    alike.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    assert_eq!(refused, Err(HostError::Refused(Refusal::DeviceRowsDiffer)));
    assert_eq!(differing.store().bodies(), before);
    assert_eq!(
        device_rows(&alike),
        [Some(
            r#"{"probe":{"picture:card0001":{"text":"Janes draft","work":true}}}"#.to_string()
        )]
    );
}

#[test]
fn a_keep_drops_the_rows_that_end_with_the_account_and_keeps_the_others() {
    let hooked = hooked();
    let nobodys = replica("a1", "anon", None, "");
    let johns = replica(
        "b1",
        "bound",
        Some("John Doe"),
        r#","device":{"probe":{"picture:card0001":{"ends":true},"picture:card0002":{"ends":false},"rack":{"ends":true}}}"#,
    );
    let mut host = seeded(&hooked, "b1", &[nobodys, johns]);

    let sign_out = json(r#"{"op":"signOut","choice":"keep"}"#);
    host.request(&StepCall::sign_out(&sign_out, &[])).unwrap();

    assert_eq!(
        device_rows(&host),
        [
            None,
            Some(
                r#"{"probe":{"picture:card0002":{"ends":false},"rack":{"ends":true}}}"#.to_string()
            ),
        ]
    );
}

// A picture may be large and is asked about by no hook that does not name it. A discard leaves no row, so nobody is asked which end.
#[test]
fn a_question_carries_the_rows_of_the_kinds_its_hook_names_and_no_other() {
    let probe = ProductName::new("probe").unwrap();
    let rack_alone = Hooks::default()
        .with_hook(Hook::PendingRows, probe.clone(), &["rack"])
        .with_hook(Hook::EndingRows, probe.clone(), &["picture"]);
    let replica_of_racks =
        Replica::new(load_probe_registry().unwrap()).with_hooks(rack_alone).unwrap();
    let johns = replica(
        "b1",
        "bound",
        Some("John Doe"),
        r#","device":{"probe":{"picture:card0001":"First photo","rack":{"plates":20}}}"#,
    );
    let host = seeded(
        &replica_of_racks,
        "b1",
        &[replica("a1", "anon", None, ""), johns],
    );
    let rows = |row_key: &str, value: Json| {
        BTreeMap::from([(
            probe.clone(),
            RowValues::new(BTreeMap::from([(row_key.into(), value)])),
        )])
    };

    let sign_out = request(&replica_of_racks, "signOut", r#"{"choice":"keep"}"#);
    let pending = asked(&replica_of_racks, host.store(), &sign_out, &[]);
    let none_pending =
        HookAnswer::PendingRows(BTreeMap::from([(probe.clone(), BTreeSet::default())]));
    let none_pending = [none_pending];
    let ending = asked(&replica_of_racks, host.store(), &sign_out, &none_pending);
    let discard = request(&replica_of_racks, "signOut", r#"{"choice":"discard"}"#);
    let discarded = asked(&replica_of_racks, host.store(), &discard, &none_pending);

    assert_eq!(
        [pending, ending, discarded],
        [
            Ok(Some(Question::PendingRows(rows(
                "rack",
                json(r#"{"plates":20}"#)
            )))),
            Ok(Some(Question::EndingRows(rows(
                "picture:card0001",
                json(r#""First photo""#)
            )))),
            Ok(None),
        ]
    );
}

// An answer speaks of the products it was asked of and of their rows. One that does not is a fault of the product's, and nothing is written by it.
#[test]
fn an_answer_that_names_what_it_was_not_asked_of_ends_the_change() {
    let hooked = hooked();
    let probe = ProductName::new("probe").unwrap();
    let diary = ProductName::new("diary").unwrap();
    let nobodys = replica(
        "a1",
        "anon",
        None,
        r#","device":{"probe":{"rack":{"work":true}}}"#,
    );
    let janes = replica("c1", "dormant", Some("Jane Roe"), "");
    let host = seeded(&hooked, "a1", &[nobodys, janes]);
    let sign_in = request(
        &hooked,
        "signIn",
        r#"{"account":"Jane Roe","holdsRecords":{}}"#,
    );

    let pending = |product: &ProductName, row_key: &str| {
        HookAnswer::PendingRows(BTreeMap::from([(
            product.clone(),
            BTreeSet::from([row_key.into()]),
        )]))
    };
    let adopted = |product: &ProductName, row_key: &str| {
        let rows = RowValues::new(BTreeMap::from([(row_key.into(), Json::Bool(true))]));
        HookAnswer::AdoptedRows(BTreeMap::from([(product.clone(), rows)]))
    };
    let refused = |answers: &[HookAnswer]| {
        asked(&hooked, host.store(), &sign_in, answers)
            .map(|question| question.map(|question| question.hook()))
    };

    let of_pending = Err(Refusal::Misanswered(Hook::PendingRows));
    let of_adopted = Err(Refusal::Misanswered(Hook::AdoptedRows));
    assert_eq!(
        [
            refused(&[HookAnswer::PendingRows(BTreeMap::new())]),
            refused(&[pending(&diary, "rack")]),
            refused(&[pending(&probe, "picture:card0001")]),
            refused(&[pending(&probe, "rack")]),
            refused(&[
                pending(&probe, "rack"),
                HookAnswer::AdoptedRows(BTreeMap::new()),
            ]),
            refused(&[pending(&probe, "rack"), adopted(&diary, "rack")]),
            refused(&[pending(&probe, "rack"), adopted(&probe, "picture:card0001")]),
        ],
        [
            of_pending.clone(),
            of_pending.clone(),
            of_pending,
            Ok(Some(Hook::AdoptedRows)),
            of_adopted.clone(),
            of_adopted.clone(),
            of_adopted,
        ]
    );
}

// A product may merge the rows that met into fewer, and the account's own that it left out goes with those of nobody's.
struct OneRack;

impl ProductHooks for OneRack {
    fn hooks(&self) -> Hooks {
        let probe = ProductName::new("probe").unwrap();
        let hooks = Hooks::default().with_hook(Hook::PendingRows, probe.clone(), &["rack"]);
        hooks.with_hook(Hook::AdoptedRows, probe, &["rack", "picture"])
    }

    fn pending_rows(&self, _product: &ProductName, rows: &RowValues) -> BTreeSet<Box<str>> {
        rows.rows().keys().cloned().collect()
    }

    fn adopted_rows(&self, _product: &ProductName, met: &MetRows) -> RowValues {
        let both = met.incoming().rows().len() + met.kept().rows().len();
        let count = ObjectBuilder::new().count("rows", both as u64).object();
        RowValues::new(BTreeMap::from([("rack".into(), count)]))
    }

    fn ending_rows(&self, _product: &ProductName, _rows: &RowValues) -> BTreeSet<Box<str>> {
        BTreeSet::default()
    }

    fn push_result(
        &self,
        _product: &ProductName,
        _result: &HeardResult,
        _over: &HeardResults,
    ) -> ResultEdits {
        unreachable!("this product hears no result")
    }

    fn renamed_row(
        &self,
        _product: &ProductName,
        _renamed: &RenamedRecord,
        _row_key: &str,
        _value: &Json,
    ) -> KeptRow {
        unreachable!("this product renames no row")
    }

    fn landed_row(
        &self,
        _product: &ProductName,
        _row_key: &str,
        _kept: &Json,
        _moved: &Json,
    ) -> Json {
        unreachable!("this product merges no row")
    }
}

#[test]
fn a_row_its_product_merged_into_another_is_gone() {
    let replica_of_one = Replica::new(load_probe_registry().unwrap());
    let replica_of_one = replica_of_one.with_hooks(OneRack.hooks()).unwrap();
    let nobodys = replica(
        "a1",
        "anon",
        None,
        r#","device":{"probe":{"rack":{"plates":20}}}"#,
    );
    let janes = replica(
        "c1",
        "dormant",
        Some("Jane Roe"),
        r#","device":{"probe":{"picture:card0001":"Janes photo","rack":{"plates":100}}}"#,
    );
    let host = seeded(&replica_of_one, "a1", &[nobodys, janes]);

    let sign_in = request(
        &replica_of_one,
        "signIn",
        r#"{"account":"Jane Roe","holdsRecords":{}}"#,
    );
    let pending = asked(&replica_of_one, host.store(), &sign_in, &[]).unwrap();
    let pending = pending.unwrap().answered_by(&OneRack);
    let met = asked(
        &replica_of_one,
        host.store(),
        &sign_in,
        slice::from_ref(&pending),
    )
    .unwrap();
    let answered =
        sign_in.with_hook_answer(pending).with_hook_answer(met.unwrap().answered_by(&OneRack));
    let mut merging = MemoryHost::reopened(&replica_of_one, host.store().clone());
    merging.decide(&answered).unwrap();

    assert_eq!(
        device_rows(&merging),
        [Some(r#"{"probe":{"rack":{"rows":3}}}"#.to_string())]
    );
}

#[test]
fn a_hook_that_reads_a_kind_its_product_does_not_declare_is_not_registered() {
    let registered = |product: &str, kind: &str| {
        let hooks = Hooks::default().with_hook(
            Hook::EndingRows,
            ProductName::new(product).unwrap(),
            &[kind],
        );
        let replica = Replica::new(load_probe_registry().unwrap()).with_hooks(hooks);
        replica.map(|_| ()).map_err(|fault| fault.to_string())
    };

    assert_eq!(registered("probe", "picture"), Ok(()));
    assert_eq!(
        [registered("probe", "shelf"), registered("diary", "rack")],
        [(); 2].map(|()| Err(
            "`hooks` is not hooks that read kinds of row their products declare".to_string()
        ))
    );
}

// A host in another language is asked in frames: the hook by its name, and the rows by product in a frame of their own.
#[test]
fn a_question_crosses_the_door_by_its_hooks_name_with_the_rows_in_a_frame() {
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let door = door.with_hooks(br#"{"pendingRows":{"probe":["rack"]}}"#).unwrap();
    let nobodys = replica(
        "a1",
        "anon",
        None,
        r#","device":{"probe":{"rack":{"work":true}}}"#,
    );
    let device =
        format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#);
    let mut host = DoorHost::new(&door);
    host.request(&StepCall::seed_device(&json(&device))).unwrap();

    let args = json(r#"{"account":"Jane Roe","holdsRecords":{}}"#);
    let mut call = DoorCall::request("signIn", args);
    let directory = loop {
        let outcome = door.decide(&call.frames());
        let read = DoorOutcome::new(&outcome).unwrap();
        if read.question().unwrap().is_some() {
            break outcome.frames().unwrap().iter().map(|frame| frame.to_vec()).collect::<Vec<_>>();
        }
        for (selection, asked) in read.rows().unwrap() {
            call.load(selection, &host.store().load(&asked));
        }
    };

    let said: Vec<&str> =
        directory.iter().map(|frame| str::from_utf8(frame).unwrap()).take(2).collect();
    assert_eq!(
        said,
        [
            r#"{"outcome":"lacks","question":{"asked":1,"hook":"pendingRows"},"rows":[]}"#,
            r#"{"probe":{"rack":{"work":true}}}"#,
        ]
    );
}
