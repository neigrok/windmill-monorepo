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

// Which of the two a sign-in is by decides what an unanswered one leaves behind, so a call says one and not both, and only a page's sign-in asks nothing more.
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
    let sign_ins = [both, "", r#""account":"John Doe","asks":false"#];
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
