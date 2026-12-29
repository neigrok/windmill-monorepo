use std::collections::BTreeSet;
use std::fs;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, starting_actor};
use sync_conformance::replica::door_host::DoorHost;
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::id::{ReplicaId, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Heard, Request};
use sync_replica::decisions::subscribe::Subscribe;
use sync_replica::door::Door;
use sync_replica::heard::peer::PeerPost;
use sync_replica::instance::open::{OpenScope, TabId};
use sync_replica::instance::value::Instance;
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::cursor_rec::Tally;
use sync_replica::outcome::{Decision, Outbound};
use sync_replica::replica::Replica;
use sync_replica::store::key::{Handle, RowSet, Table};
use sync_replica::store::slice::Slice;

use crate::corpus_devices::CorpusDevices;

fn opened(scope: &str) -> OpenScope {
    OpenScope::new(&ScopeRef::new(scope).unwrap()).unwrap()
}

// One replica of the probe, in a state and with what it knows of scopes, as a canonical device.
fn device(state_and_account: &str, known: &str) -> Json {
    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001",{state_and_account},"nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
            "known":{known}}}]}}"#
    );
    Json::parse(device.as_bytes()).unwrap()
}

// What the device a host's store holds knows of scopes, in the corpus's form.
fn known(host: &dyn StepHost) -> String {
    let device = host.query(&StepCall::device()).unwrap();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap();

    let known = replicas[0].get("known").unwrap_or(&Json::Null);
    Canonical::new(known).into_string()
}

#[test]
fn a_tree_not_found_is_asked_for_again_with_its_overlay_and_one_known_gone_stays_gone_and_held() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let bound = device(
        r#""state":"bound","account":"A""#,
        r#"{"tree/b_00000001":"not-found","self/overlay/b_00000001":"not-found",
            "tree/b_00000002":"gone","self/overlay/b_00000002":"not-found",
            "self/overlay/b_00000003":"gone"}"#,
    );
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    for host in hosts {
        host.request(&StepCall::seed_device(&bound)).unwrap();

        let asked_again = host.request(&StepCall::subscribe(&opened("tree/b_00000001"))).unwrap();
        let gone = host.request(&StepCall::subscribe(&opened("tree/b_00000002"))).unwrap();
        let never_pulled = host.request(&StepCall::subscribe(&opened("tree/b_00000003"))).unwrap();
        let held_twice = host.request(&StepCall::subscribe(&opened("tree/b_00000001"))).unwrap();

        assert_eq!(
            [
                asked_again.as_str(),
                gone.as_str(),
                never_pulled.as_str(),
                held_twice.as_str()
            ],
            ["null", r#""gone""#, "null", "null"]
        );
        // What was not found is forgotten, the tree's and its overlay's; what is gone stays, and so does all a gone tree's overlay is known by.
        assert_eq!(
            known(host),
            r#"{"self/overlay/b_00000002":"not-found","self/overlay/b_00000003":"gone","tree/b_00000002":"gone"}"#
        );
        assert_eq!(
            host.query(&StepCall::subscriptions()).unwrap().as_str(),
            r#"["self/probe","tree/b_00000001","self/overlay/b_00000001","tree/b_00000003"]"#
        );
    }

    // Each subscribe is a holder, the gone tree's too, so each is let go once.
    assert_eq!(
        by_calls.instance().canonical().as_str(),
        concat!(
            r#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[{"holders":2,"scope":"tree/b_00000001"},{"holders":1,"scope":"tree/b_00000002"},"#,
            r#"{"holders":1,"scope":"tree/b_00000003"}],"peers":[]},"presence":{"present":true},"#,
            r#""puller":{"asleep":false,"awaiting":[],"every":false,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":["tree/b_00000001","self/overlay/b_00000001","tree/b_00000003"]},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
        )
    );
    assert_eq!(by_calls.most_rounds().get("subscribe"), Some(&2));
    assert_eq!(through_the_door.most_rounds().get("subscribe"), Some(&2));
}

#[test]
fn a_replica_no_account_is_bound_to_opens_a_tree_alone_and_an_overlay_only_by_its_own_name() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let anon = device(
        r#""state":"anon""#,
        r#"{"tree/b_00000001":"not-found","self/overlay/b_00000001":"not-found",
            "self/overlay/b_00000002":"not-found"}"#,
    );
    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    for host in hosts {
        host.request(&StepCall::seed_device(&anon)).unwrap();

        host.request(&StepCall::subscribe(&opened("tree/b_00000001"))).unwrap();
        assert_eq!(
            known(host),
            r#"{"self/overlay/b_00000001":"not-found","self/overlay/b_00000002":"not-found"}"#
        );

        host.request(&StepCall::subscribe(&opened("self/overlay/b_00000002"))).unwrap();
        assert_eq!(known(host), r#"{"self/overlay/b_00000001":"not-found"}"#);
        assert_eq!(
            host.query(&StepCall::subscriptions()).unwrap().as_str(),
            r#"["tree/b_00000001"]"#
        );
    }
}

// A tab opens two trees and closes one. The others follow what it holds open, so they hear of the one that is left, or they would pull the closed one for it for as long as they live.
#[test]
fn the_other_tabs_hear_what_is_left_open_as_a_tree_is_closed() {
    let probe = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&probe);
    host.request(&StepCall::seed_device(&device(
        r#""state":"bound","account":"A""#,
        "{}",
    )))
    .unwrap();
    host.request(&StepCall::subscribe(&opened("tree/b_00000001"))).unwrap();
    host.request(&StepCall::subscribe(&opened("tree/b_00000002"))).unwrap();

    let close = StepCall::unsubscribe(&opened("tree/b_00000001"), starting_actor());
    let closed = host.decide_step(&close, None).unwrap();

    assert_eq!(
        closed.next().send(),
        [Outbound::Scopes(vec![opened("tree/b_00000002")])]
    );
}

// The wrong host that still compiles: one that lets a preparation in between two rounds of a decision. Each evaluation answers the instance its call carried, so adopting the decision's drops what was prepared meanwhile.
#[test]
fn a_decision_answers_the_instance_its_call_carried_so_a_post_prepared_between_its_rounds_is_lost()
{
    let replica = Replica::new(load_probe_registry().unwrap());
    let store = MemoryStore::new();
    let started = Instance::new(starting_actor());
    let subscribe = Subscribe::new(opened("tree/b_00000001"), started.clone());
    let call = Call::new(Request::Subscribe(Box::new(subscribe)));
    let peer_said = Heard::Peer(PeerPost::Scopes {
        tab: TabId::new("first tab"),
        scopes: vec![opened("tree/b_00000002")],
    });

    let Decision::Lacks(lacks, read) = replica.decide(&call, Slice::default()) else {
        panic!("nothing is loaded, so the first evaluation lacks");
    };
    let prepared_meanwhile = replica.prepare(&peer_said, started);
    let answered = lacks.rows().iter().map(|selection| store.load(selection).unwrap());
    let Decision::Decided(decided) = replica.decide(&call, read.with(answered.collect())) else {
        panic!("a store of no replica answers every selection the first evaluation named");
    };

    assert_eq!(
        prepared_meanwhile.instance().canonical().as_str(),
        r#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[{"scopes":["tree/b_00000002"],"tab":"first tab"}]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":false,"faults":{"runs":[]},"joined":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
    );
    assert_eq!(
        decided.instance().unwrap().canonical().as_str(),
        r#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
    );

    // The queue's order, one turn after the other, keeps both.
    let in_turn = replica.prepare(&peer_said, decided.instance().unwrap().clone());
    assert_eq!(
        in_turn.instance().canonical().as_str(),
        concat!(
            r#"{"actor":"r_aaaaaaaaaaaa","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],"#,
            r#""peers":[{"scopes":["tree/b_00000002"],"tab":"first tab"}]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":false,"faults":{"runs":[]},"joined":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
        )
    );
}

// The corpora hold no product scope with a governing record under a held delete beside one a held create begins, among records of another type. What the set reads of a store and folds from it is held here, by the calls and through the door.
#[test]
fn the_set_follows_a_board_alive_in_what_is_drawn_or_in_what_is_stored_and_no_record_of_another_type()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();

    let rows = [
        r#"{"t":"board","id":"b_00000001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"seq":1,"rc":1000,"ru":1000}"#,
        r#"{"t":"board","id":"b_00000002","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","1000:0:r_aaaaaaaaaaaa"],"seq":2,"rc":1000,"ru":1000}"#,
        r#"{"t":"card","id":"cardAAAA0001","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"f":{"title":["Big task","1000:0:r_aaaaaaaaaaaa"]},"seq":3,"rc":1000,"ru":1000}"#,
    ];
    // A device is seeded only where its cursor's digest is the sum over the rows it holds.
    let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
    let row_set = RowSet::new(handle, ScopeRef::new("self/probe").unwrap(), 0);
    let mut tally = Tally::new(0);
    for row in rows {
        let row = Json::parse(row.as_bytes()).unwrap();
        let row = ConfirmedRow::new(row_set.clone(), replica.registry(), &row).unwrap();
        tally = tally.confirmed(None, Some(&row));
    }

    // What waits: the first board's delete, a third board's create and a second card.
    let held = [
        r#"{"t":"board","id":"b_00000001","born":"1000:0:r_aaaaaaaaaaaa","life":["dead","5001:0:r_aaaaaaaaaaaa"]}"#,
        r#"{"t":"board","id":"b_00000003","born":"5002:0:r_aaaaaaaaaaaa","life":["alive","5002:0:r_aaaaaaaaaaaa"]}"#,
        r#"{"t":"card","id":"cardAAAA0002","born":"5003:0:r_aaaaaaaaaaaa","life":["alive","5003:0:r_aaaaaaaaaaaa"]}"#,
    ];
    let held = held.iter().zip(1..).map(|(delta, order)| {
        format!(
            r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"A","scope":"self/probe","state":"held",
                "commitOrder":{order},"releaseAt":9000,"stamp":"500{order}:0:r_aaaaaaaaaaaa",
                "intent":{{"scope":"self/probe","gestureId":"g{order}","d":[{delta}]}}}}"#
        )
    });
    let held: Vec<String> = held.collect();

    let device = format!(
        r#"{{"active":"rp_00000000000000000000000000000001","replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"A","nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
            "confirmed":{{"self/probe":[{}]}},
            "cursors":{{"self/probe":{{"cursor":null,"digest":"{}","booted":true}}}},
            "outbox":[{}]}}]}}"#,
        rows.join(","),
        tally.digest(),
        held.join(",")
    );
    let device = Json::parse(device.as_bytes()).unwrap();

    let mut by_calls = MemoryHost::new(&replica);
    let mut through_the_door = DoorHost::new(&door);
    let hosts: [&mut dyn StepHost; 2] = [&mut by_calls, &mut through_the_door];

    // The first board is alive in what is stored alone, the third in what is drawn alone, and the second in neither.
    for host in hosts {
        host.request(&StepCall::seed_device(&device)).unwrap();

        assert_eq!(
            host.query(&StepCall::subscriptions()).unwrap().as_str(),
            concat!(
                r#"["self/probe","tree/b_00000001","self/overlay/b_00000001","#,
                r#""tree/b_00000003","self/overlay/b_00000003"]"#
            )
        );
    }
}

// Nothing of the corpora runs these two alone, so the door is held to the calls here: over every device, the set with nothing open, each scope the device names opened, and the set and the store after.
#[test]
fn over_every_corpus_device_the_door_opens_scopes_and_answers_the_subscription_set_as_the_calls_do()
{
    let mut devices = 0;
    let mut subscribed = 0;
    let mut gone = 0;
    let mut followed = [0, 0];
    let mut unopened: BTreeSet<(&str, String)> = BTreeSet::new();
    let mut unread: BTreeSet<(&str, String)> = BTreeSet::new();

    // Both hosts stop at a body that does not decode: the door tells its table, and the calls the error that names it.
    let stopped_at = |asked: HostError, answered: HostError, place: &str| match (asked, answered) {
        (HostError::Corrupt(error), HostError::DoorCorrupt { table }) => {
            assert_eq!(table, error.table().name(), "{place}");
            (error.table().name(), place.to_string())
        }
        (asked, answered) => {
            panic!("{place}: the calls stop at {asked:?} and the door at {answered:?}")
        }
    };

    let corpora = CorpusDevices::all();
    for corpus in &corpora {
        for device in corpus.devices() {
            let place = device.place();
            let mut by_calls = device.seeded(corpus.replica());
            let mut through_the_door = DoorHost::new(corpus.door());
            through_the_door.request(&StepCall::seed_device(device.device())).unwrap();
            devices += 1;

            // Every tree and overlay a replica of the device pulled, confirmed a row of, knows the end of, or queued a write or a projection for.
            let mut scopes: BTreeSet<&str> = BTreeSet::new();
            for (_, replica) in device.replicas() {
                for by_scope in ["cursors", "confirmed", "known"] {
                    let held = replica.get(by_scope).and_then(Json::as_object);
                    let held = held.into_iter().flat_map(|held| held.members());
                    scopes.extend(held.map(|(scope, _)| &**scope));
                }

                let queued = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
                for entry in queued {
                    let projections = entry.get("predictions").and_then(Json::as_array);
                    let writers = [entry].into_iter().chain(projections.unwrap_or_default());
                    let named = writers.filter_map(|writer| writer.get("scope"));
                    scopes.extend(named.filter_map(Json::as_str));
                }
            }
            let scopes = scopes.into_iter().filter_map(|scope| ScopeRef::new(scope).ok());
            let scopes: Vec<OpenScope> =
                scopes.filter_map(|scope| OpenScope::new(&scope)).collect();

            // The set is read before anything is open and after everything is.
            for (round, opens) in [&[][..], &scopes[..]].into_iter().enumerate() {
                for scope in opens {
                    match (
                        by_calls.request(&StepCall::subscribe(scope)),
                        through_the_door.request(&StepCall::subscribe(scope)),
                    ) {
                        (Ok(asked), Ok(answered)) => {
                            assert_eq!(answered, asked, "{place}");
                            subscribed += 1;
                            gone += usize::from(asked.as_str() == r#""gone""#);
                        }
                        (Err(asked), Err(answered)) => {
                            unopened.insert(stopped_at(asked, answered, place));
                        }
                        (asked, answered) => {
                            panic!("{place}: the calls answer {asked:?} and the door {answered:?}")
                        }
                    }
                }

                match (
                    by_calls.query(&StepCall::subscriptions()),
                    through_the_door.query(&StepCall::subscriptions()),
                ) {
                    (Ok(asked), Ok(answered)) => {
                        assert_eq!(answered, asked, "{place}");
                        let set = Json::parse(asked.as_str().as_bytes()).unwrap();
                        followed[round] += set.as_array().unwrap().len();
                    }
                    (Err(asked), Err(answered)) => {
                        unread.insert(stopped_at(asked, answered, place));
                    }
                    (asked, answered) => {
                        panic!("{place}: the calls answer {asked:?} and the door {answered:?}")
                    }
                }
            }

            // Both stores went the same way: what each subscribe forgot is forgotten in both.
            let after = through_the_door.query(&StepCall::device()).ok();
            assert_eq!(after, by_calls.query(&StepCall::device()).ok(), "{place}");
        }
    }

    // The devices each call stopped at, by the table of the body it could not read. A subscribe reads a replica's meta and what it knows of a scope; the set reads the governing type's rows and what is queued for them too, and no row or entry of another type: one of those that does not decode stops a view of its scope and not the set.
    let by_table = |stopped: &BTreeSet<(&str, String)>| {
        let tables = Table::ALL.into_iter().map(|table| {
            let places = stopped.iter().filter(|(found, _)| *found == table.name());
            (table.name(), places.count())
        });
        tables.filter(|(_, places)| *places > 0).collect::<Vec<(&str, usize)>>()
    };
    assert_eq!((devices, subscribed, gone), (1370, 661, 38));
    assert_eq!(followed, [3160, 3340]);
    assert_eq!(by_table(&unopened), [("ReplicaMeta", 2)]);
    assert_eq!(by_table(&unread), [("ReplicaMeta", 2)]);
}
