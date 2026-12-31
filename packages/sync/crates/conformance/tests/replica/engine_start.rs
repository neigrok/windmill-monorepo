use std::fs;
use std::slice;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts};
use sync_conformance::replica::door_host::{DoorCall, DoorHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_conformance::replica::memory_store::MemoryStore;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::given::Given;
use sync_replica::instance::actor::EngineActor;
use sync_replica::model::device_meta::{DeviceMeta, ForkGuard};
use sync_replica::model::replica_meta::ReplicaMeta;
use sync_replica::replica::Replica;
use sync_replica::store::entity::Stored;
use sync_replica::store::key::Table;

// What the corpus pins of an engine start no test here repeats: the holds of a store whose guard stands, a copy that differs, and a store's first guard. These hold what no claimed vector reaches: a store that holds nothing, a copy that is missing, a second replica, a store with no replica or none that writes, a store keyed for another registry, what a start asks of its host, and a start that was cut.

// Jane Roe's replica of the probe, who signed out, beside John Doe's, which writes and stands second, under the store's first guard. Every member of the store's record and of a replica's is set, whichever host writes it, but for a sign-in left incomplete, which stands beside no bound replica. Each replica holds an answered entry, a sent one and a held one, each an orphan with a deadline, and the first two with a result.
fn two_replicas() -> Json {
    let device = br#"{"active":"rp_000000000000000000000000000000b2",
        "meta":{"forkGuard":"fg_000000000000000000000000000000f1",
                "signOut":{"holder":"first tab","phase":"flush","deadline":10000},
                "upgradeStop":{"appVersion":"1.0","schema":6},
                "cleanupOwed":{"account":"Jane Roe","token":"first sweep"},
                "session":{"id":"first session","account":"John Doe","pushedReplica":"rp_000000000000000000000000000000b2","state":"held"},
                "formerReplicas":["rp_000000000000000000000000000000e1"],
                "storeCleared":{"account":"Jane Roe"}},
        "replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a1","state":"dormant","account":"Jane Roe","nextN":4,
                "hlc":{"ms":2000,"counter":2},"hlcHigh":"2000:2:r_aaaaaaaaaaaa","admittedHigh":"1500:0:srv",
                "serverOffsetMs":100,"offsetSamples":[{"offset":100,"rtt":20}],
                "clockReading":{"wall":2500,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":2,"authPaused":true,"pushRetryAt":9000},
        "outbox":[{"localId":"g_old_answered/0","gestureId":"g_old_answered","lineage":"Jane Roe","scope":"self/probe","state":"acked",
                   "commitOrder":1,"releaseAt":2100,"stamp":"2001:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":2,
                   "digest":"2222222222222222222222222222222222222222222222222222222222222222",
                   "resultSeq":20,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_old_answered","n":2,
                             "d":[{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Old task","2001:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_old_pushed/0","gestureId":"g_old_pushed","lineage":"Jane Roe","scope":"self/probe","state":"sent",
                   "commitOrder":2,"releaseAt":2200,"stamp":"2002:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":3,
                   "digest":"3333333333333333333333333333333333333333333333333333333333333333",
                   "resultSeq":21,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_old_pushed","n":3,
                             "d":[{"t":"card","id":"card0002","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Older task","2002:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_old_waiting/0","gestureId":"g_old_waiting","lineage":"Jane Roe","scope":"self/probe","state":"held",
                   "commitOrder":3,"releaseAt":9000,"stamp":"2003:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_old_waiting",
                             "d":[{"t":"card","id":"card0003","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Oldest task","2003:0:r_aaaaaaaaaaaa"]}}]}}]},{
        "meta":{"replica":"rp_000000000000000000000000000000b2","state":"bound","account":"John Doe","nextN":8,
                "hlc":{"ms":4000,"counter":2},"hlcHigh":"4000:2:r_aaaaaaaaaaaa","admittedHigh":"3500:0:srv",
                "serverOffsetMs":200,"offsetSamples":[{"offset":200,"rtt":20}],
                "clockReading":{"wall":4500,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":6,"authPaused":true,"pushRetryAt":8000},
        "outbox":[{"localId":"g_answered/0","gestureId":"g_answered","lineage":"John Doe","scope":"self/probe","state":"acked",
                   "commitOrder":4,"releaseAt":4100,"stamp":"4001:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":6,
                   "digest":"6666666666666666666666666666666666666666666666666666666666666666",
                   "resultSeq":40,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_answered","n":6,
                             "d":[{"t":"card","id":"card0004","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Small task","4001:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_pushed/0","gestureId":"g_pushed","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":5,"releaseAt":4200,"stamp":"4002:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":7,
                   "digest":"7777777777777777777777777777777777777777777777777777777777777777",
                   "resultSeq":41,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_pushed","n":7,
                             "d":[{"t":"card","id":"card0005","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","4002:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_waiting/0","gestureId":"g_waiting","lineage":"John Doe","scope":"self/probe","state":"held",
                   "commitOrder":6,"releaseAt":12000,"stamp":"4003:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_waiting",
                             "d":[{"t":"card","id":"card0006","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Bigger task","4003:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    Json::parse(device).unwrap()
}

// An actor a host minted for an engine.
fn minted_actor(actor: &str) -> EngineActor {
    EngineActor::new(Actor::new(actor).unwrap()).unwrap()
}

#[test]
fn a_first_start_makes_nobodys_replica_which_writes_at_once_and_the_next_start_takes_only_an_actor()
{
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let step = |step: &str| Json::parse(step.as_bytes()).unwrap();
    let lacks = |kinds: &[&str]| HostError::LacksIds {
        call: "engineStart",
        kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
    };

    let first_replica = ReplicaId::new("rp_000000000000000000000000000000c1").unwrap();
    let first_actor = minted_actor("r_cccccccccccc");
    let next_actor = minted_actor("r_dddddddddddd");
    let guard = ForkGuard::new("fg_000000000000000000000000000000f1");

    for hosts in [&replica as &dyn StepHosts, &door] {
        let mut host = hosts.open();

        // A phone's first launch: the store holds nothing and the host's copy of the guard is missing. The start names all it lacks of its host's minting at once.
        let first_launch = step(r#"{"op":"engineStart","backupGuard":null}"#);
        let lacked = host.request(&StepCall::engine_start(&first_launch, &[], &[], &[]));
        let started = host.request(&StepCall::engine_start(
            &first_launch,
            slice::from_ref(&first_replica),
            &[first_actor],
            slice::from_ref(&guard),
        ));
        let launched = host.query(&StepCall::device()).unwrap();

        assert_eq!(lacked, Err(lacks(&["actor", "replica", "forkGuard"])));
        assert_eq!(
            started.unwrap().as_str(),
            r#"{"actor":"r_cccccccccccc","reidentified":false}"#
        );
        assert_eq!(
            launched.as_str(),
            concat!(
                r#"{"active":"rp_000000000000000000000000000000c1","meta":{"forkGuard":"fg_000000000000000000000000000000f1"},"#,
                r#""replicas":[{"meta":{"ackThrough":0,"admittedHigh":"0:0:","authPaused":false,"hlc":{"counter":0,"ms":0},"#,
                r#""hlcHigh":"0:0:","nextN":1,"offsetSamples":[],"replica":"rp_000000000000000000000000000000c1","#,
                r#""serverEpoch":null,"serverOffsetMs":0,"state":"anon"}}]}"#
            )
        );

        // The replica writes at once, under the actor the start gave its tab.
        let binding = host.query(&StepCall::binding()).unwrap();
        let binding = Json::parse(binding.as_str().as_bytes()).unwrap();
        let big_task = step(
            r#"{"op":"commit","scope":"self/probe","opts":{"hold":true},
                "changes":[{"op":"create","t":"card","id":"card0001","f":{"title":"Big task"}}]}"#,
        );
        let moment = ClockReading::new(5000, 1000, "first boot");
        let minted = [GestureId::new("g_first")];
        let committed = host.request(&StepCall::commit(
            &big_task,
            &binding,
            first_actor,
            moment,
            &minted,
            &[],
        ));
        let written = host.query(&StepCall::device()).unwrap();

        assert_eq!(
            committed.unwrap().as_str(),
            r#"{"localIds":["g_first/0"],"retired":[],"stamp":"5000:0:r_cccccccccccc"}"#
        );

        // The next process finds the store's guard in its copy: nothing is re-identified, and the start takes an actor and nothing else. The hold the first process left is released, and nothing else of the store changes.
        let next_launch =
            step(r#"{"op":"engineStart","backupGuard":"fg_000000000000000000000000000000f1"}"#);
        let lacked_again = host.request(&StepCall::engine_start(&next_launch, &[], &[], &[]));
        let started_again = host.request(&StepCall::engine_start(
            &next_launch,
            &[],
            &[next_actor],
            &[],
        ));
        let reopened = host.query(&StepCall::device()).unwrap();

        assert_eq!(lacked_again, Err(lacks(&["actor"])));
        assert_eq!(
            started_again.unwrap().as_str(),
            r#"{"actor":"r_dddddddddddd","reidentified":false}"#
        );
        assert_eq!(
            reopened.as_str(),
            written.as_str().replace(r#""state":"held""#, r#""state":"ready""#)
        );
        assert_eq!(host.events(), []);

        // The start names the entry whose hold it ended, as every decision names the entries of the active replica it moves; the commit named it before.
        let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
        assert_eq!(
            told,
            [
                concat!(
                    r#"{"ended":[],"entries":["g_first/0"],"notices":[],"rows":[],"#,
                    r#""scopes":[{"records":[{"id":"card0001","t":"card"}],"scope":"self/probe"}]}"#,
                ),
                r#"{"ended":[],"entries":["g_first/0"],"notices":[],"rows":[],"scopes":[]}"#,
            ]
        );
    }
}

#[test]
fn a_store_that_differs_from_its_hosts_copy_changes_in_its_guard_its_ids_its_numbers_and_what_was_held_or_sent()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let new_ids = [
        "rp_000000000000000000000000000000c1",
        "rp_000000000000000000000000000000c2",
    ]
    .map(|id| ReplicaId::new(id).unwrap());
    let actor = minted_actor("r_cccccccccccc");
    let new_guard = ForkGuard::new("fg_000000000000000000000000000000f2");

    // Each replica is numbered from one again with nothing acknowledged, the signed-out one too. What was sent goes again without its number, its digest and its result, and every hold is released. All else stands as it stood: the entries that were answered, each deadline and orphan mark, the clocks, the epoch, the pause and its retry, and all the store's record says beside its guard.
    let reidentified = br#"{"active":"rp_000000000000000000000000000000c2",
        "meta":{"forkGuard":"fg_000000000000000000000000000000f2",
                "signOut":{"holder":"first tab","phase":"flush","deadline":10000},
                "upgradeStop":{"appVersion":"1.0","schema":6},
                "cleanupOwed":{"account":"Jane Roe","token":"first sweep"},
                "session":{"id":"first session","account":"John Doe","pushedReplica":"rp_000000000000000000000000000000b2","state":"held"},
                "formerReplicas":["rp_000000000000000000000000000000e1","rp_000000000000000000000000000000a1",
                                  "rp_000000000000000000000000000000b2"],
                "storeCleared":{"account":"Jane Roe"}},
        "replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000c1","state":"dormant","account":"Jane Roe","nextN":1,
                "hlc":{"ms":2000,"counter":2},"hlcHigh":"2000:2:r_aaaaaaaaaaaa","admittedHigh":"1500:0:srv",
                "serverOffsetMs":100,"offsetSamples":[{"offset":100,"rtt":20}],
                "clockReading":{"wall":2500,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":0,"authPaused":true,"pushRetryAt":9000},
        "outbox":[{"localId":"g_old_answered/0","gestureId":"g_old_answered","lineage":"Jane Roe","scope":"self/probe","state":"acked",
                   "commitOrder":1,"releaseAt":2100,"stamp":"2001:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":2,
                   "digest":"2222222222222222222222222222222222222222222222222222222222222222",
                   "resultSeq":20,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_old_answered","n":2,
                             "d":[{"t":"card","id":"card0001","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Old task","2001:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_old_pushed/0","gestureId":"g_old_pushed","lineage":"Jane Roe","scope":"self/probe","state":"ready",
                   "commitOrder":2,"releaseAt":2200,"stamp":"2002:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_old_pushed",
                             "d":[{"t":"card","id":"card0002","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Older task","2002:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_old_waiting/0","gestureId":"g_old_waiting","lineage":"Jane Roe","scope":"self/probe","state":"ready",
                   "commitOrder":3,"releaseAt":9000,"stamp":"2003:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_old_waiting",
                             "d":[{"t":"card","id":"card0003","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Oldest task","2003:0:r_aaaaaaaaaaaa"]}}]}}]},{
        "meta":{"replica":"rp_000000000000000000000000000000c2","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":4000,"counter":2},"hlcHigh":"4000:2:r_aaaaaaaaaaaa","admittedHigh":"3500:0:srv",
                "serverOffsetMs":200,"offsetSamples":[{"offset":200,"rtt":20}],
                "clockReading":{"wall":4500,"mono":1000,"boot":"first boot"},
                "serverEpoch":"ep-1","ackThrough":0,"authPaused":true,"pushRetryAt":8000},
        "outbox":[{"localId":"g_answered/0","gestureId":"g_answered","lineage":"John Doe","scope":"self/probe","state":"acked",
                   "commitOrder":4,"releaseAt":4100,"stamp":"4001:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0","n":6,
                   "digest":"6666666666666666666666666666666666666666666666666666666666666666",
                   "resultSeq":40,"resultEpoch":"ep-1",
                   "intent":{"scope":"self/probe","gestureId":"g_answered","n":6,
                             "d":[{"t":"card","id":"card0004","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Small task","4001:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_pushed/0","gestureId":"g_pushed","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":5,"releaseAt":4200,"stamp":"4002:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_pushed",
                             "d":[{"t":"card","id":"card0005","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Big task","4002:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_waiting/0","gestureId":"g_waiting","lineage":"John Doe","scope":"self/probe","state":"ready",
                   "commitOrder":6,"releaseAt":12000,"stamp":"4003:0:r_aaaaaaaaaaaa","orphanOf":"g_gone/0",
                   "intent":{"scope":"self/probe","gestureId":"g_waiting",
                             "d":[{"t":"card","id":"card0006","born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Bigger task","4003:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    let reidentified = Canonical::new(&Json::parse(reidentified).unwrap());

    for hosts in [&replica as &dyn StepHosts, &door] {
        let mut host = hosts.open();
        host.request(&StepCall::seed_device(&two_replicas())).unwrap();
        let seeded = host.query(&StepCall::device()).unwrap();

        // A restore: the store came back with its guard, and the copy outside the backup did not.
        let restored = Json::parse(br#"{"op":"engineStart","backupGuard":null}"#).unwrap();
        let lacked = host.request(&StepCall::engine_start(&restored, &[], &[], &[]));
        let started = host.request(&StepCall::engine_start(
            &restored,
            &new_ids,
            &[actor],
            slice::from_ref(&new_guard),
        ));
        let after = host.query(&StepCall::device()).unwrap();

        assert_eq!(seeded, Canonical::new(&two_replicas()));
        assert_eq!(
            lacked,
            Err(HostError::LacksIds {
                call: "engineStart",
                kinds: ["actor", "replica", "replica", "forkGuard"].map(String::from).to_vec(),
            })
        );
        assert_eq!(
            started.unwrap().as_str(),
            r#"{"actor":"r_cccccccccccc","reidentified":true}"#
        );
        assert_eq!(after.as_str(), reidentified.as_str());

        // Whoever observes the engine hears of the replica that writes, and of no other.
        let events: Vec<&str> = host.events().iter().map(Canonical::as_str).collect();
        assert_eq!(
            events,
            [
                r#"{"event":"activeReplicaChanged","previous":"rp_000000000000000000000000000000b2","replica":"rp_000000000000000000000000000000c2"}"#
            ]
        );

        // The start names what it moved in the replica that writes: the entry whose hold ended and the one that goes again, and nothing of the replica that is signed out.
        let told: Vec<&str> = host.changes().iter().map(Canonical::as_str).collect();
        assert_eq!(
            told,
            [
                r#"{"ended":[],"entries":["g_waiting/0","g_pushed/0"],"notices":[],"rows":[],"scopes":[]}"#
            ]
        );
    }
}

// No whole decision leaves either store. One holds a signed-out replica and none that writes. The other holds a guard and no replica: a first launch that was cut between its two writes.
#[test]
fn a_start_makes_a_first_replica_in_a_store_that_holds_none_and_none_beside_one_that_is_signed_out()
{
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let signed_out = br#"{"active":null,"meta":{"forkGuard":"fg_000000000000000000000000000000f1"},"replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a1","state":"dormant","account":"Jane Roe","nextN":2,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":"ep-1","ackThrough":1,"authPaused":false}}]}"#;
    let signed_out = Json::parse(signed_out).unwrap();
    let cut =
        br#"{"active":null,"meta":{"forkGuard":"fg_000000000000000000000000000000f1"},"replicas":[]}"#;
    let cut = Json::parse(cut).unwrap();
    let actor = minted_actor("r_cccccccccccc");

    for hosts in [&replica as &dyn StepHosts, &door] {
        let mut host = hosts.open();
        host.request(&StepCall::seed_device(&signed_out)).unwrap();
        let seeded = host.query(&StepCall::device()).unwrap();

        let next_launch = Json::parse(
            br#"{"op":"engineStart","backupGuard":"fg_000000000000000000000000000000f1"}"#,
        );
        let started = host.request(&StepCall::engine_start(
            &next_launch.unwrap(),
            &[],
            &[actor],
            &[],
        ));
        let after = host.query(&StepCall::device()).unwrap();

        assert_eq!(
            started.unwrap().as_str(),
            r#"{"actor":"r_cccccccccccc","reidentified":false}"#
        );
        assert_eq!(after, seeded);

        let mut host = hosts.open();
        host.request(&StepCall::seed_device(&cut)).unwrap();

        let first_replica = ReplicaId::new("rp_000000000000000000000000000000c1").unwrap();
        let guard = ForkGuard::new("fg_000000000000000000000000000000f2");
        let again = Json::parse(br#"{"op":"engineStart","backupGuard":null}"#).unwrap();
        let lacked = host.request(&StepCall::engine_start(&again, &[], &[], &[]));
        let finished = host.request(&StepCall::engine_start(
            &again,
            &[first_replica],
            &[actor],
            &[guard],
        ));
        let launched = host.query(&StepCall::device()).unwrap();

        // It asks for the replica's id, and answers that the store forked, though it held no replica to re-identify.
        assert_eq!(
            lacked,
            Err(HostError::LacksIds {
                call: "engineStart",
                kinds: ["actor", "replica", "forkGuard"].map(String::from).to_vec(),
            })
        );
        assert_eq!(
            finished.unwrap().as_str(),
            r#"{"actor":"r_cccccccccccc","reidentified":true}"#
        );
        assert_eq!(
            launched.as_str(),
            concat!(
                r#"{"active":"rp_000000000000000000000000000000c1","meta":{"forkGuard":"fg_000000000000000000000000000000f2"},"#,
                r#""replicas":[{"meta":{"ackThrough":0,"admittedHigh":"0:0:","authPaused":false,"hlc":{"counter":0,"ms":0},"#,
                r#""hlcHigh":"0:0:","nextN":1,"offsetSamples":[],"replica":"rp_000000000000000000000000000000c1","#,
                r#""serverEpoch":null,"serverOffsetMs":0,"state":"anon"}}]}"#
            )
        );
        assert_eq!(host.events(), []);
    }
}

// The corpus's vector of it waits for the sign-in that leaves one. The start reads it from the store's record alone.
#[test]
fn a_start_answers_the_sign_in_a_process_left_incomplete_for_its_host_to_resume() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let signing_in = br#"{"active":"rp_000000000000000000000000000000a0",
        "meta":{"pendingSignIn":{"account":"John Doe"}},"replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a0","state":"anon","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}}]}"#;
    let signing_in = Json::parse(signing_in).unwrap();
    let tab = Json::parse(br#"{"op":"engineStart"}"#).unwrap();

    for hosts in [&replica as &dyn StepHosts, &door] {
        let mut host = hosts.open();
        host.request(&StepCall::seed_device(&signing_in)).unwrap();
        let seeded = host.query(&StepCall::device()).unwrap();

        let actor = minted_actor("r_cccccccccccc");
        let started = host.request(&StepCall::engine_start(&tab, &[], &[actor], &[]));
        let after = host.query(&StepCall::device()).unwrap();

        assert_eq!(
            started.unwrap().as_str(),
            r#"{"actor":"r_cccccccccccc","pendingSignIn":{"account":"John Doe"},"reidentified":false}"#
        );
        assert_eq!(after, seeded);
    }
}

// What a start asks of its host beside its writes, which the corpus's answer does not hold: the instance it makes, and the guard to keep a copy of.
#[test]
fn a_start_makes_an_instance_that_says_who_is_present_and_names_the_guard_to_keep_only_where_the_store_took_one()
 {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut host = MemoryHost::new(&replica);
    let start = |args: &str, actor: &str, replica_id: &str, guards: &[&str]| {
        let args = Json::parse(args.as_bytes()).unwrap();
        let replica_ids = vec![ReplicaId::new(replica_id).unwrap()];
        let guards = guards.iter().map(|guard| ForkGuard::new(guard)).collect();
        let given = Given::new(None, None, None, None).with_minted(
            Some(replica_ids),
            Some(vec![minted_actor(actor)]),
            Some(guards),
        );
        Call::new(Request::decode(replica.registry(), "engineStart", &args, given).unwrap())
    };

    // A job the system started with nobody before it, in a store that holds nothing, whose host found no copy of the guard.
    let alone = start(
        r#"{"present":false,"backupGuard":null}"#,
        "r_cccccccccccc",
        "rp_000000000000000000000000000000c1",
        &["fg_000000000000000000000000000000f1"],
    );
    let launched = host.decide(&alone).unwrap();
    let launched_device = host.query(&StepCall::device()).unwrap();

    assert_eq!(
        launched.instance().unwrap().canonical().as_str(),
        r#"{"actor":"r_cccccccccccc","open":{"held":[],"peers":[]},"presence":{"present":false},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
    );
    assert_eq!(
        launched.next().keep_guard(),
        Some(&ForkGuard::new("fg_000000000000000000000000000000f1"))
    );

    // The next process has the copy. A guard and a replica id its host minted all the same are not the store's, and the host is told to keep no guard: a copy of it would make the start after this one take the store for a restored one.
    let present = start(
        r#"{"present":true,"backupGuard":"fg_000000000000000000000000000000f1"}"#,
        "r_dddddddddddd",
        "rp_000000000000000000000000000000c2",
        &["fg_000000000000000000000000000000f2"],
    );
    let reopened = host.decide(&present).unwrap();
    let device = host.query(&StepCall::device()).unwrap();

    assert_eq!(
        reopened.instance().unwrap().canonical().as_str(),
        r#"{"actor":"r_dddddddddddd","open":{"held":[],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
    );
    assert_eq!(reopened.next().keep_guard(), None);
    assert_eq!(device, launched_device);

    // A browser keeps no copy, and its store takes no guard: the one its host minted is not kept either. The store's record holds the registry its keys were made for, which no canonical device names.
    let mut browser = MemoryHost::new(&replica);
    let tab = start(
        r#"{"present":true}"#,
        "r_cccccccccccc",
        "rp_000000000000000000000000000000c1",
        &["fg_000000000000000000000000000000f1"],
    );
    let opened = browser.decide(&tab).unwrap();
    let records: Vec<String> = browser
        .store()
        .bodies()
        .iter()
        .filter(|body| body.key().table() == Table::DeviceMeta)
        .map(|body| String::from_utf8(body.bytes().to_vec()).unwrap())
        .collect();

    assert_eq!(opened.next().keep_guard(), None);
    assert_eq!(records, [r#"{"keyForm":2,"keyedFor":6}"#]);
}

// A start keys what another registry keyed, so it leaves the store its own registry's mark, beside the guard its host knows it by, and on a store that was restored too. No canonical device names the mark, and a seed marks a store for the registry it is seeded under: a store of another holds its records as a test puts them there.
#[test]
fn a_start_leaves_a_store_the_mark_of_its_own_registry_whichever_keyed_it_before() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let guarded = Json::parse(br#"{"forkGuard":"fg_000000000000000000000000000000f1"}"#).unwrap();
    let older = DeviceMeta::new(&guarded).unwrap().with_keyed_for(5);
    let nobodys =
        ReplicaMeta::first(ReplicaId::new("rp_000000000000000000000000000000a0").unwrap());
    let records = [older.stored(), nobodys.stored()].concat();
    let marks = |host: &MemoryHost| {
        let bodies = host.store().bodies().into_iter();
        let marks = bodies.filter(|body| body.key().table() == Table::DeviceMeta);
        let marks = marks.map(|body| String::from_utf8(body.bytes().to_vec()).unwrap());
        marks.collect::<Vec<String>>()
    };

    // The next process finds the store's guard in its copy, and a restore does not.
    let mut host = MemoryHost::reopened(&replica, MemoryStore::holding(records.clone()));
    let next_launch =
        br#"{"op":"engineStart","backupGuard":"fg_000000000000000000000000000000f1"}"#;
    let next_launch = Json::parse(next_launch).unwrap();
    let actor = minted_actor("r_cccccccccccc");
    host.request(&StepCall::engine_start(&next_launch, &[], &[actor], &[])).unwrap();
    let kept = marks(&host);

    let mut host = MemoryHost::reopened(&replica, MemoryStore::holding(records));
    let restored = Json::parse(br#"{"op":"engineStart","backupGuard":null}"#).unwrap();
    let new_id = ReplicaId::new("rp_000000000000000000000000000000c1").unwrap();
    let new_guard = ForkGuard::new("fg_000000000000000000000000000000f2");
    host.request(&StepCall::engine_start(
        &restored,
        &[new_id],
        &[actor],
        &[new_guard],
    ))
    .unwrap();
    let reidentified = marks(&host);

    assert_eq!(
        kept,
        [r#"{"forkGuard":"fg_000000000000000000000000000000f1","keyForm":2,"keyedFor":6}"#]
    );
    assert_eq!(
        reidentified,
        [r#"{"forkGuard":"fg_000000000000000000000000000000f2","keyForm":2,"keyedFor":6}"#]
    );
}

// A store applies a decision's writes whole or not at all. Should a start ever stop between two of them, the next one finishes it, and the device is the one two whole starts leave: a start that was cut costs what a process killed before its host saved the guard costs, and no more. Each start is handed ids and a guard of its own, as a host mints them.
#[test]
fn a_start_cut_after_any_of_its_writes_ends_in_the_device_two_whole_starts_leave_over_the_calls() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let start = |new_ids: [&str; 2], new_guard: &str| {
        let args = Json::parse(br#"{"present":true,"backupGuard":null}"#).unwrap();
        let given = Given::new(None, None, None, None).with_minted(
            Some(new_ids.iter().map(|id| ReplicaId::new(id).unwrap()).collect()),
            Some(vec![minted_actor("r_cccccccccccc")]),
            Some(vec![ForkGuard::new(new_guard)]),
        );
        Call::new(Request::decode(replica.registry(), "engineStart", &args, given).unwrap())
    };
    let first_start = start(
        [
            "rp_000000000000000000000000000000c1",
            "rp_000000000000000000000000000000c2",
        ],
        "fg_000000000000000000000000000000f2",
    );
    let next_start = start(
        [
            "rp_000000000000000000000000000000d1",
            "rp_000000000000000000000000000000d2",
        ],
        "fg_000000000000000000000000000000f3",
    );

    // A store that holds nothing, a restored store of two replicas, and the same two replicas in a store that holds no guard yet.

    // The device keeps no session here, so the store writes down no id it lets go: a cut transaction would leave that list short.
    let session = r#""session":{"account":"John Doe","id":"first session","pushedReplica":"rp_000000000000000000000000000000b2","state":"held"},"#;
    let restored = Canonical::new(&two_replicas()).as_str().replace(session, "");
    let restored = Json::parse(restored.as_bytes()).unwrap();
    let unguarded = ObjectBuilder::new()
        .json("active", restored.get("active").unwrap().clone())
        .json("replicas", restored.get("replicas").unwrap().clone())
        .object();

    let mut writes_of_each = Vec::new();
    let mut only_the_names_differ = Vec::new();
    let mut stored_alike = Vec::new();
    let mut told_of_each = Vec::new();
    for seeded in [None, Some(restored), Some(unguarded)] {
        let mut whole = MemoryHost::new(&replica);
        if let Some(device) = &seeded {
            whole.request(&StepCall::seed_device(device)).unwrap();
        }
        let before = whole.store().clone();

        let decided = whole.decide(&first_start).unwrap();
        let once = whole.query(&StepCall::device()).unwrap();
        whole.decide(&next_start).unwrap();
        let twice = whole.query(&StepCall::device()).unwrap();

        let mut alike = Vec::new();
        let mut told = Vec::new();
        for kept in 1..=decided.writes().len() {
            let mut cut = before.clone();
            cut.apply(&decided.writes()[..kept]);
            let mut again = MemoryHost::reopened(&replica, cut);
            again.decide(&next_start).unwrap();
            let finished = again.query(&StepCall::device()).unwrap();

            assert_eq!(finished, twice, "cut after {kept} writes");
            alike.push(again.store().records() == whole.store().records());
            told.push(again.events().len());
        }

        let renamed =
            once.as_str().replace("00c1", "00d1").replace("00c2", "00d2").replace("00f2", "00f3");
        writes_of_each.push(decided.writes().len());
        only_the_names_differ.push(renamed == twice.as_str());
        stored_alike.push(alike);
        told_of_each.push(told);
    }

    // A first launch writes the store's record and its replica. The restore writes the record, the two holds, both replicas' records and the two entries that were sent. A store's first guard is written with the two holds.
    assert_eq!(writes_of_each, [2, 7, 3]);

    // A second start changes the replicas' ids and the guard once more and nothing else, but where the first gave the store its first guard: its host saved no copy, so the second takes the store for a restored one.
    assert_eq!(only_the_names_differ, [true, true, false]);

    // The store holds the same records too, but for a first launch cut before its replica was written: the next start makes that replica itself, under a handle of its own.
    assert_eq!(
        stored_alike,
        [vec![false, true], vec![true; 7], vec![true; 3]]
    );

    // The active replica takes another id at every such start, so whoever observes the engine is told each time, but where no replica was active before.
    assert_eq!(told_of_each, [vec![0, 1], vec![1; 7], vec![1; 3]]);
}

#[test]
fn a_start_cut_after_any_of_its_writes_ends_in_the_device_two_whole_starts_leave_through_the_door()
{
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let start = |new_ids: [&str; 2], new_guard: &str| {
        let args = Json::parse(br#"{"present":true,"backupGuard":null}"#).unwrap();
        DoorCall::request("engineStart", args)
            .with_replica_ids(&new_ids.map(|id| ReplicaId::new(id).unwrap()))
            .with_actors(&[minted_actor("r_cccccccccccc")])
            .with_fork_guards(&[ForkGuard::new(new_guard)])
    };
    let first_start = || {
        start(
            [
                "rp_000000000000000000000000000000c1",
                "rp_000000000000000000000000000000c2",
            ],
            "fg_000000000000000000000000000000f2",
        )
    };
    let next_start = || {
        start(
            [
                "rp_000000000000000000000000000000d1",
                "rp_000000000000000000000000000000d2",
            ],
            "fg_000000000000000000000000000000f3",
        )
    };

    // The device keeps no session here, so the store writes down no id it lets go: a cut transaction would leave that list short.
    let session = r#""session":{"account":"John Doe","id":"first session","pushedReplica":"rp_000000000000000000000000000000b2","state":"held"},"#;
    let restored = Canonical::new(&two_replicas()).as_str().replace(session, "");
    let restored = Json::parse(restored.as_bytes()).unwrap();
    let unguarded = ObjectBuilder::new()
        .json("active", restored.get("active").unwrap().clone())
        .json("replicas", restored.get("replicas").unwrap().clone())
        .object();

    let mut writes_of_each = Vec::new();
    let mut only_the_names_differ = Vec::new();
    let mut stored_alike = Vec::new();
    for seeded in [None, Some(restored), Some(unguarded)] {
        let mut whole = DoorHost::new(&door);
        if let Some(device) = &seeded {
            whole.request(&StepCall::seed_device(device)).unwrap();
        }
        let before = whole.store().clone();

        let writes = whole.decide(first_start()).unwrap().writes().unwrap();
        let once = whole.query(&StepCall::device()).unwrap();
        whole.decide(next_start()).unwrap();
        let twice = whole.query(&StepCall::device()).unwrap();

        let mut alike = Vec::new();
        for kept in 1..=writes.len() {
            let mut cut = before.clone();
            cut.apply(writes[..kept].to_vec());
            let mut again = DoorHost::reopened(&door, cut);
            again.decide(next_start()).unwrap();
            let finished = again.query(&StepCall::device()).unwrap();

            assert_eq!(finished, twice, "cut after {kept} writes");
            alike.push(again.store().records() == whole.store().records());
        }

        let renamed =
            once.as_str().replace("00c1", "00d1").replace("00c2", "00d2").replace("00f2", "00f3");
        writes_of_each.push(writes.len());
        only_the_names_differ.push(renamed == twice.as_str());
        stored_alike.push(alike);
    }

    assert_eq!(writes_of_each, [2, 7, 3]);
    assert_eq!(only_the_names_differ, [true, true, false]);
    assert_eq!(
        stored_alike,
        [vec![false, true], vec![true; 7], vec![true; 3]]
    );
}
