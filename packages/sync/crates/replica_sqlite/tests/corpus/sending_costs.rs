use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::starting_actor;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_replica::call::{Call, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::decisions::sender::push::Push;
use sync_replica::decisions::sender::push_response::PushResponse;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::instance::presence::Presence;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::Decided;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica::store::key::Handle;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::connections::Writer;
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::entropy::SystemEntropy;
use sync_replica_sqlite::file::StoreFile;
use sync_replica_sqlite::watch::Settled;

// What a phone's store is held for while it sends, turn by turn: the app writes on the same store between two of them.
struct Sending {
    replica: Replica,
    writer: Writer,
    instance: Instance,
}

impl Sending {
    // John Doe's phone with 5,000 cards the server confirmed and these entries in its queue.
    fn new(folder: &ScratchFolder, name: &str, entries: &[String]) -> Self {
        let replica = Replica::new(load_probe_registry().unwrap());
        let rows = (0..5000).map(|n| {
            format!(
                r#"{{"t":"card","id":"held{n:04}","born":"900:0:r_cccccccccccc","seq":{n},"life":["alive","900:0:r_cccccccccccc"],
                     "f":{{"title":["Small task","900:0:r_cccccccccccc"]}}}}"#
            )
        });
        let device = format!(
            r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
                 "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":{next_n},
                         "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
                 "confirmed":{{"self/probe":[{rows}]}},
                 "cursors":{{"self/probe":{{"cursor":"eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0","digest":"{digest}","booted":true}}}},
                 "outbox":[{entries}]}}]}}"#,
            next_n = 1 + entries.iter().filter(|entry| entry.contains(r#""state":"sent""#)).count(),
            rows = rows.collect::<Vec<String>>().join(","),
            entries = entries.join(","),
            digest = "0".repeat(64),
        );
        let device = Json::parse(device.as_bytes()).unwrap();
        let device = Device::decode(&device, replica.registry()).unwrap();

        let mut sending = Self {
            replica,
            writer: StoreFile::new(&folder.path().join(name)).open_writer().unwrap(),
            instance: Instance::new(starting_actor()),
        };
        sending.timed(Request::SeedDevice(SeedDevice::new(device)));
        sending
    }

    fn timed(&mut self, request: Request) -> (Decided, Duration) {
        let began = Instant::now();
        let turn = self.writer.turn(&self.replica).unwrap();
        let mut rounds = Rounds::new("sending");
        let decided = turn.decide(Call::new(request), &SystemEntropy, &mut rounds).unwrap();
        let held = began.elapsed();

        if let Some(instance) = decided.instance() {
            self.instance = instance.clone();
        }
        (decided, held)
    }

    fn push(&mut self) -> Duration {
        let now = ClockReading::new(5000, 1000, "first boot");
        let push = Push::new("1.0", self.instance.clone(), now);
        let (decided, held) = self.timed(Request::Push(Box::new(push)));
        assert!(decided.answer().is_some());
        held
    }

    // The turns an answer takes, each as long as it held the store.
    fn hear(&mut self, status: u16, body: &str) -> Vec<Duration> {
        let now = ClockReading::new(5000, 1000, "first boot");
        let mut turns = Vec::new();
        loop {
            let answer = ServerAnswer::new(status, body.as_bytes(), now.clone(), now.clone());
            let taking =
                PushResponse::new("1.0", answer, false, self.instance.clone(), now.clone());
            let (decided, held) = self.timed(Request::PushResponse(Box::new(taking)));
            turns.push(held);
            if !decided.next().again() {
                return turns;
            }
        }
    }
}

// One gesture on a card: its creation, or a later title of it.
fn entry(order: usize, state: &str, card: &str, is_born: bool) -> String {
    let n = match state {
        "sent" => format!(r#""n":{order},"digest":"{}","#, "0".repeat(64)),
        _ => String::new(),
    };
    let intent_n = match state {
        "sent" => format!(r#""n":{order},"#),
        _ => String::new(),
    };
    let life = match is_born {
        true => r#""life":["alive","1000:0:r_aaaaaaaaaaaa"],"#,
        false => "",
    };
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe","state":"{state}","commitOrder":{order},{n}
             "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"g{order}",{intent_n}
                       "d":[{{"t":"card","id":"{card}","born":"1000:0:r_aaaaaaaaaaaa",{life}
                             "f":{{"title":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
    )
}

fn cards(count: usize, state: &str) -> Vec<String> {
    (1..=count).map(|order| entry(order, state, &format!("card{order:04}"), true)).collect()
}

fn answer(results: &[String]) -> String {
    format!(
        r#"{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"lastN":{},"results":[{}]}}"#,
        results.len(),
        results.join(",")
    )
}

fn taken(count: usize) -> Vec<String> {
    (1..=count).map(|n| format!(r#"{{"n":{n},"s":"ok","seq":{}}}"#, 6000 + n)).collect()
}

fn say(what: &str, turns: &[Duration]) {
    let longest = turns.iter().max().unwrap();
    let whole: Duration = turns.iter().sum();
    eprintln!(
        "{what}: {} turns, {whole:?}, the longest {longest:?}",
        turns.len()
    );
}

// Run by hand in a release build, it says how long each turn of a sender held the store: a push over a long queue beside one over a short one, the answers that take all of it, and those that move the whole queue at once.
#[test]
#[ignore = "measures the turns of a push and of its answers over 6,000 unsent entries: run by hand"]
fn each_turn_of_a_push_and_of_its_answers_is_measured() {
    let folder = ScratchFolder::new("sending_costs").unwrap();
    let say = |what: &str, turns: &[Duration]| {
        let longest = turns.iter().max().unwrap();
        let whole: Duration = turns.iter().sum();
        eprintln!(
            "{what}: {} turns, {whole:?}, the longest {longest:?}",
            turns.len()
        );
    };

    for unsent in [128, 6000] {
        let name = format!("{unsent}_unsent");
        let mut sending = Sending::new(&folder, &name, &cards(unsent, "ready"));
        say(&format!("a push over {unsent}"), &[sending.push()]);
        say(&format!("the same again over {unsent}"), &[sending.push()]);
        let turns = sending.hear(200, &answer(&taken(64)));
        say(&format!("64 taken over {unsent}"), &turns);
    }

    let mut sending = Sending::new(&folder, "500_sent", &cards(500, "sent"));
    say("500 taken", &sending.hear(200, &answer(&taken(500))));

    // A phone that sent for long and pulled nothing yet holds each entry it was answered for.
    for acked in [500, 2000] {
        let entries: Vec<String> = cards(acked + 64, "sent")
            .iter()
            .zip(1..)
            .map(|(entry, order)| match order <= acked {
                true => entry.replace(
                    r#""state":"sent""#,
                    &format!(
                        r#""state":"acked","resultSeq":{},"resultEpoch":"ep-1""#,
                        6000 + order
                    ),
                ),
                false => entry.clone(),
            })
            .collect();
        let mut sending = Sending::new(&folder, &format!("{acked}_acked"), &entries);
        say(
            &format!("a push beside {acked} answered"),
            &[sending.push()],
        );
        let results = taken(acked + 64).split_off(acked);
        let body = answer(&results).replace(r#""lastN":64"#, &format!(r#""lastN":{}"#, acked + 64));
        say(
            &format!("64 taken beside {acked} answered"),
            &sending.hear(200, &body),
        );
    }

    let skewed = r#"{"n":1,"s":"refused","code":"clock-skew"}"#.to_string();
    let mut sending = Sending::new(&folder, "skewed", &cards(6000, "ready"));
    sending.push();
    say(
        "a clock that ran ahead",
        &sending.hear(200, &answer(&[skewed])),
    );

    let mut sending = Sending::new(&folder, "forked", &cards(6000, "ready"));
    sending.push();
    let forked = r#"{"as":"John Doe","epoch":"ep-1","error":"replica-forked","serverTime":5000}"#;
    say("a new id", &sending.hear(409, forked));

    let mut sending = Sending::new(&folder, "restored", &cards(6000, "ready"));
    sending.push();
    let restored = answer(&taken(64)).replace("ep-1", "ep-2");
    say("a new epoch", &sending.hear(200, &restored));

    let refused = r#"{"n":1,"s":"refused","code":"invalid"}"#.to_string();
    let titles = (1..=6000).map(|order| entry(order, "ready", "card0001", order == 1));
    let mut sending = Sending::new(&folder, "refused", &titles.collect::<Vec<String>>());
    sending.push();
    say(
        "a card refused with 5,999 titles of it",
        &sending.hear(200, &answer(&[refused])),
    );
}

// What a phone's host puts in the lane of a store: a request, and where its answer goes.
struct Queued {
    asked: AskedRequest,
    answer: mpsc::Sender<Settled>,
}

// Run by hand in a release build, it says how long a person's write takes at worst, its wait for the turn before it included, while an answer is taken in, and how long with no answer beside it. The lane takes requests in the order they were asked, as a phone's does.
#[test]
#[ignore = "measures how long a write waits beside an answer of 500 results: run by hand"]
fn a_write_asked_for_while_an_answer_is_taken_is_measured() {
    let folder = ScratchFolder::new("waiting_costs").unwrap();
    let registry = load_probe_registry().unwrap();
    let replica_id = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
    let account = AccountId::new("John Doe").unwrap();
    let now = ClockReading::new(5000, 1000, "first boot");
    let json = |text: &str| Json::parse(text.as_bytes()).unwrap();

    for sent in [64, 500] {
        let name = format!("{sent}_waiting");
        drop(Sending::new(&folder, &name, &cards(sent, "sent")));
        let replica = Replica::new(load_probe_registry().unwrap());
        let file = StoreFile::new(&folder.path().join(&name));
        let engine = Engine::new(
            file,
            replica,
            Box::new(SystemEntropy),
            Presence::new(true),
            None,
        );
        let (engine, _) = engine.unwrap();

        let (lane, queued) = mpsc::channel::<Queued>();
        let ask = |lane: &mpsc::Sender<Queued>, asked: AskedRequest| {
            let (answer, answered) = mpsc::channel();
            lane.send(Queued { asked, answer }).unwrap();
            answered.recv().unwrap()
        };
        let write = |lane: &mpsc::Sender<Queued>, order: usize| {
            let changes = format!(
                r#"[{{"op":"create","t":"lap","id":"lapz{order:04}","f":{{"runId":"runz0001","weight":10}}}}]"#
            );
            let gesture = Gesture::decode(
                &registry,
                Some(&json(r#""self/probe""#)),
                Some(&json(&changes)),
                Some(&json(&format!(r#"{{"gestureId":"write{order}"}}"#))),
            );
            let binding = Binding::new(Handle::new(&replica_id), Some(account.clone()));
            let commit = AskedRequest::Commit {
                planned: Some(binding),
                gesture: Box::new(gesture.unwrap()),
                moment: now.clone(),
            };
            let began = Instant::now();
            ask(lane, commit);
            began.elapsed()
        };

        let is_taken = AtomicBool::new(false);
        let (alone, beside) = thread::scope(|scope| {
            scope.spawn(|| {
                for queued in queued {
                    queued.answer.send(engine.decide(queued.asked).unwrap()).unwrap();
                }
            });
            let alone: Vec<Duration> = (0..50).map(|order| write(&lane, order)).collect();

            let writer = lane.clone();
            let write = &write;
            let is_taken = &is_taken;
            let writing = scope.spawn(move || {
                let mut waits = Vec::new();
                for order in 50.. {
                    if is_taken.load(Ordering::Relaxed) {
                        break;
                    }
                    waits.push(write(&writer, order));
                    thread::sleep(Duration::from_millis(1));
                }
                waits
            });

            let body = answer(&taken(sent));
            loop {
                let answered = AskedRequest::PushAnswered {
                    app_version: "1.0".into(),
                    answer: ServerAnswer::new(200, body.as_bytes(), now.clone(), now.clone()),
                    live: false,
                    moment: now.clone(),
                };
                if !ask(&lane, answered).decided().next().again() {
                    break;
                }
            }
            is_taken.store(true, Ordering::Relaxed);
            drop(lane);
            (alone, writing.join().unwrap())
        });

        say(&format!("writes alone, {sent} sent"), &alone);
        say(&format!("writes beside an answer of {sent}"), &beside);
    }
}
