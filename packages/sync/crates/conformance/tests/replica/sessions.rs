use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts, starting_actor};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::door::Door;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::replica::Replica;
use sync_replica::store::key::Table;

// The corpus runs a page's reads of its session. These hold what no vector reaches: every way a store lets go of a replica's id, and what a store says once it was cleared.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn id(place: u64) -> ReplicaId {
    ReplicaId::new(&format!("rp_{place:032}")).unwrap()
}

// A replica with one entry, by the place of its id.
fn replica(place: u64, state: &str, account: Option<&str>) -> String {
    let named = account.map(|account| format!(r#""account":"{account}","#)).unwrap_or_default();
    let lineage = account.unwrap_or("anon");
    format!(
        r#"{{"meta":{{"replica":"{replica}","state":"{state}",{named}"nextN":1,"hlc":{{"ms":1000,"counter":0}},
                     "hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,"offsetSamples":[],
                     "serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "outbox":[{{"localId":"g{place}/0","gestureId":"g{place}","scope":"self/probe","state":"ready","commitOrder":1,
                         "lineage":"{lineage}","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                         "intent":{{"scope":"self/probe","gestureId":"g{place}",
                                   "d":[{{"t":"card","id":"card000{place}","f":{{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}]}}"#,
        replica = id(place).as_str(),
    )
}

// A store whose browser holds John Doe's session, or one that keeps no session, as a phone's does.
fn store<'r>(registry: &'r Replica, session: bool, replicas: &[String]) -> MemoryHost<'r> {
    let meta = match session {
        true => {
            r#""session":{"id":"first session","account":"John Doe","pushedReplica":null,"state":"held"}"#
        }
        false => "",
    };
    let device = format!(
        r#"{{"active":"{}","meta":{{{meta}}},"replicas":[{}]}}"#,
        id(1).as_str(),
        replicas.join(",")
    );

    let mut host = MemoryHost::new(registry);
    host.request(&StepCall::seed_device(&json(&device))).unwrap();
    host
}

fn former_replicas(host: &MemoryHost<'_>) -> Vec<String> {
    let bodies = host.store().bodies().into_iter();
    let records = bodies.filter(|body| body.key().table() == Table::DeviceMeta);
    let former = records.map(|body| {
        let record = body.json().unwrap();
        let former = record.get("formerReplicas").and_then(Json::as_array).unwrap_or_default();
        let former = former.iter().map(|id| id.as_str().unwrap().trim_start_matches("rp_0"));
        former.map(|id| id.trim_start_matches('0').to_owned()).collect::<Vec<String>>()
    });
    former.flatten().collect()
}

// A replica gives up its id where the server names it anew, where the server was restored, where the store was, and where the replica goes whole. A store that keeps no session has no use for the ids and writes none.
#[test]
fn a_store_that_keeps_a_session_remembers_each_id_it_lets_go_and_one_that_keeps_none_does_not() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let nobodys = replica(1, "anon", None);
    let johns = replica(1, "bound", Some("John Doe"));
    let janes = replica(2, "dormant", Some("Jane Roe"));
    let johns_own = replica(2, "dormant", Some("John Doe"));
    let actor = [starting_actor()];
    let given_up = format!(r#"{{"op":"discardUnsent","replica":"{}"}}"#, id(2).as_str());

    let signs_in = json(r#"{"op":"signIn","account":"John Doe","holdsRecords":{}}"#);
    let signs_out = |choice: &str| json(&format!(r#"{{"op":"signOut","choice":"{choice}"}}"#));
    let restored = json(r#"{"op":"engineStart","backupGuard":null}"#);
    let guard = [ForkGuard::new("fg_00000000000000000000000000000001")];
    let steps: [(&[&String], StepCall, &[&str]); 9] = [
        (
            &[&johns],
            StepCall::reidentify(starting_actor(), &[id(3)], &actor),
            &["1"],
        ),
        (
            &[&johns],
            StepCall::epoch_change(
                &json(r#"{"op":"epochChange","epoch":"ep-2"}"#),
                starting_actor(),
                &[id(3)],
                &actor,
            ),
            &["1"],
        ),
        (
            &[&johns, &janes],
            StepCall::engine_start(&restored, &[id(3), id(4)], &actor, &guard),
            &[],
        ),
        (
            &[&johns, &janes],
            StepCall::discard_unsent(&json(&given_up)),
            &["2"],
        ),
        (
            &[&nobodys, &johns_own],
            StepCall::sign_in(&signs_in, &[]),
            &["1"],
        ),
        (&[&nobodys], StepCall::sign_in(&signs_in, &[]), &[]),
        (
            &[&johns],
            StepCall::sign_out(&signs_out("discard"), &[id(3)]),
            &["1"],
        ),
        (
            &[&johns],
            StepCall::sign_out(&signs_out("keep"), &[id(3)]),
            &[],
        ),
        (&[&johns], StepCall::release_all(), &[]),
    ];

    for (replicas, step, let_go) in steps {
        let replicas: Vec<String> = replicas.iter().map(|replica| (*replica).clone()).collect();
        let remembered = [true, false].map(|session| {
            let mut host = store(&registry, session, &replicas);
            host.request(&step).unwrap();
            former_replicas(&host)
        });
        assert_eq!(remembered, [let_go, &[]], "{}", step.name());
    }
}

// The word says that a store was cleared and nothing of whose it is. It is said once: the store's own record says it was.
#[test]
fn a_cleared_store_is_told_of_once_and_by_no_name_through_the_calls_and_the_door() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let device = format!(
        r#"{{"active":"{}","replicas":[{}]}}"#,
        id(1).as_str(),
        replica(1, "anon", None)
    );
    let read = format!(
        r#"{{"op":"hearSession","read":{{"id":"first session","account":"John Doe","pushedReplica":"{}"}}}}"#,
        id(9).as_str()
    );
    let sign_in =
        r#"{"op":"signIn","session":"first session","holdsRecords":{"probe":true},"asks":false}"#;

    // Jane's session in a store that is John's says nothing of his: what she pushed was never here.
    let mut johns = store(&registry, true, &[replica(1, "bound", Some("John Doe"))]);
    let janes = read.replace("John Doe", "Jane Roe");
    johns.request(&StepCall::hear_session(&json(&janes))).unwrap();
    assert_eq!(johns.telemetry(), []);

    // And a host that signs in by an account holds its credential itself, so it judges no session.
    let mut by_account = MemoryHost::new(&registry);
    by_account.request(&StepCall::seed_device(&json(&device))).unwrap();
    by_account.request(&StepCall::hear_session(&json(&read))).unwrap();
    let signs_in = json(r#"{"op":"signIn","account":"John Doe","holdsRecords":{}}"#);
    by_account.request(&StepCall::sign_in(&signs_in, &[])).unwrap();
    assert_eq!(by_account.telemetry(), []);

    // Nobody's replica that goes into John's own is no replica the store still holds: a session that last pushed for it finds the store cleared, as the reference has it.
    let mut joined = store(
        &registry,
        false,
        &[
            replica(1, "anon", None),
            replica(2, "dormant", Some("John Doe")),
        ],
    );
    let pushed_for_nobodys = read.replace(id(9).as_str(), id(1).as_str());
    joined.request(&StepCall::hear_session(&json(&pushed_for_nobodys))).unwrap();
    joined.request(&StepCall::sign_in(&json(sign_in), &[])).unwrap();
    let told: Vec<&str> = joined.telemetry().iter().map(Canonical::as_str).collect();
    assert_eq!(told, [r#"{"event":"sync-store-cleared"}"#]);

    for hosts in [&registry as &dyn StepHosts, &door] {
        let mut host = hosts.open();
        host.request(&StepCall::seed_device(&json(&device))).unwrap();

        let told = [
            StepCall::hear_session(&json(&read)),
            StepCall::sign_in(&json(sign_in), &[]),
            StepCall::hear_session(&json(&read)),
        ]
        .map(|step| {
            host.request(&step).unwrap();
            let told = host.telemetry().iter().map(Canonical::as_str);
            told.collect::<Vec<&str>>().join(" ")
        });

        let cleared = r#"{"event":"sync-store-cleared"}"#;
        assert_eq!(told, ["", cleared, cleared]);
    }
}

// What a store makes of each read, by what it knew: the session it holds, one whose end it owes and one that ended. A read says whether it was heard, and leaves the session the store knows, where that one is on its way out, and whether the active replica rests. One asked before the store knew the session it knows is overtaken where it names another, and any that names another is while an end is owed.
#[test]
fn a_read_of_the_account_is_heard_by_what_the_store_knew_and_by_whose_replica_it_is_bound_to() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let resting = |replica: &str| replica.replace(r#""authPaused":false"#, r#""authPaused":true"#);
    let nobodys = replica(1, "anon", None);
    let nobodys_rests = resting(&nobodys);
    let johns = resting(&replica(1, "bound", Some("John Doe")));
    let read = |id: &str, account: &str| {
        format!(r#"{{"id":"{id}","account":"{account}","pushedReplica":null}}"#)
    };
    let reads = [
        "null".to_owned(),
        read("first", "John Doe"),
        read("next", "John Doe"),
        read("next", "Jane Roe"),
    ];

    let heard = |replica: &str, known: &str, read: &str, since: &str| {
        let device = format!(
            r#"{{"active":"{}","meta":{{"session":{{"id":"first","account":"John Doe","pushedReplica":null,"state":"{known}"}}}},
                "replicas":[{replica}]}}"#,
            id(1).as_str()
        );
        let mut host = MemoryHost::new(&registry);
        host.request(&StepCall::seed_device(&json(&device))).unwrap();

        let step = format!(r#"{{"op":"hearSession","read":{read}{since}}}"#);
        let heard = host.request(&StepCall::hear_session(&json(&step))).unwrap();

        let after = json(host.query(&StepCall::device()).unwrap().as_str());
        let session = after.get("meta").and_then(|meta| meta.get("session")).unwrap();
        let [known, state] = ["id", "state"].map(|part| session.get(part).unwrap().as_str());
        let rests = Canonical::new(&after).as_str().contains(r#""authPaused":true"#);
        let rests = if rests { "rests" } else { "goes on" };
        format!(
            "{} {} {} {rests}",
            heard.as_str(),
            known.unwrap(),
            state.unwrap()
        )
    };
    let row = |replica: &str, known: &str, since: &str| {
        let answers = reads.iter().map(|read| heard(replica, known, read, since));
        answers.collect::<Vec<String>>().join(" | ")
    };

    let older = r#","since":"older""#;
    assert_eq!(
        [
            row(&johns, "held", ""),
            row(&johns, "owed", ""),
            row(&johns, "ended", ""),
            row(&johns, "held", older),
            row(&nobodys_rests, "held", ""),
            row(&nobodys, "held", ""),
        ],
        [
            "true first held rests | true first held goes on | true next held goes on | true next held rests",
            "false first owed rests | true first owed rests | false first owed rests | false first owed rests",
            "true first ended rests | true first ended rests | true next held goes on | true next held rests",
            "false first held rests | true first held goes on | false first held rests | false first held rests",
            "true first held goes on | true first held rests | true next held rests | true next held rests",
            "true first held goes on | true first held goes on | true next held goes on | true next held goes on",
        ]
    );
}

// John leaves, and the server is owed the end of a session of his the browser holds: not of Jane's, and not of one that ended. The answer of an end is of the session it names, where the store owes it one, and frees nobody's replica of what a refusal paused in it.
#[test]
fn an_end_is_owed_of_the_leavers_session_alone_and_an_answer_ends_what_is_owed_by_its_name() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let johns = replica(1, "bound", Some("John Doe"));
    let resting = replica(1, "anon", None).replace(r#""authPaused":false"#, r#""authPaused":true"#);
    let after = |replica: &str, account: &str, state: &str, step: &StepCall| {
        let device = format!(
            r#"{{"active":"{}","replicas":[{replica}],
                "meta":{{"session":{{"id":"first","account":"{account}","pushedReplica":null,"state":"{state}"}}}}}}"#,
            id(1).as_str()
        );
        let mut host = MemoryHost::new(&registry);
        host.request(&StepCall::seed_device(&json(&device))).unwrap();
        host.request(step).unwrap();

        let after = json(host.query(&StepCall::device()).unwrap().as_str());
        let session = after.get("meta").and_then(|meta| meta.get("session")).unwrap();
        let state = session.get("state").and_then(Json::as_str).unwrap().to_owned();
        let rests = Canonical::new(&after).as_str().contains(r#""authPaused":true"#);
        (state, rests)
    };

    let leaves = StepCall::sign_out(&json(r#"{"op":"signOut","choice":"keep"}"#), &[id(3)]);
    let left = [
        ("John Doe", "held"),
        ("John Doe", "ended"),
        ("Jane Roe", "held"),
    ]
    .map(|(account, state)| after(&johns, account, state, &leaves).0);
    assert_eq!(left, ["owed", "ended", "held"]);

    let ends = |session: &str| {
        let ends = format!(r#"{{"op":"endSession","session":"{session}"}}"#);
        StepCall::end_session(&json(&ends))
    };
    let answered = [("owed", "first"), ("owed", "other"), ("held", "first")]
        .map(|(state, session)| after(&resting, "John Doe", state, &ends(session)));
    assert_eq!(
        answered,
        [
            ("ended".into(), false),
            ("owed".into(), false),
            ("held".into(), false),
        ]
    );
}

// Which of the two a sign-in is by decides what an unanswered one leaves behind, so a call says one and not both. Whether it asks is said of either.
#[test]
fn a_sign_in_is_by_an_account_or_by_a_session_and_a_call_that_says_otherwise_is_not_read() {
    let registry = Replica::new(load_probe_registry().unwrap());
    let replicas = [replica(1, "anon", None)];
    let place = |step: StepCall| {
        let refused = store(&registry, true, &replicas).request(&step).unwrap_err();
        let HostError::Arguments(fault) = refused else {
            panic!("a call that cannot be read is a fault of its arguments");
        };
        fault.place().unwrap().to_owned()
    };

    let both = r#""account":"John Doe","session":"first session""#;
    let sign_ins = [both, "", r#""account":"John Doe","asks":"never""#];
    let sign_ins = sign_ins.map(|said| {
        let comma = if said.is_empty() { "" } else { "," };
        let step = format!(r#"{{"op":"signIn","holdsRecords":{{}}{comma}{said}}}"#);
        place(StepCall::sign_in(&json(&step), &[]))
    });
    let cancel = format!(r#"{{"op":"cancelSignIn",{both}}}"#);
    let cancel = place(StepCall::cancel_sign_in(&json(&cancel)));

    assert_eq!(sign_ins, ["args.account", "args.account", "args.asks"]);
    assert_eq!(cancel, "args.account");
}
