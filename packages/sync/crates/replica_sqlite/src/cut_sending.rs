use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::tabled_hooks::TabledHooks;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::decisions::sender::push::Push;
use sync_replica::decisions::sender::push_response::PushResponse;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::hooks::questions::ProductHooks;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::outcome::Decided;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::sender::server_answer::ServerAnswer;

use crate::asked::AskedRequest;
use crate::connections::Writer;
use crate::entropy::Entropy;
use crate::file::StoreFile;
use crate::killing::{DoomedWrite, KilledWrites};

// What a person makes reaches the server though the phone dies anywhere: with a server that remembers what it took, forgets it when it is restored, and takes one replica for another device's.

// A server as the law has one, of plain gestures: it takes each number once and answers a number it holds as it did before.
#[derive(Clone, Debug, Default)]
struct PretendServer {
    // How often it was restored, each time to nothing.
    restored: u64,
    // The results it holds of each replica's numbers, from one up, each with the gesture that went under it.
    taken: BTreeMap<String, Vec<(String, String)>>,
    // What each gesture it took wrote, by its id. One that comes again under another replica's number writes the same records at the same stamps, which changes nothing.
    written: BTreeMap<String, Json>,
    // The gestures whose first push it took for another device's.
    forked: Vec<String>,
}

impl PretendServer {
    // The status and the body it answers a push with.
    fn answer(&mut self, push: &Json) -> (u16, String) {
        let intents = push.get("intents").unwrap().as_array().unwrap();
        let named = |intent: &Json| intent.get("gestureId").unwrap().as_str().unwrap().to_string();
        let numbered = |intent: &Json| intent.get("n").unwrap().as_number().unwrap().safe_count();
        let first_n = numbered(&intents[0]).unwrap();
        let carries = |gesture: &str| intents.iter().any(|intent| named(intent) == gesture);

        // It is restored as the fourth gesture first comes, and as the fifth does after its replica was told to take another id.
        if carries("g4") && self.restored == 0 {
            self.restored = 1;
            self.taken.clear();
            self.written.clear();
        }
        for gesture in ["g3", "g5"] {
            if carries(gesture) && !self.forked.contains(&gesture.to_string()) {
                self.forked.push(gesture.to_string());
                return (409, self.conflict("replica-forked"));
            }
        }
        if carries("g5") && self.restored == 1 {
            self.restored = 2;
            self.taken.clear();
            self.written.clear();
        }

        let replica = push.get("replica").unwrap().as_str().unwrap().to_string();
        let held = self.taken.entry(replica).or_default();
        if first_n > held.len() as u64 + 1 {
            return (409, self.conflict("gap"));
        }
        let mut results = Vec::new();
        for intent in intents {
            let n = numbered(intent).unwrap();
            let place = usize::try_from(n).unwrap() - 1;
            if place == held.len() {
                held.push((named(intent), Self::result(n, intent)));

                let members = intent.as_object().unwrap().members().iter();
                let written = members.filter(|(name, _)| &**name != "n").cloned();
                let written = Json::Object(Object::new(written.collect()));
                let before = self.written.insert(named(intent), written.clone());
                assert!(
                    before.is_none_or(|before| before == written),
                    "it came again changed"
                );
            }
            assert_eq!(held[place].0, named(intent), "a number names one gesture");
            results.push(held[place].1.clone());
        }

        let last_n = held.len();
        let results = results.join(",");
        let body = format!(
            r#"{{"as":"John Doe","epoch":"ep-{}","lastN":{last_n},"results":[{results}],"serverTime":5000}}"#,
            self.restored
        );
        (200, body)
    }

    fn conflict(&self, error: &str) -> String {
        format!(
            r#"{{"as":"John Doe","epoch":"ep-{}","error":"{error}","serverTime":5000}}"#,
            self.restored
        )
    }

    // It refuses the title without a card, and knows the run John starts by the id another device gave it.
    fn result(n: u64, intent: &Json) -> String {
        if intent.get("gestureId").unwrap().as_str() == Some("g2") {
            return format!(r#"{{"code":"invalid","n":{n},"s":"refused"}}"#);
        }
        let run = intent.get("cmd").and_then(|cmd| cmd.get("args")).and_then(|args| args.get("id"));
        let write = match run.and_then(Json::as_str) {
            Some("run00009") => {
                r#"[{"born":"1300:0:srv","from":"run00009","id":"run00001","t":"run"}]"#
            }
            Some(_) => "[]",
            None => return format!(r#"{{"n":{n},"s":"ok","seq":{n}}}"#),
        };
        format!(r#"{{"n":{n},"s":"ok","seq":{n},"write":{write}}}"#)
    }

    // Each gesture it holds.
    fn holds(&self) -> BTreeSet<String> {
        let taken = self.taken.values().flatten();
        let ok = taken.filter(|(_, result)| result.contains(r#""s":"ok""#));
        ok.map(|(gesture, _)| gesture.clone()).collect()
    }
}

// Bytes that are the same in each process that begins alike, so the ids one minted are those of the run its server was watched in.
struct CountedBytes {
    process: u8,
    next: AtomicU8,
}

impl Entropy for CountedBytes {
    fn draw(&self, count: usize) -> Option<Vec<u8>> {
        let next = self.next.fetch_add(1, Ordering::Relaxed);
        Some([self.process, next].into_iter().cycle().take(count).collect())
    }
}

// John Doe's phone, a process of it over the store, and the server it reaches. A process that begins knows of the store and of nothing else.
struct Phone {
    replica: Replica,
    products: TabledHooks,
    writer: Writer,
    entropy: CountedBytes,
    instance: Instance,
    server: PretendServer,
    made: usize,
}

impl Phone {
    fn new(store: &Path, process: u8, server: PretendServer, made: usize) -> Self {
        let tables = r#"{"renameDeviceKeys":[{"product":"probe","type":"run","key":"picture:{from}","to":"picture:{to}"}]}"#;
        let products = TabledHooks::new(&Json::parse(tables.as_bytes()).unwrap()).unwrap();
        let replica = Replica::new(load_probe_registry().unwrap());
        let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();

        Self {
            replica: replica.with_hooks(products.hooks()).unwrap(),
            products,
            writer: StoreFile::new(store).open_writer().unwrap(),
            entropy: CountedBytes {
                process,
                next: AtomicU8::new(0),
            },
            instance: Instance::new(actor),
            server,
            made,
        }
    }

    // The store as John left it: a card, a title of a card the server does not know, and a run with its picture, none of them sent.
    fn seed(&mut self) {
        let written = |order: u64, id: &str, title: &str, born: &str| {
            format!(
                r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"ready","commitOrder":{order},
                     "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                     "intent":{{"scope":"self/probe","gestureId":"g{order}",
                               "d":[{{"t":"card","id":"{id}",{born}"f":{{"title":["{title}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
            )
        };
        let born = r#""born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],"#;
        let device = format!(
            r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
                 "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                         "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":"ep-0","ackThrough":0,"authPaused":false}},
                 "outbox":[{first},{second},
                           {{"localId":"g0/0","gestureId":"g0","scope":"self/probe","state":"ready","commitOrder":3,
                             "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
                             "intent":{{"scope":"self/probe","gestureId":"g0",
                                       "cmd":{{"name":"probe.start","args":{{"id":"run00009","startedAt":1000,"join":true}}}}}},
                             "predict":[{{"t":"run","id":"run00009",{born}"f":{{}}}}]}}],
                 "device":{{"probe":{{"picture:run00009":"First photo"}}}}}}]}}"#,
            first = written(1, "card0001", "First task", born),
            second = written(2, "card0002", "Lost task", ""),
        );
        let device = Json::parse(device.as_bytes()).unwrap();
        let device = Device::decode(&device, self.replica.registry()).unwrap();
        self.decide(Request::SeedDevice(SeedDevice::new(device)));
    }

    fn decide(&mut self, request: Request) -> Decided {
        let turn = self.writer.turn(&self.replica).unwrap().with_products(&self.products);
        let mut rounds = Rounds::new("sending");
        let decided = turn.decide(Call::new(request), &self.entropy, &mut rounds).unwrap();
        if let Some(instance) = decided.instance() {
            self.instance = instance.clone();
        }
        decided
    }

    // One round: the push of what is there to send with the turns its answer takes, or what John makes next. It answers whether there was either. Each turn is told of, with the server as it was before it heard of that turn and as it is by then.
    fn go_on(&mut self, stood: &mut Vec<Stood>) -> bool {
        let now = ClockReading::new(5000, 1000, "first boot");
        let push = Push::new("1.0", self.instance.clone(), now.clone());
        let decided = self.decide(Request::Push(Box::new(push)));
        let body = decided.answer().unwrap().canonical();
        let body = Json::parse(body.as_str().as_bytes()).unwrap();
        let unheard = self.server.clone();
        if body == Json::Null {
            stood.push(Stood::new(unheard, self));
            return self.make_next(stood);
        }

        let (status, answer) = self.server.answer(&body);
        stood.push(Stood::new(unheard, self));
        loop {
            let answer = ServerAnswer::new(status, answer.as_bytes(), now.clone(), now.clone());
            let taking =
                PushResponse::new("1.0", answer, false, self.instance.clone(), now.clone());
            let decided = self.decide(Request::PushResponse(Box::new(taking)));
            stood.push(Stood::new(self.server.clone(), self));
            if !decided.next().again() {
                return true;
            }
        }
    }

    // What John makes next, each once all before it was answered: a lap of his run.
    fn make_next(&mut self, stood: &mut Vec<Stood>) -> bool {
        let later = [("g3", "lap00003"), ("g4", "lap00004"), ("g5", "lap00005")];
        let Some((gesture, lap)) = later.get(self.made) else {
            return false;
        };
        let json = |text: &str| Json::parse(text.as_bytes()).unwrap();
        let changes = format!(
            r#"[{{"op":"create","t":"lap","id":"{lap}","f":{{"runId":"run00001","weight":10}}}}]"#
        );
        let gesture = Gesture::decode(
            self.replica.registry(),
            Some(&json(r#""self/probe""#)),
            Some(&json(&changes)),
            Some(&json(&format!(r#"{{"gestureId":"{gesture}"}}"#))),
        );
        let planned = self.writer.turn(&self.replica).unwrap().read(&BindingQuery).unwrap();
        let commit = AskedRequest::Commit {
            planned,
            gesture: Box::new(gesture.unwrap()),
            moment: ClockReading::new(5000, 1000, "first boot"),
        };
        self.decide(commit.request(self.instance.clone()));
        self.made += 1;
        stood.push(Stood::new(self.server.clone(), self));
        true
    }
}

// Where a turn left things: what John had made by then, and the server as it is if the push that turn made never reached it, and if it did.
struct Stood {
    unheard: PretendServer,
    heard: PretendServer,
    made: usize,
}

impl Stood {
    fn new(unheard: PretendServer, phone: &Phone) -> Self {
        Self {
            unheard,
            heard: phone.server.clone(),
            made: phone.made,
        }
    }
}

// Every gesture that waits in a store with its state, every notice with its code, the pictures, and the gestures the server holds.
fn ended(store: &Path, server: &PretendServer) -> String {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut reader = StoreFile::new(store).open_reader().unwrap();
    let device = reader.read(&replica, &Query::Device(DeviceQuery::Stored)).unwrap().canonical();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let johns = &device.get("replicas").unwrap().as_array().unwrap()[0];

    let listed = |member: &str, names: [&str; 2]| {
        let listed = johns.get(member).and_then(Json::as_array).unwrap_or_default().iter();
        let said = listed.map(|item| names.map(|name| item.get(name).unwrap().as_str().unwrap()));
        let mut said: Vec<String> = said.map(|said| said.join(" ")).collect();
        said.sort();
        said.join(", ")
    };
    format!(
        "queued: {}; notices: {}; pictures: {}; server: {}",
        listed("outbox", ["gestureId", "state"]),
        listed("notices", ["id", "code"]),
        Canonical::new(johns.get("device").unwrap()).as_str(),
        Vec::from_iter(server.holds()).join(" ")
    )
}

#[test]
#[ignore = "it stops while it sends until it is killed: the test below runs it, in processes of its own"]
fn a_phone_that_waits_to_be_killed_while_it_sends() {
    let doomed = DoomedWrite::new();
    let mut phone = Phone::new(doomed.store(), 0, PretendServer::default(), 0);

    doomed.count(phone.writer.connection());
    while phone.go_on(&mut Vec::new()) {}
    DoomedWrite::wait();
}

// The phone dies as each turn is about to commit and once it has, with the push it had made heard by the server and with it lost. The next process knows the store alone, and the end is the same each time: the server holds everything John made, and the one thing it refused is told of.
#[test]
fn a_phone_that_died_anywhere_while_it_sent_brings_everything_to_the_server() {
    let folder = ScratchFolder::new("cut_sending").unwrap();
    let seeded = folder.new_store();
    Phone::new(&seeded, 0, PretendServer::default(), 0).seed();

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut phone = Phone::new(&whole, 0, PretendServer::default(), 0);
    let mut stood = vec![Stood::new(PretendServer::default(), &phone)];
    let statements = KilledWrites::watch_statements(phone.writer.connection());
    while phone.go_on(&mut stood) {}
    let server = phone.server.clone();
    drop(phone);
    assert_eq!(stood.len(), 35);
    let end = ended(&whole, &server);
    assert_eq!(
        end,
        r#"queued: g0 acked, g1 acked, g3 acked, g4 acked, g5 acked; notices: notice:g2/0 invalid; pictures: {"probe":{"picture:run00001":"First photo"}}; server: g0 g1 g3 g4 g5"#
    );

    let waiting = "cut_sending::a_phone_that_waits_to_be_killed_while_it_sends";
    let killed = KilledWrites::around_commits(statements, waiting, &seeded, &folder);
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        let stood = &stood[killed.commits(killed_at)];

        for server in [&stood.unheard, &stood.heard] {
            // What a killed process committed last is in the log beside its file.
            let left = folder.new_store();
            fs::copy(store, &left).unwrap();
            fs::copy(
                store.with_extension("db-wal"),
                left.with_extension("db-wal"),
            )
            .unwrap();

            let mut next = Phone::new(&left, 1, server.clone(), stood.made);
            while next.go_on(&mut Vec::new()) {}
            let server = next.server.clone();
            drop(next);
            assert_eq!(ended(&left, &server), end, "killed at {killed_at}");
        }
    }
}
