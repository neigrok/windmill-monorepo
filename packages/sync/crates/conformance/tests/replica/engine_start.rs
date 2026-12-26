use std::fs;
use std::slice;

use sync_conformance::errors::HostError;
use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
use sync_conformance::replica::client_steps::{StepCall, StepHost, StepHosts};
use sync_conformance::replica::door_host::{DoorCall, DoorHost};
use sync_conformance::replica::memory_host::MemoryHost;
use sync_core::id::{GestureId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::door::Door;
use sync_replica::given::Given;
use sync_replica::instance::actor::EngineActor;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::replica::Replica;
use sync_replica::store::key::Table;

// What the corpus pins of an engine start no test here repeats: the holds of a store whose guard stands, a copy that differs, and a store's first guard. These hold what no claimed vector reaches: a store that holds nothing, a copy that is missing, a second replica, what a start asks of its host, and a start that was cut.

// John Doe's replica of the probe beside Jane Roe's, who signed out, under the store's first guard. Each acknowledged one push. John's holds a title the server was sent as his second push and a rename still held; Jane's holds a card still held.
fn two_replicas() -> Json {
    let device = br#"{"active":"rp_000000000000000000000000000000a2",
        "meta":{"forkGuard":"fg_000000000000000000000000000000f1"},"replicas":[{
        "meta":{"replica":"rp_000000000000000000000000000000a2","state":"bound","account":"John Doe","nextN":3,
                "hlc":{"ms":3002,"counter":0},"hlcHigh":"3002:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":1,"authPaused":false},
        "outbox":[{"localId":"g_sent/0","gestureId":"g_sent","lineage":"John Doe","scope":"self/probe","state":"sent",
                   "commitOrder":1,"releaseAt":0,"stamp":"3000:0:r_aaaaaaaaaaaa","n":2,
                   "digest":"f78f862c5df6ec76e9328e10234217637fb76293a1ad610b85bbbc69e30bdddf",
                   "intent":{"scope":"self/probe","gestureId":"g_sent","n":2,
                             "d":[{"t":"card","id":"card0001","born":"3000:0:r_aaaaaaaaaaaa",
                                   "life":["alive","3000:0:r_aaaaaaaaaaaa"],
                                   "f":{"title":["Big task","3000:0:r_aaaaaaaaaaaa"]}}]}},
                  {"localId":"g_held/0","gestureId":"g_held","lineage":"John Doe","scope":"self/probe","state":"held",
                   "commitOrder":2,"releaseAt":12000,"stamp":"3002:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_held",
                             "d":[{"t":"card","id":"card0001","born":"3000:0:r_aaaaaaaaaaaa",
                                   "f":{"title":["Small task","3002:0:r_aaaaaaaaaaaa"]}}]}}]},{
        "meta":{"replica":"rp_000000000000000000000000000000b1","state":"dormant","account":"Jane Roe","nextN":2,
                "hlc":{"ms":2000,"counter":0},"hlcHigh":"2000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:",
                "serverOffsetMs":0,"offsetSamples":[],"serverEpoch":null,"ackThrough":1,"authPaused":false},
        "outbox":[{"localId":"g_kept/0","gestureId":"g_kept","lineage":"Jane Roe","scope":"self/probe","state":"held",
                   "commitOrder":1,"releaseAt":9000,"stamp":"2000:0:r_aaaaaaaaaaaa",
                   "intent":{"scope":"self/probe","gestureId":"g_kept",
                             "d":[{"t":"card","id":"card0002","born":"2000:0:r_aaaaaaaaaaaa",
                                   "life":["alive","2000:0:r_aaaaaaaaaaaa"],
                                   "f":{"title":["Old task","2000:0:r_aaaaaaaaaaaa"]}}]}}]}]}"#;
    Json::parse(device).unwrap()
}

// An actor a host minted for an engine.
fn minted_actor(actor: &str) -> EngineActor {
    EngineActor::new(Actor::new(actor).unwrap()).unwrap()
}

// A device as a host reads it back: each replica's id, state and numbering, and each entry's standing.
fn standings(device: &Canonical) -> Vec<String> {
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let text = |value: &Json, member: &str| {
        value.get(member).map(|said| Canonical::new(said).into_string().replace('"', ""))
    };
    let replicas = device.get("replicas").and_then(Json::as_array).unwrap().iter();

    let standing = replicas.map(|replica| {
        let meta = replica.get("meta").unwrap();
        let entries = replica.get("outbox").and_then(Json::as_array).unwrap().iter().map(|entry| {
            let numbered = text(entry, "n").map(|n| format!(" as {n}")).unwrap_or_default();
            let state = text(entry, "state").unwrap();
            let held_until = text(entry, "releaseAt").unwrap();
            format!(
                "{} {state}{numbered} until {held_until}",
                text(entry, "localId").unwrap()
            )
        });

        format!(
            "{} {} next {} acknowledged {}: {}",
            text(meta, "replica").unwrap(),
            text(meta, "state").unwrap(),
            text(meta, "nextN").unwrap(),
            text(meta, "ackThrough").unwrap(),
            entries.collect::<Vec<String>>().join(", ")
        )
    });
    standing.collect()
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
    }
}

#[test]
fn a_store_that_differs_from_its_hosts_copy_gives_every_replica_a_new_id_and_tells_of_the_active_one()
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
        let reidentified = host.query(&StepCall::device()).unwrap();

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

        // Each replica is numbered from one again with nothing acknowledged, what was sent goes again without its number, and every hold is released with its deadline, the signed-out replica's too.
        assert_eq!(
            standings(&seeded),
            [
                "rp_000000000000000000000000000000a2 bound next 3 acknowledged 1: g_sent/0 sent as 2 until 0, g_held/0 held until 12000",
                "rp_000000000000000000000000000000b1 dormant next 2 acknowledged 1: g_kept/0 held until 9000",
            ]
        );
        assert_eq!(
            standings(&reidentified),
            [
                "rp_000000000000000000000000000000c1 bound next 1 acknowledged 0: g_sent/0 ready until 0, g_held/0 ready until 12000",
                "rp_000000000000000000000000000000c2 dormant next 1 acknowledged 0: g_kept/0 ready until 9000",
            ]
        );
        assert!(reidentified.as_str().contains(
            r#""active":"rp_000000000000000000000000000000c1","meta":{"forkGuard":"fg_000000000000000000000000000000f2"}"#
        ));

        // Whoever observes the engine hears of the replica that writes, and of no other.
        let events: Vec<&str> = host.events().iter().map(Canonical::as_str).collect();
        assert_eq!(
            events,
            [
                r#"{"event":"activeReplicaChanged","previous":"rp_000000000000000000000000000000a2","replica":"rp_000000000000000000000000000000c1"}"#
            ]
        );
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
        r#"{"actor":"r_cccccccccccc","open":{"held":[],"peers":[]},"presence":{"present":false}}"#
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
        r#"{"actor":"r_dddddddddddd","open":{"held":[],"peers":[]},"presence":{"present":true}}"#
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
    assert_eq!(records, [r#"{"keyedFor":6}"#]);
}

// A store applies a decision's writes whole or not at all. Should a start ever stop between two of them, the start made again finishes it, and the store ends where the whole start made twice ends: a start that was cut costs what a process killed before its host saved the guard costs, and no more.
#[test]
fn a_start_cut_after_any_of_its_writes_ends_where_the_whole_start_made_twice_ends_over_the_calls() {
    let replica = Replica::new(load_probe_registry().unwrap());
    let start = || {
        let args = Json::parse(br#"{"present":true,"backupGuard":null}"#).unwrap();
        let new_ids = [
            "rp_000000000000000000000000000000c1",
            "rp_000000000000000000000000000000c2",
        ];
        let given = Given::new(None, None, None, None).with_minted(
            Some(new_ids.iter().map(|id| ReplicaId::new(id).unwrap()).collect()),
            Some(vec![minted_actor("r_cccccccccccc")]),
            Some(vec![ForkGuard::new("fg_000000000000000000000000000000f2")]),
        );
        Call::new(Request::decode(replica.registry(), "engineStart", &args, given).unwrap())
    };

    // A store that holds nothing, a restored store of two replicas, and the same two replicas in a store that holds no guard yet.
    let restored = two_replicas();
    let unguarded = ObjectBuilder::new()
        .json("active", restored.get("active").unwrap().clone())
        .json("replicas", restored.get("replicas").unwrap().clone())
        .object();

    let mut writes_of_each = Vec::new();
    let mut told_of_each = Vec::new();
    let mut twice_is_once = Vec::new();
    for seeded in [None, Some(restored), Some(unguarded)] {
        let mut whole = MemoryHost::new(&replica);
        if let Some(device) = &seeded {
            whole.request(&StepCall::seed_device(device)).unwrap();
        }
        let before = whole.store().clone();

        let decided = whole.decide(&start()).unwrap();
        let once = whole.store().clone();
        whole.decide(&start()).unwrap();
        let twice = whole.store().clone();

        let mut told = Vec::new();
        for kept in 1..=decided.writes().len() {
            let mut cut = before.clone();
            cut.apply(&decided.writes()[..kept]);
            let mut again = MemoryHost::reopened(&replica, cut);
            again.decide(&start()).unwrap();

            assert_eq!(
                again.store().records(),
                twice.records(),
                "cut after {kept} writes"
            );
            told.push(again.events().len());
        }
        writes_of_each.push(decided.writes().len());
        told_of_each.push(told);
        twice_is_once.push(twice.records() == once.records());
    }

    // A first launch writes the store's record and its replica. The restore writes the record, the two holds, both replicas' records and the entry that was sent. A store's first guard is written with the two holds.
    assert_eq!(writes_of_each, [2, 6, 3]);

    // A start made twice leaves what it left once, but for the one that gave a store its first guard: its host saved no copy, so the second takes the store for a restored one.
    assert_eq!(twice_is_once, [true, true, false]);

    // Whoever observes the engine is told where the start finds the active replica under its old id, and not again by one that finds its record already written.
    assert_eq!(
        told_of_each,
        [vec![0, 0], vec![1, 1, 1, 0, 0, 0], vec![1, 1, 1]]
    );
}

#[test]
fn a_start_cut_after_any_of_its_writes_ends_where_the_whole_start_made_twice_ends_through_the_door()
{
    let door = Door::new(&fs::read(PROBE_REGISTRY).unwrap()).unwrap();
    let new_ids = [
        "rp_000000000000000000000000000000c1",
        "rp_000000000000000000000000000000c2",
    ]
    .map(|id| ReplicaId::new(id).unwrap());
    let start = || {
        let args = Json::parse(br#"{"present":true,"backupGuard":null}"#).unwrap();
        DoorCall::request("engineStart", args)
            .with_replica_ids(&new_ids)
            .with_actors(&[minted_actor("r_cccccccccccc")])
            .with_fork_guards(&[ForkGuard::new("fg_000000000000000000000000000000f2")])
    };

    let restored = two_replicas();
    let unguarded = ObjectBuilder::new()
        .json("active", restored.get("active").unwrap().clone())
        .json("replicas", restored.get("replicas").unwrap().clone())
        .object();

    let mut writes_of_each = Vec::new();
    let mut twice_is_once = Vec::new();
    for seeded in [None, Some(restored), Some(unguarded)] {
        let mut whole = DoorHost::new(&door);
        if let Some(device) = &seeded {
            whole.request(&StepCall::seed_device(device)).unwrap();
        }
        let before = whole.store().clone();

        let writes = whole.decide(start()).unwrap().writes().unwrap();
        let once = whole.store().clone();
        whole.decide(start()).unwrap();
        let twice = whole.store().clone();

        for kept in 1..=writes.len() {
            let mut cut = before.clone();
            cut.apply(writes[..kept].to_vec());
            let mut again = DoorHost::reopened(&door, cut);
            again.decide(start()).unwrap();

            assert_eq!(
                again.store().records(),
                twice.records(),
                "cut after {kept} writes"
            );
        }
        writes_of_each.push(writes.len());
        twice_is_once.push(twice.records() == once.records());
    }

    assert_eq!(writes_of_each, [2, 6, 3]);
    assert_eq!(twice_is_once, [true, true, false]);
}
