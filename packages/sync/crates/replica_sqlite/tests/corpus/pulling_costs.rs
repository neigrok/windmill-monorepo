use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sync_conformance::probe::load_probe_registry;
use sync_conformance::replica::client_steps::starting_actor;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::cursor::Cursor;
use sync_core::digest::Digest;
use sync_core::id::{AccountId, ReplicaId};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_replica::call::{Call, Heard, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::puller::forget::Forget;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::decisions::puller::pull_response::PullResponse;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::heard::puller::PullerWord;
use sync_replica::instance::presence::Presence;
use sync_replica::instance::value::Instance;
use sync_replica::model::device::Device;
use sync_replica::model::replica_meta::Binding;
use sync_replica::model::unread_scopes::UnreadScopes;
use sync_replica::outcome::Decided;
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica::store::key::Handle;
use sync_replica_sqlite::asked::{AskedRequest, SaidWord};
use sync_replica_sqlite::connections::Writer;
use sync_replica_sqlite::engine::Engine;
use sync_replica_sqlite::entropy::SystemEntropy;
use sync_replica_sqlite::file::StoreFile;
use sync_replica_sqlite::watch::Settled;

// What a phone's store is held for while it pulls, turn by turn: the app writes on the same store between two of them.

fn json(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

fn now() -> ClockReading {
    ClockReading::new(5000, 1000, "first boot")
}

fn cards(count: u64, title: &str, seq: u64) -> Vec<String> {
    let card = |n: u64| {
        format!(
            r#"{{"t":"card","id":"held{n:05}","born":"900:0:r_cccccccccccc","seq":{},"life":["alive","900:0:r_cccccccccccc"],
                 "f":{{"title":["{title} {n}","{}:0:r_cccccccccccc"]}},"rc":900,"ru":900}}"#,
            seq + n,
            seq + n
        )
    };
    (0..count).map(card).collect()
}

fn boards(count: u64) -> Vec<String> {
    let board = |n: u64| {
        format!(
            r#"{{"t":"board","id":"b_{n:08x}","born":"900:0:r_cccccccccccc","seq":1,"life":["alive","900:0:r_cccccccccccc"],"rc":900,"ru":900}}"#
        )
    };
    (0..count).map(board).collect()
}

fn digest(rows: &[String]) -> Digest {
    let registry = load_probe_registry().unwrap();
    let hashes = rows.iter().map(|row| {
        let row = Row::decode_paged(&registry, &json(row)).unwrap();
        row.page_form().hash()
    });
    hashes.fold(Digest::ZERO, |digest, hash| digest.apply(None, hash))
}

fn cursor(seq: u64) -> String {
    Cursor::live("ep-1", Seq::new(seq).unwrap(), None).encode()
}

// One entry on a card of its own: still to be sent, or taken by the server at a seq.
fn entry(order: u64, taken_at: Option<u64>) -> String {
    let state = match taken_at {
        Some(seq) => format!(r#""state":"acked","resultEpoch":"ep-1","resultSeq":{seq}"#),
        None => r#""state":"ready""#.to_string(),
    };
    format!(
        r#"{{"localId":"g{order}/0","gestureId":"g{order}","scope":"self/probe",{state},"commitOrder":{order},
             "lineage":"John Doe","releaseAt":0,"stamp":"1000:0:r_aaaaaaaaaaaa",
             "intent":{{"scope":"self/probe","gestureId":"g{order}",
                       "d":[{{"t":"card","id":"card{order:05}","born":"1000:0:r_aaaaaaaaaaaa","life":["alive","1000:0:r_aaaaaaaaaaaa"],
                             "f":{{"title":["Task {order}","1000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
    )
}

// John Doe's store with these rows of the product, read up to a seq or never whole, and these entries.
fn seed(
    folder: &ScratchFolder,
    name: &str,
    rows: &[String],
    read_to: Option<u64>,
    entries: &[String],
) {
    let replica = Replica::new(load_probe_registry().unwrap());
    let cursor = read_to.map_or("null".to_string(), |seq| format!(r#""{}""#, cursor(seq)));
    let device = format!(
        r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
             "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":1,
                     "hlc":{{"ms":1000,"counter":0}},"hlcHigh":"1000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                     "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},
             "confirmed":{{"self/probe":[{}]}},
             "cursors":{{"self/probe":{{"cursor":{cursor},"digest":"{}","booted":true}}}},
             "outbox":[{}]}}]}}"#,
        rows.join(","),
        digest(rows),
        entries.join(",")
    );
    let device = Device::decode(&json(&device), replica.registry()).unwrap();

    let mut writer = StoreFile::new(&folder.path().join(name)).open_writer().unwrap();
    let turn = writer.turn(&replica).unwrap();
    let seed = Call::new(Request::SeedDevice(SeedDevice::new(device)));
    turn.decide(seed, &SystemEntropy, &mut Rounds::new("seeding")).unwrap();
}

// The answer that brings the product to its head: its next rows, over which the scope holds these.
fn answer(rows: &[String], seq: u64, held: &[String]) -> Vec<u8> {
    format!(
        r#"{{"as":"John Doe","epoch":"ep-1","serverTime":5000,"pages":[
             {{"scope":"self/probe","kind":"rows","rows":[{}],"cursor":"{}","more":false,"seq":{seq},"digest":"{}"}}]}}"#,
        rows.join(","),
        cursor(seq),
        digest(held)
    )
    .into_bytes()
}

struct Pulling {
    replica: Replica,
    writer: Writer,
    instance: Instance,
}

impl Pulling {
    fn new(folder: &ScratchFolder, name: &str) -> Self {
        let replica = Replica::new(load_probe_registry().unwrap());
        let woken = Heard::Puller(PullerWord::Wake { moment: now() });
        let woken = replica.prepare(&woken, Instance::new(starting_actor()));

        Self {
            instance: woken.instance().clone(),
            replica,
            writer: StoreFile::new(&folder.path().join(name)).open_writer().unwrap(),
        }
    }

    fn timed(&mut self, request: Request) -> (Decided, Duration) {
        let began = Instant::now();
        let turn = self.writer.turn(&self.replica).unwrap();
        let mut rounds = Rounds::new("pulling");
        let decided = turn.decide(Call::new(request), &SystemEntropy, &mut rounds).unwrap();
        let held = began.elapsed();

        if let Some(instance) = decided.instance() {
            self.instance = instance.clone();
        }
        (decided, held)
    }

    fn pull(&mut self) -> Duration {
        let pull = Pull::new("1.0", self.instance.clone(), now());
        let (decided, held) = self.timed(Request::Pull(Box::new(pull)));
        assert!(decided.answer().unwrap().canonical().as_str().contains("self/probe"));
        held
    }

    // The one turn of a message of the live socket.
    fn told(&mut self, rows: &[String], seq: u64, held: &[String]) -> Duration {
        let change = format!(
            r#"{{"op":"change","as":"John Doe","scope":"self/probe","epoch":"ep-1","seq":{seq},"rows":[{}],"digest":"{}"}}"#,
            rows.join(","),
            digest(held)
        );
        let instance = self.instance.clone();
        let frame = Frame::new("1.0", change.into_bytes(), None, instance, now());
        let (decided, held) = self.timed(Request::Frame(Box::new(frame)));
        assert_eq!(
            decided.answer().unwrap().canonical().as_str(),
            r#""applied""#
        );
        held
    }

    // The turns an answer takes, each as long as it held the store, after what reading it took off the store.
    fn hear(&mut self, body: Vec<u8>) -> (Duration, Vec<Duration>) {
        let began = Instant::now();
        let answer = PullAnswer::new(self.replica.registry(), 200, body, now(), now());
        let read = began.elapsed();

        let mut turns = Vec::new();
        loop {
            let taking =
                PullResponse::new("1.0", answer.clone(), false, self.instance.clone(), now());
            let (decided, held) = self.timed(Request::PullResponse(Box::new(taking)));
            turns.push(held);
            if !decided.next().again() {
                return (read, turns);
            }
        }
    }
}

fn say(what: &str, turns: &[Duration]) {
    let shortest = turns.iter().min().unwrap();
    let longest = turns.iter().max().unwrap();
    let whole: Duration = turns.iter().sum();
    eprintln!(
        "{what}: {} turns, {whole:?}, the shortest {shortest:?}, the longest {longest:?}",
        turns.len()
    );
}

// Run by hand in a release build, it says how long each turn of a puller held the store: a year of rows over none and over as many, few rows over many, a change told over the live socket, the letting go of a year, the entries a page covers, and the set a pull is asked from.
#[test]
#[ignore = "measures the turns of a pull over 20,000 rows: run by hand"]
fn each_turn_of_a_pull_and_of_its_answer_is_measured() {
    let folder = ScratchFolder::new("pulling_costs").unwrap();
    let year = cards(20_000, "Task", 1);
    let moved = cards(20_000, "Moved", 30_000);
    let measure = |name: &str, body: Vec<u8>| {
        let mut pulling = Pulling::new(&folder, name);
        say(&format!("{name}, the pull"), &[pulling.pull()]);
        let bytes = body.len();
        let (read, turns) = pulling.hear(body);
        eprintln!("{name}, {bytes} bytes read off the store in {read:?}");
        say(&format!("{name}, the answer"), &turns);
    };

    seed(&folder, "a year over nothing", &[], None, &[]);
    measure("a year over nothing", answer(&year, 20_000, &year));

    seed(&folder, "a year read anew", &year, None, &[]);
    measure("a year read anew", answer(&moved, 50_000, &moved));

    seed(&folder, "a year moved", &year, Some(20_000), &[]);
    measure("a year moved", answer(&moved, 50_000, &moved));

    // The most rows a message is taken with, ten times over the year.
    seed(&folder, "a year told of", &year, Some(20_000), &[]);
    let mut told = Pulling::new(&folder, "a year told of");
    told.pull();
    told.hear(answer(&[], 20_000, &year));
    let changes = (1..=10).map(|no| {
        let rows = cards(64, &format!("Told {no}"), 20_000 + no * 1000);
        let held = [&rows[..], &year[64..]].concat();
        told.told(&rows, 20_000 + no, &held)
    });
    let changes: Vec<Duration> = changes.collect();
    say("a change of 64 rows, ten times", &changes);

    // The one turn that lets go of the year, as a damaged row among it asks for.
    let forgotten = (1..=3).map(|no| {
        let name = format!("a year forgotten {no}");
        seed(&folder, &name, &year, Some(20_000), &[]);
        let mut forgetting = Pulling::new(&folder, &name);
        let named = r#"{"scopes":[["rp_000000000000000000000000000000b1","self/probe"]],"tables":["ConfirmedRow"]}"#;
        let unread = UnreadScopes::decode(&json(named)).unwrap();
        let forget = Forget::new(unread, forgetting.instance.clone(), now());
        forgetting.timed(Request::Forget(Box::new(forget))).1
    });
    let forgotten: Vec<Duration> = forgotten.collect();
    say("a year forgotten, three times", &forgotten);

    let acked: Vec<String> = (1..=2000).map(|order| entry(order, Some(20_000 + order))).collect();
    seed(
        &folder,
        "2,000 entries covered",
        &year,
        Some(20_000),
        &acked,
    );
    measure("2,000 entries covered", answer(&[], 50_000, &year));

    for (some_boards, some_unsent) in [(50, 100), (500, 100), (50, 6000), (500, 6000)] {
        let name = format!("{some_boards} boards and {some_unsent} unsent");
        let unsent: Vec<String> = (1..=some_unsent).map(|order| entry(order, None)).collect();
        let held = boards(some_boards);
        seed(&folder, &name, &held, Some(1), &unsent);

        let asked = (0..20).map(|_| Pulling::new(&folder, &name).pull());
        let asked: Vec<Duration> = asked.collect();
        say(&format!("{name}, a pull asked twenty times"), &asked);
        measure(&name, answer(&[], 2, &held));
    }
}

// What a phone's host puts in the lane of a store: a request, and where its answer goes.
struct Queued {
    asked: AskedRequest,
    answer: mpsc::Sender<Settled>,
}

// Run by hand in a release build, it says how long a person's write takes at worst, its wait for the turn before it included, while a year of rows comes in, and how long with none beside it.
#[test]
#[ignore = "measures how long a write waits while 20,000 rows come in: run by hand"]
fn a_write_asked_for_while_a_year_of_rows_comes_in_is_measured() {
    let folder = ScratchFolder::new("waiting_for_rows").unwrap();
    let registry = load_probe_registry().unwrap();
    let year = cards(20_000, "Task", 1);
    let moved = cards(20_000, "Moved", 30_000);
    let acked: Vec<String> = (1..=2000).map(|order| entry(order, Some(20_000 + order))).collect();

    for (name, read_to) in [("read anew", None), ("moved", Some(20_000))] {
        seed(&folder, name, &year, read_to, &acked);
        let engine = Engine::new(
            StoreFile::new(&folder.path().join(name)),
            Replica::new(load_probe_registry().unwrap()),
            Box::new(SystemEntropy),
            Presence::new(true),
            None,
        );
        let (engine, _) = engine.unwrap();
        let greeting = br#"{"as":"John Doe","epoch":"ep-1","minSchema":1,"registry":"probe","schema":1,"serverTime":5000}"#;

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
            let replica = ReplicaId::new("rp_000000000000000000000000000000b1").unwrap();
            let account = AccountId::new("John Doe").unwrap();
            let commit = AskedRequest::Commit {
                planned: Some(Binding::new(Handle::new(&replica), Some(account))),
                gesture: Box::new(gesture.unwrap()),
                moment: now(),
            };
            let began = Instant::now();
            ask(lane, commit);
            began.elapsed()
        };

        let body = answer(&moved, 50_000, &moved);
        let is_taken = AtomicBool::new(false);
        let (alone, beside) = thread::scope(|scope| {
            let engine = &engine;
            scope.spawn(move || {
                for queued in queued {
                    queued.answer.send(engine.decide(queued.asked).unwrap()).unwrap();
                }
            });
            let greeted = AskedRequest::Greeted {
                app_version: "1.0".into(),
                answer: ServerAnswer::new(200, greeting, now(), now()),
                asked_under: Binding::new(
                    Handle::new(&ReplicaId::new("rp_000000000000000000000000000000b1").unwrap()),
                    Some(AccountId::new("John Doe").unwrap()),
                ),
                live: false,
            };
            ask(&lane, greeted);
            engine.hear(SaidWord::Woken(now())).unwrap();
            let alone: Vec<Duration> = (0..50).map(|order| write(&lane, order)).collect();
            let pull = AskedRequest::Pull {
                app_version: "1.0".into(),
                moment: now(),
            };
            ask(&lane, pull);
            let read = PullAnswer::new(&registry, 200, body, now(), now());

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

            loop {
                let answered = AskedRequest::PullAnswered {
                    app_version: "1.0".into(),
                    answer: read.clone(),
                    live: false,
                    moment: now(),
                };
                if !ask(&lane, answered).decided().next().again() {
                    break;
                }
            }
            is_taken.store(true, Ordering::Relaxed);
            drop(lane);
            (alone, writing.join().unwrap())
        });

        say(&format!("writes alone, a year {name}"), &alone);
        say(&format!("writes beside a year {name}"), &beside);
    }
}
