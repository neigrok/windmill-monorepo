use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::errors::Refusal;
use sync_replica::model::notice::Notice;
use sync_replica::model::unread::Unread;
use sync_replica::replica::Replica;
use sync_replica::store::body::Body;
use sync_replica::store::entity::{Entity, Stored};
use sync_replica::store::key::{Handle, Table};

// What the corpus pins of a sign-in and a sign-out no test here repeats. These hold what no claimed vector reaches: a store of two products, a change that is refused, and what a replica that lay dormant still followed.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

// The probe beside a second product, the diary, with one type and one kind of device row of its own.
fn two_products() -> Replica {
    let probe = fs::read_to_string(PROBE_REGISTRY).unwrap();
    let diary = r#""products": {"diary": {"surfaces": ["web"], "device": {"draft": {"keyPattern": "^draft$", "value": {"type": "json"}}}},"#;
    let page = r#""types": [{"type": "page", "scope": "product:diary", "identity": "keyed", "idPattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$",
                   "life": true, "deadRows": "spent", "origins": ["replica", "server"],
                   "fields": {"line": {"kind": "lww", "writer": "client", "domain": {"type": "string"}, "unit": "chars", "max": 40}}},"#;
    let both = probe.replace(r#""products": {"#, diary).replace(r#""types": ["#, page);
    Replica::new(Registry::load(&json(&both)).unwrap())
}

// A replica as the corpus gives one, with its account where it has one, and its other parts.
fn replica(id: &str, state: &str, account: Option<&str>, parts: &str) -> String {
    let account = account.map(|account| format!(r#""account":"{account}","#)).unwrap_or_default();
    format!(
        r#"{{"meta":{{"replica":"rp_000000000000000000000000000000{id}","state":"{state}",{account}"nextN":1,
                     "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}{parts}}}"#
    )
}

fn seeded<'r>(replica: &'r Replica, device: &str) -> MemoryHost<'r> {
    let mut host = MemoryHost::new(replica);
    host.request(&StepCall::seed_device(&json(device))).unwrap();
    host
}

fn device(host: &MemoryHost<'_>) -> Json {
    json(host.query(&StepCall::device()).unwrap().as_str())
}

fn part(device: &Json, place: usize, name: &str) -> Option<String> {
    let replica = &device.get("replicas").and_then(Json::as_array).unwrap()[place];
    replica.get(name).map(|part| Canonical::new(part).into_string())
}

// Each product is asked about by itself, in the order of their names, and a discard in one leaves the other's work and its device rows: nobody's replica becomes the account's in place, and its observers hear by name of all that went.
#[test]
fn a_sign_in_asks_of_each_product_and_a_discard_in_one_leaves_the_others_work() {
    let registry = two_products();
    let parts = r#","outbox":[
        {"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"held","commitOrder":1,"lineage":"anon",
         "releaseAt":9000,"stamp":"1000:0:r_aaaaaaaaaaaa",
         "intent":{"scope":"self/probe","gestureId":"g1","d":[{"t":"card","id":"card0001","f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]}}]}},
        {"localId":"g2/0","gestureId":"g2","scope":"self/diary","state":"ready","commitOrder":2,"lineage":"anon",
         "releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
         "intent":{"scope":"self/diary","gestureId":"g2","d":[{"t":"page","id":"2025-01-31","f":{"line":["Dear diary","2000:0:r_aaaaaaaaaaaa"]}}]}}],
        "device":{"diary":{"draft":"First draft"},"probe":{"rack":100}}"#;
    let nobodys = replica("a1", "anon", None, parts);
    let mut host = seeded(
        &registry,
        &format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#),
    );

    let asked =
        json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"diary":true,"probe":true}}"#);
    let asked = host.request(&StepCall::sign_in(&asked, &[])).unwrap();
    let answered = json(
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"diary":true,"probe":true},
            "decisions":{"diary":"add","probe":"discard"},"counted":{"diary":["g2/0"],"probe":["g1/0"]}}"#,
    );
    let answered = host.request(&StepCall::sign_in(&answered, &[])).unwrap();
    let after = device(&host);

    let due = r#""due":[{"count":{"page":1},"counted":["g2/0"],"kind":"signed-out","product":"diary"},{"count":{"card":1},"counted":["g1/0"],"kind":"signed-out","product":"probe"}]"#;
    assert_eq!(asked.as_str(), format!(r#"{{"complete":false,{due}}}"#));
    assert_eq!(answered.as_str(), format!(r#"{{"complete":true,{due}}}"#));
    assert_eq!(
        part(&after, 0, "device").as_deref(),
        Some(r#"{"diary":{"draft":"First draft"}}"#)
    );
    assert_eq!(
        host.changes().iter().map(Canonical::as_str).collect::<Vec<&str>>(),
        [
            r#"{"ended":[],"entries":["g1/0"],"notices":[],"rows":[],"scopes":[]}"#,
            concat!(
                r#"{"ended":[{"event":"discard","localId":"g1/0","outcome":"discarded"}],"entries":["g2/0"],"notices":[],"#,
                r#""rows":[{"keys":["rack"],"product":"probe"}],"#,
                r#""scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#
            ),
        ]
    );
    assert_eq!(host.events(), []);
}

// The account left a replica here: what is added joins it behind its own, the entries after its last and the notices after its last in the order they were written, and the journal with them. What is discarded in the other product goes with nobody's replica, its device row too.
#[test]
fn what_a_sign_in_adds_joins_the_accounts_own_replica_whole_and_nothing_discarded_does() {
    let registry = two_products();
    let notice = |id: &str, title: &str| {
        format!(
            r#"{{"id":"notice:{id}/0","scope":"self/probe","code":"too-large","at":1000,
                 "content":{{"d":[{{"t":"card","id":"card0009","f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let entry = |id: &str, product: &str, order: u64, lineage: &str, delta: &str| {
        format!(
            r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"self/{product}","state":"ready","commitOrder":{order},
                 "lineage":"{lineage}","releaseAt":0,"stamp":"2000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/{product}","gestureId":"{id}","d":[{delta}]}}}}"#
        )
    };
    let card = |id: &str, title: &str| {
        format!(r#"{{"t":"card","id":"{id}","f":{{"title":["{title}","2000:0:r_aaaaaaaaaaaa"]}}}}"#)
    };
    let page =
        r#"{"t":"page","id":"2025-01-31","f":{"line":["Dear diary","2000:0:r_aaaaaaaaaaaa"]}}"#;
    let act = r#"{"version":1,"actId":"g2","retained":true,"sourceEntries":[{"localId":"g2/0","originScope":"self/probe",
                  "recipes":[],"preimages":[],"written":[],"attempts":[]}]}"#;

    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(
            r#","outbox":[{},{}],"notices":[{},{}],"journal":[{act}],
                "device":{{"diary":{{"draft":"First draft"}},"probe":{{"rack":100}}}}"#,
            entry("g1", "diary", 1, "anon", page),
            entry("g2", "probe", 2, "anon", &card("card0002", "Small task")),
            notice("n2", "First page"),
            notice("n1", "Next page"),
        ),
    );
    let janes = replica(
        "c1",
        "dormant",
        Some("Jane Roe"),
        &format!(
            r#","outbox":[{}],"notices":[{},{}]"#,
            entry(
                "g3",
                "probe",
                7,
                "Jane Roe",
                &card("card0003", "Janes task")
            ),
            notice("n8", "Janes page"),
            notice("n9", "Janes next page"),
        ),
    );
    let mut host = seeded(
        &registry,
        &format!(
            r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys},{janes}]}}"#
        ),
    );

    let sign_in = json(
        r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"diary":true,"probe":true},
            "decisions":{"diary":"discard","probe":"add"}}"#,
    );
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    let joined = replica(
        "c1",
        "bound",
        Some("Jane Roe"),
        &format!(
            r#","outbox":[{},{}],"notices":[{},{},{},{}],"journal":[{act}],"device":{{"probe":{{"rack":100}}}}"#,
            entry(
                "g3",
                "probe",
                7,
                "Jane Roe",
                &card("card0003", "Janes task")
            ),
            entry(
                "g2",
                "probe",
                8,
                "Jane Roe",
                &card("card0002", "Small task")
            ),
            notice("n8", "Janes page"),
            notice("n9", "Janes next page"),
            notice("n2", "First page"),
            notice("n1", "Next page"),
        ),
    );
    let joined = joined
        .replace(
            r#""hlc":{"ms":0,"counter":0}"#,
            r#""hlc":{"ms":2000,"counter":0}"#,
        )
        .replace(
            r#""hlcHigh":"0:0:""#,
            r#""hlcHigh":"2000:0:r_aaaaaaaaaaaa""#,
        );
    let joined =
        format!(r#"{{"active":"rp_000000000000000000000000000000c1","replicas":[{joined}]}}"#);
    assert_eq!(device(&host), json(&joined));
}

// A refused save whose bytes this build does not read hides itself from every reading, and is a person's work all the same: it joins the account that comes, and is counted and pinned as it leaves, among the others by their ids. One that says it was dismissed, by a build that read it, is moved and not counted.
#[test]
fn a_refused_save_that_does_not_decode_is_moved_at_a_sign_in_and_counted_at_a_sign_out() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let parts = r#","outbox":[{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,"lineage":"anon",
                    "releaseAt":0,"stamp":"0:0:r_aaaaaaaaaaaa",
                    "intent":{"scope":"self/probe","gestureId":"g1","d":[{"t":"card","id":"card0001","f":{"title":["Big task","0:0:r_aaaaaaaaaaaa"]}}]}}],
                    "notices":[{"id":"notice:n1/0","scope":"self/probe","code":"too-large","at":1000,
                                "content":{"d":[{"t":"card","id":"card0002","f":{"title":["Small task","0:0:r_aaaaaaaaaaaa"]}}]}}]"#;
    let nobodys = replica("a1", "anon", None, parts);
    let janes = replica("c1", "dormant", Some("Jane Roe"), "");
    let host = seeded(
        &registry,
        &format!(
            r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys},{janes}]}}"#
        ),
    );
    let unread = |replica: &str| {
        let handle = Handle::new(&ReplicaId::new(replica).unwrap());
        let torn = Notice::key(&handle, "notice:g8/0");
        let dismissed = Notice::key(&handle, "notice:g9/0");
        [
            Body::stored(torn, br#"{"notice":"#),
            Body::stored(dismissed, br#"{"notice":{"dismissed":true}}"#),
        ]
    };
    let kept = unread("rp_000000000000000000000000000000a1").into_iter().flat_map(|body| {
        let error = Notice::read(&body, &[], registry.registry()).unwrap_err();
        Unread::kept(&body, error).unwrap().stored()
    });
    let records = host.store().records().into_iter().cloned().chain(kept);
    let mut host = MemoryHost::reopened(&registry, MemoryStore::holding(records.collect()));

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();
    let notices = host.store().bodies().into_iter();
    let notices: Vec<Body> = notices.filter(|body| body.key().table() == Table::Notice).collect();
    let leaving = host.request(&StepCall::sign_out(&json(r#"{"op":"signOut"}"#), &[])).unwrap();

    assert_eq!(notices[..2], unread("rp_000000000000000000000000000000c1"));
    assert_eq!(
        leaving.as_str(),
        r#"{"complete":false,"counted":["g1/0","notice:g8/0","notice:n1/0"],"ready":1,"refused":2,"sent":0,"unsent":3}"#
    );
}

// A record is one of its scope: two trees each have a tag of the same id, and both are counted.
#[test]
fn a_sign_in_counts_a_record_once_in_each_scope_it_was_written_in() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let tag = |id: &str, tree: &str, order: u64| {
        format!(
            r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"tree/{tree}","state":"ready","commitOrder":{order},"lineage":"anon",
                 "releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"tree/{tree}","gestureId":"{id}","d":[{{"t":"tag","id":"work","f":{{"label":["Work","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        )
    };
    let tags = [
        tag("g1", "b_00000001", 1),
        tag("g2", "b_00000001", 2),
        tag("g3", "b_00000002", 3),
    ];
    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(r#","outbox":[{}]"#, tags.join(",")),
    );
    let mut host = seeded(
        &registry,
        &format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#),
    );

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{"probe":true}}"#);
    let asked = host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();

    assert_eq!(
        asked.as_str(),
        r#"{"complete":false,"due":[{"count":{"tag":2},"counted":["g1/0","g2/0","g3/0"],"kind":"signed-out","product":"probe"}]}"#
    );
}

// The account that is signed in leaves first, and an open sign-out ends first. Only what an account left is given up. A change that is refused leaves the store as it was.
#[test]
fn a_change_of_account_is_refused_beside_an_account_that_is_signed_in_and_while_a_sign_out_is_open()
{
    let registry = Replica::new(load_probe_registry().unwrap());
    let johns = replica("b1", "bound", Some("John Doe"), "");
    let nobodys = replica("a1", "anon", None, "");
    let signed_in = format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{nobodys},{johns}]}}"#
    );
    let leaving = format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{johns}],
            "meta":{{"signOut":{{"holder":"first tab","phase":"flush","deadline":10000}}}}}}"#
    );
    let signed_out =
        format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#);
    let half_signed_out = format!(
        r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}],
            "meta":{{"signOut":{{"holder":"first tab","phase":"flush","deadline":10000}}}}}}"#
    );

    let minted = [ReplicaId::new("rp_000000000000000000000000000000c1").unwrap()];
    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    let sign_in = StepCall::sign_in(&sign_in, &minted);
    let sign_out = StepCall::sign_out(&json(r#"{"op":"signOut","choice":"discard"}"#), &minted);
    let given_up =
        json(r#"{"op":"discardUnsent","replica":"rp_000000000000000000000000000000b1"}"#);
    let given_up = StepCall::discard_unsent(&given_up);
    let refused = |device: &str, call: &StepCall| {
        let mut host = seeded(&registry, device);
        let before = host.store().bodies();
        let refused = host.request(call).unwrap_err();
        assert_eq!(host.store().bodies(), before);
        refused
    };

    assert_eq!(
        [
            refused(&signed_in, &sign_in),
            refused(&half_signed_out, &sign_in),
            refused(&leaving, &sign_out),
            refused(&signed_out, &sign_out),
            refused(&signed_in, &given_up),
        ],
        [
            Refusal::SignedIn,
            Refusal::SignOutOpen,
            Refusal::SignOutOpen,
            Refusal::SignedOut,
            Refusal::NotDormant,
        ]
        .map(HostError::Refused)
    );
}

// A replica that is taken up again follows every scope anew: what it had read of the server is as old as its account's leaving.
#[test]
fn an_accounts_own_replica_that_is_taken_up_again_holds_no_cursor_and_no_row_of_before() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let nobodys = replica("a1", "anon", None, "");
    let row = r#"{"t":"card","id":"card0001","seq":2,"rc":1000,"ru":1000,"f":{"title":["Old task","1000:0:r_aaaaaaaaaaaa"]}}"#;
    let digest = Digest::ZERO.add_hash(RowHash::new(&Canonical::new(&json(row))));
    let followed = format!(
        r#","confirmed":{{"self/probe":[{row}]}},
            "cursors":{{"self/probe":{{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","booted":true,"digest":"{digest}"}}}}"#
    );
    let janes = replica("c1", "dormant", Some("Jane Roe"), &followed);
    let mut host = seeded(
        &registry,
        &format!(
            r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys},{janes}]}}"#
        ),
    );

    let sign_in = json(r#"{"op":"signIn","account":"Jane Roe","holdsRecords":{}}"#);
    host.request(&StepCall::sign_in(&sign_in, &[])).unwrap();
    let after = device(&host);

    assert_eq!(
        ["cursors", "confirmed"].map(|followed| part(&after, 1, followed)),
        [None, None]
    );
}

// What was held is kept as ready, though nobody was asked before. The credential that paused nobody's replica goes with the account that leaves, so the replica that writes from here on is not paused.
#[test]
fn a_keep_that_is_said_at_once_releases_what_was_held_and_leaves_nobodys_replica_unpaused() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let nobodys = replica("a1", "anon", None, "");
    let paused = nobodys.replace(r#""authPaused":false"#, r#""authPaused":true"#);
    let held = r#","outbox":[{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"held","commitOrder":1,"lineage":"John Doe",
                   "releaseAt":9000,"stamp":"0:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g1","d":[{"t":"card","id":"card0001","f":{"title":["Big task","0:0:r_aaaaaaaaaaaa"]}}]}}]"#;
    let johns = replica("b1", "bound", Some("John Doe"), held);
    let mut host = seeded(
        &registry,
        &format!(
            r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{paused},{johns}]}}"#
        ),
    );

    let sign_out = json(r#"{"op":"signOut","choice":"keep"}"#);
    host.request(&StepCall::sign_out(&sign_out, &[])).unwrap();

    let released = johns.replace(r#""state":"bound""#, r#""state":"dormant""#);
    let released = released.replace(r#""state":"held""#, r#""state":"ready""#);
    let left = format!(
        r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys},{released}]}}"#
    );
    assert_eq!(device(&host), json(&left));
}

// A person turns away from the account that waits for their answer, and from no other: what another account's sign-in asked of them still waits, and no start resumes one that was cancelled.
#[test]
fn a_cancel_ends_the_wait_of_its_own_account_alone_and_leaves_the_work_with_nobody() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let work = r#","outbox":[{"localId":"g1/0","gestureId":"g1","scope":"self/probe","state":"ready","commitOrder":1,"lineage":"anon",
                   "releaseAt":0,"stamp":"0:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g1","d":[{"t":"card","id":"card0001","f":{"title":["Big task","0:0:r_aaaaaaaaaaaa"]}}]}}]"#;
    let nobodys = replica("a1", "anon", None, work);
    let device_that_waits = |waits: &str| {
        json(&format!(
            r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]{waits}}}"#
        ))
    };
    let waiting = device_that_waits(r#","meta":{"pendingSignIn":{"account":"Jane Roe"}}"#);
    let mut host = MemoryHost::new(&registry);
    host.request(&StepCall::seed_device(&waiting)).unwrap();

    let cancel = |account: &str| {
        StepCall::cancel_sign_in(&json(&format!(
            r#"{{"op":"cancelSignIn","account":"{account}"}}"#
        )))
    };
    let another = host.request(&cancel("John Doe")).unwrap();
    let after_another = device(&host);
    let its_own = host.request(&cancel("Jane Roe")).unwrap();
    let after_its_own = device(&host);

    assert_eq!(
        [another.as_str(), its_own.as_str()],
        [
            r#"{"credential":"John Doe"}"#,
            r#"{"credential":"Jane Roe"}"#
        ]
    );
    assert_eq!(after_another, waiting);
    assert_eq!(after_its_own, device_that_waits(""));
}

// A screen says how much was made signed out before a sign-in asks of it, each product by itself, with what is still held; of a replica that is gone it says nothing was.
#[test]
fn the_work_made_signed_out_is_counted_by_product_before_anyone_signs_in() {
    let registry = two_products();
    let entry = |id: &str, product: &str, state: &str, order: u64, delta: &str| {
        format!(
            r#"{{"localId":"{id}/0","gestureId":"{id}","scope":"self/{product}","state":"{state}","commitOrder":{order},"lineage":"anon",
                 "releaseAt":{},"stamp":"0:0:r_aaaaaaaaaaaa",
                 "intent":{{"scope":"self/{product}","gestureId":"{id}","d":[{delta}]}}}}"#,
            if state == "held" { 9000 } else { 0 }
        )
    };
    let card = r#"{"t":"card","id":"card0001","f":{"title":["Big task","0:0:r_aaaaaaaaaaaa"]}}"#;
    let next_card =
        r#"{"t":"card","id":"card0002","f":{"title":["Small task","0:0:r_aaaaaaaaaaaa"]}}"#;
    let page = r#"{"t":"page","id":"2025-01-31","f":{"line":["Dear diary","0:0:r_aaaaaaaaaaaa"]}}"#;
    let outbox = [
        entry("g1", "probe", "ready", 1, card),
        entry("g2", "probe", "held", 2, &format!("{card},{next_card}")),
        entry("g3", "diary", "ready", 3, page),
    ];
    let nobodys = replica(
        "a1",
        "anon",
        None,
        &format!(r#","outbox":[{}]"#, outbox.join(",")),
    );
    let host = seeded(
        &registry,
        &format!(r#"{{"active":"rp_000000000000000000000000000000a1","replicas":[{nobodys}]}}"#),
    );

    let counted = |id: &str, product: &str| {
        let step = format!(
            r#"{{"op":"anonCount","replica":"rp_000000000000000000000000000000{id}","product":"{product}"}}"#
        );
        host.query(&StepCall::anon_count(&json(&step))).unwrap().as_str().to_string()
    };
    assert_eq!(
        [
            counted("a1", "probe"),
            counted("a1", "diary"),
            counted("b1", "probe"),
        ],
        [r#"{"card":2}"#, r#"{"page":1}"#, "{}"]
    );
}
