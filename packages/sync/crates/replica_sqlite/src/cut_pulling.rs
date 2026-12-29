use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use rusqlite::Connection;
use sync_conformance::probe::load_probe_registry;
use sync_conformance::scratch_folder::ScratchFolder;
use sync_core::cursor::{Cursor, CursorKey, CursorMode};
use sync_core::digest::Digest;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::Actor;
use sync_replica::call::{Call, Heard, Query, Request};
use sync_replica::clock::ClockReading;
use sync_replica::decisions::puller::forget::Forget;
use sync_replica::decisions::puller::frame::Frame;
use sync_replica::decisions::puller::pull::Pull;
use sync_replica::decisions::puller::pull_response::PullResponse;
use sync_replica::decisions::seed_device::SeedDevice;
use sync_replica::heard::puller::PullerWord;
use sync_replica::instance::actor::EngineActor;
use sync_replica::instance::value::Instance;
use sync_replica::limits::Limits;
use sync_replica::model::device::Device;
use sync_replica::outcome::Decided;
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::queries::arguments::ScopePart;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::pulled::PulledQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;
use sync_replica::views::view::ViewKind;

use crate::connections::Writer;
use crate::entropy::Entropy;
use crate::errors::TurnError;
use crate::file::StoreFile;
use crate::killing::{DoomedWrite, KilledWrites};

// What the server holds reaches the phone though it dies anywhere: over a scope half read, over one that begins anew because the server was restored, and beneath what the person has not sent.

// A server of one scope of cards, which is restored to an older time as soon as it is asked from past its fourth seq or from nothing, and writes a seventh card once a device holds its six.
#[derive(Clone, Copy, Debug, Default)]
struct PretendServer {
    restored: bool,
    // It wrote one card more, and told of it over the live socket, once.
    told: bool,
}

impl PretendServer {
    fn card(no: u64, title: &str) -> String {
        format!(
            r#"{{"born":"1000:0:r_cccccccccccc","f":{{"title":["{title} {no}","100{no}:0:r_cccccccccccc"]}},"id":"card000{no}",
                 "life":["alive","1000:0:r_cccccccccccc"],"rc":1000,"ru":1000,"seq":{no},"t":"card"}}"#
        )
    }

    fn cards(numbers: std::ops::RangeInclusive<u64>, title: &str) -> Vec<String> {
        numbers.map(|no| Self::card(no, title)).collect()
    }

    fn digest(rows: &[String]) -> String {
        let registry = load_probe_registry().unwrap();
        let hashes = rows.iter().map(|row| {
            let row = Json::parse(row.as_bytes()).unwrap();
            Row::decode_paged(&registry, &row).unwrap().page_form().hash()
        });
        hashes.fold(Digest::ZERO, |digest, hash| digest.apply(None, hash)).to_string()
    }

    // The body it answers a pull with: the next cards past the cursor, or that the cursor is of another time.
    fn answer(&mut self, pull: &Json) -> Vec<u8> {
        let asked = &pull.get("scopes").unwrap().as_array().unwrap()[0];
        let asked = asked.get("cursor").unwrap().as_str();
        let asked = asked.map(|cursor| Cursor::decode(cursor).unwrap());
        let seq = |seq: u64| Seq::new(seq).unwrap();
        self.restored |= asked.as_ref().is_none_or(|cursor| cursor.seq() > seq(4));

        let page = match asked {
            Some(cursor) if self.restored && cursor.epoch() == "ep-0" => {
                r#"{"scope":"self/probe","kind":"reset"}"#.to_string()
            }
            Some(_) if !self.restored => {
                let every = Self::cards(1..=7, "Task");
                Self::page(
                    &every[3..5],
                    &Cursor::live("ep-0", seq(5), None),
                    true,
                    7,
                    &every,
                )
            }
            None => {
                let key = CursorKey::new("card", RecordId::named("card0004"));
                let boot = CursorMode::Boot { as_of: seq(6) };
                let cursor = Cursor::new("ep-1", boot, seq(4), Some(key)).unwrap();
                let every = Self::cards(1..=6, "Kept");
                Self::page(&every[..4], &cursor, true, 6, &every)
            }
            Some(cursor) if self.told && cursor.seq() >= seq(6) => {
                let every = Self::cards(1..=7, "Kept");
                let read = usize::try_from(cursor.seq().get()).unwrap();
                let cursor = Cursor::live("ep-1", seq(7), None);
                Self::page(&every[read..], &cursor, false, 7, &every)
            }
            Some(_) => {
                let every = Self::cards(1..=6, "Kept");
                let cursor = Cursor::live("ep-1", seq(6), None);
                Self::page(&every[4..], &cursor, false, 6, &every)
            }
        };
        let epoch = u8::from(self.restored);
        format!(r#"{{"as":"John Doe","epoch":"ep-{epoch}","serverTime":5000,"pages":[{page}]}}"#)
            .into_bytes()
    }

    // The change it tells of itself.
    fn tell(&mut self) -> Vec<u8> {
        self.told = true;
        let every = Self::cards(1..=7, "Kept");
        format!(
            r#"{{"op":"change","as":"John Doe","scope":"self/probe","epoch":"ep-1","seq":7,"rows":[{}],"digest":"{}"}}"#,
            every[6],
            Self::digest(&every)
        )
        .into_bytes()
    }

    fn page(rows: &[String], cursor: &Cursor, more: bool, seq: u64, every: &[String]) -> String {
        format!(
            r#"{{"scope":"self/probe","kind":"rows","rows":[{}],"cursor":"{}","more":{more},"seq":{seq},"digest":"{}"}}"#,
            rows.join(","),
            cursor.encode(),
            Self::digest(every)
        )
    }
}

// Bytes that are the same in each process that begins alike.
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

// John Doe's phone, a process of it over the store, and the server it reaches. A turn takes two rows and settles one entry.
struct Phone {
    replica: Replica,
    writer: Writer,
    entropy: CountedBytes,
    instance: Instance,
    server: PretendServer,
    // How often it let go of a scope.
    forgot: usize,
}

impl Phone {
    fn new(store: &Path, process: u8, server: PretendServer) -> Self {
        let limits = Limits::new().with_rows_per_turn(2).with_settled_per_turn(1);
        let replica = Replica::new(load_probe_registry().unwrap()).with_limits(limits);
        let actor = EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap();
        let moment = ClockReading::new(5000, 1000, "first boot");
        let woken = Heard::Puller(PullerWord::Wake { moment });
        let woken = replica.prepare(&woken, Instance::new(actor));

        Self {
            instance: woken.instance().clone(),
            replica,
            writer: StoreFile::new(store).open_writer().unwrap(),
            entropy: CountedBytes {
                process,
                next: AtomicU8::new(0),
            },
            server,
            forgot: 0,
        }
    }

    // Three cards read, and four titles of John's: two the server took and will send, one it took and loses, and one still to be sent.
    fn seed(&mut self) {
        let entry = |order: u64, id: &str, state: &str| {
            format!(
                r#"{{"localId":"g{order}/0","gestureId":"g{order}","lineage":"John Doe","scope":"self/probe",{state},
                     "commitOrder":{order},"releaseAt":0,"stamp":"5000:0:r_aaaaaaaaaaaa",
                     "intent":{{"scope":"self/probe","gestureId":"g{order}",
                               "d":[{{"t":"card","id":"{id}","f":{{"title":["Johns {order}","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
            )
        };
        let taken = |seq: u64| format!(r#""state":"acked","resultEpoch":"ep-0","resultSeq":{seq}"#);
        let entries = [
            entry(1, "card0004", &taken(4)),
            entry(2, "card0005", &taken(5)),
            entry(3, "card0001", &taken(6)),
            entry(4, "card0002", r#""state":"ready""#),
        ];
        let read = PretendServer::cards(1..=3, "Task");
        let device = format!(
            r#"{{"active":"rp_000000000000000000000000000000b1","replicas":[{{
                 "meta":{{"replica":"rp_000000000000000000000000000000b1","state":"bound","account":"John Doe","nextN":4,
                         "hlc":{{"ms":5000,"counter":0}},"hlcHigh":"5000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":"ep-0","ackThrough":0,"authPaused":false}},
                 "outbox":[{}],"confirmed":{{"self/probe":[{}]}},
                 "cursors":{{"self/probe":{{"cursor":"{}","digest":"{}","booted":true}}}}}}]}}"#,
            entries.join(","),
            read.join(","),
            Cursor::live("ep-0", Seq::new(3).unwrap(), None).encode(),
            PretendServer::digest(&read)
        );

        let device = Json::parse(device.as_bytes()).unwrap();
        let device = Device::decode(&device, self.replica.registry()).unwrap();
        self.decide(Request::SeedDevice(SeedDevice::new(device)));
    }

    fn decide(&mut self, request: Request) -> Decided {
        self.turn(request).unwrap()
    }

    fn turn(&mut self, request: Request) -> Result<Decided, TurnError> {
        let turn = self.writer.turn(&self.replica).unwrap();
        let mut rounds = Rounds::new("pulling");
        let decided = turn.decide(Call::new(request), &self.entropy, &mut rounds)?;
        if let Some(instance) = decided.instance() {
            self.instance = instance.clone();
        }
        Ok(decided)
    }

    // One pull with the turns its answer takes, or the message that comes once there is nothing to pull. It answers whether there was either. Each turn is told of, with the server as it was before it was asked and as it is by then.
    fn go_on(&mut self, stood: &mut Vec<[PretendServer; 2]>) -> bool {
        let now = ClockReading::new(5000, 1000, "first boot");
        let decided = loop {
            let pull = Pull::new("1.0", self.instance.clone(), now.clone());
            match self.turn(Request::Pull(Box::new(pull))) {
                Ok(decided) => break decided,
                // A turn of its own lets go of the scope, and the call is made again.
                Err(TurnError::Forgets(unread)) => {
                    let forget = Forget::new(unread, self.instance.clone(), now.clone());
                    self.decide(Request::Forget(Box::new(forget)));
                    self.forgot += 1;
                    stood.push([self.server, self.server]);
                }
                Err(error) => panic!("{error}"),
            }
        };
        let body = Json::parse(decided.answer().unwrap().canonical().as_str().as_bytes()).unwrap();
        let unheard = self.server;
        if body == Json::Null && !self.server.told {
            let told = self.server.tell();
            stood.push([unheard, self.server]);
            let frame = Frame::new("1.0", told, None, self.instance.clone(), now);
            self.decide(Request::Frame(Box::new(frame)));
            stood.push([self.server, self.server]);
            return true;
        }
        if body == Json::Null {
            stood.push([unheard, unheard]);
            return false;
        }

        let answer = self.server.answer(&body);
        stood.push([unheard, self.server]);
        loop {
            let registry = self.replica.registry();
            let answer = PullAnswer::new(registry, 200, answer.clone(), now.clone(), now.clone());
            let taking =
                PullResponse::new("1.0", answer, false, self.instance.clone(), now.clone());
            let decided = self.decide(Request::PullResponse(Box::new(taking)));
            stood.push([self.server, self.server]);
            if !decided.next().again() {
                return true;
            }
        }
    }
}

// What John sees of the cards.
fn drawn(store: &Path) -> String {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut reader = StoreFile::new(store).open_reader().unwrap();
    let whole = ScopePart::Whole(ScopeRef::new("self/probe").unwrap());
    let view = reader.read(
        &replica,
        &Query::View(ViewQuery::new(whole, ViewKind::Drawn)),
    );
    let view = match view {
        Ok(view) => view,
        Err(TurnError::Forgets(_)) => return "the cards are to be read anew".to_string(),
        Err(error) => panic!("{error}"),
    };

    let view = Json::parse(view.canonical().as_str().as_bytes()).unwrap();
    let cards = view.get("records").unwrap().as_array().unwrap().iter();
    let titles = cards.map(|card| {
        let title = card.get("f").unwrap().get("title").unwrap().as_array().unwrap();
        title[0].as_str().unwrap().to_string()
    });
    titles.collect::<Vec<String>>().join(", ")
}

// Whether the cards say of themselves that they are all here.
fn is_here(store: &Path) -> String {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut reader = StoreFile::new(store).open_reader().unwrap();
    let instance = Instance::new(EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap());
    let pulled = PulledQuery::new(ScopeRef::new("self/probe").unwrap(), instance);
    match reader.read(&replica, &Query::Pulled(pulled)) {
        Ok(pulled) => {
            let pulled = Json::parse(pulled.canonical().as_str().as_bytes()).unwrap();
            format!(
                "here: {}",
                pulled.get("firstPullComplete") == Some(&Json::Bool(true))
            )
        }
        Err(TurnError::Forgets(_)) => "damaged".to_string(),
        Err(error) => panic!("{error}"),
    }
}

// What John sees, what waits in his queue, where the scope stands, and how many bodies the file holds, those no view reads too.
fn ended(store: &Path) -> String {
    let replica = Replica::new(load_probe_registry().unwrap());
    let mut reader = StoreFile::new(store).open_reader().unwrap();
    let device = reader.read(&replica, &Query::Device(DeviceQuery::Stored)).unwrap().canonical();
    let device = Json::parse(device.as_str().as_bytes()).unwrap();
    let johns = &device.get("replicas").unwrap().as_array().unwrap()[0];

    let entries = johns.get("outbox").unwrap().as_array().unwrap().iter();
    let said =
        |entry: &Json, member: &str| entry.get(member).unwrap().as_str().unwrap().to_string();
    let queued = entries.map(|entry| said(entry, "gestureId") + " " + &said(entry, "state"));
    let queued: Vec<String> = queued.collect();
    let cursor = johns.get("cursors").unwrap().get("self/probe").unwrap().get("cursor").unwrap();
    let cursor = Cursor::decode(cursor.as_str().unwrap()).unwrap();

    let file = Connection::open(store).unwrap();
    let bodies = file.query_row("SELECT count(*) FROM body", [], |row| row.get(0));
    let bodies: i64 = bodies.unwrap();
    format!(
        "drawn: {}; queued: {}; at: {} {}; bodies: {bodies}",
        drawn(store),
        queued.join(", "),
        cursor.epoch(),
        cursor.seq().get()
    )
}

#[test]
#[ignore = "it stops while it pulls until it is killed: the test below runs it, in processes of its own"]
fn a_phone_that_waits_to_be_killed_while_it_pulls() {
    let doomed = DoomedWrite::new();
    let mut phone = Phone::new(doomed.store(), 0, PretendServer::default());

    doomed.count(phone.writer.connection());
    while phone.go_on(&mut Vec::new()) {}
    DoomedWrite::wait();
}

// The phone dies as each turn is about to commit and once it has, with the pull it had made heard by the server and with it lost. What John sees then is the cards as they were or as they are to be, with his own titles over them. The next process knows the store alone, and in the end the server's cards are there, and all of John's the server does not hold.
#[test]
fn a_phone_that_died_anywhere_while_it_pulled_ends_as_one_that_did_not() {
    let folder = ScratchFolder::new("cut_pulling").unwrap();
    let seeded = folder.new_store();
    Phone::new(&seeded, 0, PretendServer::default()).seed();

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut phone = Phone::new(&whole, 0, PretendServer::default());
    let mut stood = vec![[PretendServer::default(); 2]];
    let statements = KilledWrites::watch_statements(phone.writer.connection());
    while phone.go_on(&mut stood) {}
    drop(phone);
    let end = ended(&whole);
    assert_eq!(
        end,
        "drawn: Johns 3, Johns 4, Kept 3, Kept 4, Kept 5, Kept 6, Kept 7; queued: g3 ready, g4 ready; at: ep-1 7; bodies: 15"
    );

    let waiting = "cut_pulling::a_phone_that_waits_to_be_killed_while_it_pulls";
    let killed = KilledWrites::around_commits(statements, waiting, &seeded, &folder);
    let mut seen = Vec::new();
    let mut ends = Vec::new();
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        for server in stood[killed.commits(killed_at)] {
            // What a killed process committed last is in the log beside its file.
            let left = folder.new_store();
            fs::copy(store, &left).unwrap();
            let log = left.with_extension("db-wal");
            fs::copy(store.with_extension("db-wal"), log).unwrap();
            seen.push(drawn(&left));

            let mut next = Phone::new(&left, 1, server);
            while next.go_on(&mut Vec::new()) {}
            drop(next);
            ends.push(ended(&left));
        }
    }

    // Where it died with the fifth card read and John's title of it not yet let go, the server's restore finds that title there, and it goes again.
    ends.sort();
    ends.dedup();
    let sent_again = "drawn: Johns 3, Johns 4, Kept 3, Kept 4, Johns 2, Kept 6, Kept 7; queued: g2 ready, g3 ready, g4 ready; at: ep-1 7; bodies: 17";
    assert_eq!(ends, [sent_again, &end]);

    // A title of his stands over the card beneath until the scope's cursor covers it, and the cards of the restored server come all at once.
    seen.dedup();
    assert_eq!(
        seen,
        [
            "Johns 3, Johns 4, Task 3, Johns 1, Johns 2",
            "Johns 3, Johns 4, Task 3, Task 4, Johns 2",
            "Johns 3, Johns 4, Task 3, Task 4, Task 5",
            "Johns 3, Johns 4, Kept 3, Kept 4, Kept 5, Kept 6",
            "Johns 3, Johns 4, Kept 3, Kept 4, Kept 5, Kept 6, Kept 7",
        ]
    );
}

// The bytes of the phone's cursor are torn. It lets go of the scope, asks for the cards from nothing, and dies anywhere on that way too: John's titles are all there at the end, each to be sent to the server that does not hold it.
#[test]
fn a_phone_that_died_anywhere_while_it_let_go_of_an_unread_scope_ends_with_every_card() {
    let folder = ScratchFolder::new("cut_forgetting").unwrap();
    let seeded = folder.new_store();
    Phone::new(&seeded, 0, PretendServer::default()).seed();
    let torn = "UPDATE body SET value = CAST('{\"torn' AS BLOB) WHERE instr(value, 'booted') > 0";
    assert_eq!(
        Connection::open(&seeded).unwrap().execute(torn, []).unwrap(),
        1
    );

    let whole = folder.new_store();
    fs::copy(&seeded, &whole).unwrap();
    let mut phone = Phone::new(&whole, 0, PretendServer::default());
    let mut stood = vec![[PretendServer::default(); 2]];
    let statements = KilledWrites::watch_statements(phone.writer.connection());
    while phone.go_on(&mut stood) {}
    assert_eq!(phone.forgot, 1);
    drop(phone);
    let end = ended(&whole);
    assert_eq!(
        end,
        "drawn: Johns 3, Johns 4, Kept 3, Johns 1, Johns 2, Kept 6, Kept 7; queued: g1 ready, g2 ready, g3 ready, g4 ready; at: ep-1 7; bodies: 19"
    );

    let waiting = "cut_pulling::a_phone_that_waits_to_be_killed_while_it_pulls";
    let killed = KilledWrites::around_commits(statements, waiting, &seeded, &folder);
    let mut seen = Vec::new();
    let mut ends = Vec::new();
    for (killed_at, (store, _)) in killed.stores().iter().enumerate() {
        for server in stood[killed.commits(killed_at)] {
            let left = folder.new_store();
            fs::copy(store, &left).unwrap();
            let log = left.with_extension("db-wal");
            fs::copy(store.with_extension("db-wal"), log).unwrap();
            seen.push(drawn(&left) + "; " + &is_here(&left));

            let mut next = Phone::new(&left, 1, server);
            while next.go_on(&mut Vec::new()) {}
            drop(next);
            ends.push(ended(&left));
        }
    }

    // Between the forgetting and the first page John's titles stand alone, and the scope says that its cards are not here.
    seen.dedup();
    assert_eq!(
        seen,
        [
            "the cards are to be read anew; damaged",
            "Johns 3, Johns 4, Johns 1, Johns 2; here: false",
            "Johns 3, Johns 4, Kept 3, Johns 1, Johns 2; here: false",
            "Johns 3, Johns 4, Kept 3, Johns 1, Johns 2, Kept 6; here: true",
            "Johns 3, Johns 4, Kept 3, Johns 1, Johns 2, Kept 6, Kept 7; here: true",
        ]
    );

    ends.sort();
    ends.dedup();
    assert_eq!(ends, [end]);
}
