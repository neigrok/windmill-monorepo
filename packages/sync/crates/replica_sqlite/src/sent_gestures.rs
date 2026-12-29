use std::path::Path;

use sync_conformance::probe::load_probe_registry;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::call::{Call, Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::instance::presence::Presence;
use sync_replica::instance::sender::ServerAsk;
use sync_replica::model::device::Device;
use sync_replica::model::device_meta::ForkGuard;
use sync_replica::model::outbox_entry::EntryState;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica::store::key::Handle;

use crate::asked::{AskedRequest, SaidWord};
use crate::engine::Engine;
use crate::entropy::SystemEntropy;
use crate::file::StoreFile;

// What a phone does with its engine to send what a person made: the caller holds the network and a timer, and nothing else.

// A store John Doe signed in to, whose guard the caller keeps.
fn johns_store(path: &Path) -> StoreFile {
    let device = r#"{"active":"rp_00000000000000000000000000000001",
        "meta":{"forkGuard":"fg_00000000000000000000000000000001"},"replicas":[{
        "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}]}"#;
    let replica = Replica::new(load_probe_registry().unwrap());
    let device = Json::parse(device.as_bytes()).unwrap();
    let device = Device::decode(&device, replica.registry()).unwrap();
    let seed = Call::new(Request::SeedDevice(SeedDevice::new(device)));

    let file = StoreFile::new(path);
    let mut writer = file.open_writer().unwrap();
    let turn = writer.turn(&replica).unwrap();
    turn.decide(seed, &SystemEntropy, &mut Rounds::new("seedDevice")).unwrap();
    file
}

fn started(file: StoreFile) -> Engine {
    let replica = Replica::new(load_probe_registry().unwrap());
    let guard = ForkGuard::new("fg_00000000000000000000000000000001");
    let entropy = Box::new(SystemEntropy);
    Engine::new(file, replica, entropy, Presence::new(true), Some(guard)).unwrap().0
}

fn at(mono: u64) -> ClockReading {
    ClockReading::new(5000 + mono, mono, "first boot")
}

// A gesture of its own each time: the first makes the card and the others name it anew.
fn write(engine: &Engine, time: u64) {
    let registry = load_probe_registry().unwrap();
    let op = if time == 1 { "create" } else { "update" };
    let change =
        format!(r#"[{{"op":"{op}","t":"card","id":"card0001","f":{{"title":"Task {time}"}}}}]"#);
    let change = Json::parse(change.as_bytes()).unwrap();
    let opts = Json::parse(b"{}").unwrap();
    let scope = Json::String("self/probe".into());
    let gesture = Gesture::decode(&registry, Some(&scope), Some(&change), Some(&opts)).unwrap();

    let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
    let account = AccountId::new("John Doe").unwrap();
    let commit = AskedRequest::Commit {
        planned: Some(Binding::new(Handle::new(&replica), Some(account))),
        gesture: Box::new(gesture),
        moment: at(time),
    };
    engine.decide(commit).unwrap();
}

fn push(engine: &Engine, mono: u64) -> Option<Json> {
    let push = AskedRequest::Push {
        app_version: "1.0".into(),
        moment: at(mono),
    };
    let settled = engine.decide(push).unwrap();
    let answer = settled.decided().answer().unwrap().canonical();
    let answer = Json::parse(answer.as_str().as_bytes()).unwrap();
    Some(answer).filter(|answer| *answer != Json::Null)
}

fn carried(body: &Json) -> usize {
    body.get("intents").and_then(Json::as_array).unwrap().len()
}

fn hello(engine: &Engine, mono: u64) -> Option<ServerAsk> {
    let body = br#"{"as":"John Doe","epoch":"ep-1","minSchema":1,"registry":"probe","schema":1,"serverTime":5000}"#;
    let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
    let account = AccountId::new("John Doe").unwrap();
    let greeted = AskedRequest::Greeted {
        app_version: "1.0".into(),
        answer: ServerAnswer::new(200, body, at(mono), at(mono)),
        asked_under: Binding::new(Handle::new(&replica), Some(account)),
        live: false,
    };
    engine.decide(greeted).unwrap().decided().next().ask()
}

fn answered(first: u64, last: u64, mono: u64) -> AskedRequest {
    let results: Vec<String> =
        (first..=last).map(|n| format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#)).collect();
    let body = format!(
        r#"{{"as":"John Doe","epoch":"ep-1","lastN":{last},"results":[{}],"serverTime":5000}}"#,
        results.join(",")
    );
    AskedRequest::PushAnswered {
        app_version: "1.0".into(),
        answer: ServerAnswer::new(200, body.as_bytes(), at(mono), at(mono)),
        live: false,
        moment: at(mono),
    }
}

// How many entries stand in each state, read past the engine: ready, sent and acked.
fn standing(path: &Path) -> [usize; 3] {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut reader = StoreFile::new(path).open_reader().unwrap();
    let device = reader.read(&replica, &Query::Device(DeviceQuery::Stored)).unwrap();
    let device: Canonical = device.canonical();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let replica = &device.get("replicas").unwrap().as_array().unwrap()[0];
    let outbox = replica.get("outbox").and_then(Json::as_array).unwrap_or_default();
    [EntryState::Ready, EntryState::Sent, EntryState::Acked].map(|state| {
        let named = |entry: &&Json| entry.get("state").unwrap().as_str() == Some(state.name());
        outbox.iter().filter(named).count()
    })
}

// The person goes on making things while an answer is taken in: each turn takes a part of it, and a commit waits for one turn and no more.
#[test]
fn what_a_person_makes_is_sent_after_a_hello_and_its_answer_leaves_room_between_its_turns() {
    let folder = ScratchFolder::new("sent_gestures").unwrap();
    let path = folder.new_store();
    let engine = started(johns_store(&path));
    (1..=20).for_each(|time| write(&engine, time));

    assert_eq!(push(&engine, 100), None);
    let kicked = engine.hear(SaidWord::Kick(at(100))).unwrap();
    assert_eq!(kicked.ask(), Some(ServerAsk::Hello { at: 100 }));
    assert_eq!(hello(&engine, 110), Some(ServerAsk::Push { at: 110 }));
    let sent = push(&engine, 110).unwrap();
    assert_eq!((carried(&sent), standing(&path)), (20, [0, 20, 0]));

    let mut stood = Vec::new();
    for time in 21.. {
        let settled = engine.decide(answered(1, 20, 120)).unwrap();
        write(&engine, time);
        stood.push(standing(&path));
        if !settled.decided().next().again() {
            assert_eq!(
                settled.decided().next().ask(),
                Some(ServerAsk::Push { at: 120 })
            );
            break;
        }
    }
    assert_eq!(stood, [[1, 20, 0], [2, 4, 16], [3, 0, 20]]);
    assert_eq!(carried(&push(&engine, 130).unwrap()), 3);
}

// Nobody knows whether the server took a push whose answer was lost, so the same bytes go again: from the same process after a sleep, and from the next one after its hello.
#[test]
fn a_push_whose_answer_was_lost_goes_again_as_it_was() {
    let folder = ScratchFolder::new("lost_answers").unwrap();
    let path = folder.new_store();
    let engine = started(johns_store(&path));
    write(&engine, 1);
    hello(&engine, 10);
    let sent = push(&engine, 10);
    write(&engine, 2);

    let lost = SaidWord::Unanswered {
        moment: at(500),
        live: false,
    };
    let Some(ServerAsk::Push { at: slept }) = engine.hear(lost).unwrap().ask() else {
        panic!("a push that was lost is asked for again");
    };
    assert!((500..1500).contains(&slept), "{slept}");
    drop(engine);

    // The one made since goes with it: the server knows the first by its number.
    let next = started(StoreFile::new(&path));
    assert_eq!(push(&next, 600), None);
    hello(&next, 600);
    let again = push(&next, 600).unwrap();
    let first = |body: &Json| body.get("intents").unwrap().as_array().unwrap()[0].clone();
    assert_eq!(first(&again), first(&sent.unwrap()));
    assert_eq!((carried(&again), standing(&path)), (2, [0, 2, 0]));
}
