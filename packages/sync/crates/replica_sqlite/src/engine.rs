use std::sync::{Mutex, MutexGuard, PoisonError};

use sync_replica::call::Call;
use sync_replica::identity::{IdKind, Minted};
use sync_replica::instance::value::Instance;
use sync_replica::outcome::{Answer, Decided};
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;

use crate::asked::{AskedQuery, AskedRequest};
use crate::connections::{Reader, Writer};
use crate::entropy::Entropy;
use crate::errors::{EngineError, Stop, TurnError};
use crate::file::StoreFile;

// The engine of one product's store on a phone, the only one that runs over its file. It is called from any thread: a call that may write waits for the turn before it, a reading waits for none, and in which order the turns come is for whoever calls to say.
pub struct Engine {
    replica: Replica,
    file: StoreFile,
    entropy: Box<dyn Entropy>,
    // The one connection that writes. A turn takes it out and puts it back once it has ended, so one that panics closes it, and the next opens the store again.
    idle_writer: Mutex<Option<Writer>>,
    // Those that read, each while no reading uses it.
    idle_readers: Mutex<Vec<Reader>>,
    held: Mutex<Held>,
}

// What an engine holds between two calls. It is locked for a moment and never through a call, and only a turn, which holds the writer, changes the instance.
struct Held {
    instance: Instance,
    // Whether the last turn panicked.
    panicked: bool,
    stopped: Option<Stop>,
}

impl Engine {
    // More readings may run at once, each on its own connection, and no more connections than these are kept for the next.
    const IDLE_READERS: usize = 3;

    // Opens the store, or makes it where its file holds nothing. The instance is a new one, under an actor of its own.
    pub fn new(
        file: StoreFile,
        replica: Replica,
        entropy: Box<dyn Entropy>,
    ) -> Result<Self, EngineError> {
        let writer = file.open_writer().map_err(EngineError::Open)?;

        let Some(Minted::Actor(actor)) = entropy.mint(IdKind::Actor) else {
            return Err(EngineError::Turn(TurnError::LacksIds {
                call: "engineStart",
                kinds: vec![IdKind::Actor],
            }));
        };

        Ok(Self {
            replica,
            file,
            entropy,
            idle_writer: Mutex::new(Some(writer)),
            idle_readers: Mutex::new(Vec::new()),
            held: Mutex::new(Held {
                instance: Instance::new(actor),
                panicked: false,
                stopped: None,
            }),
        })
    }

    // One request, decided and written in one turn. The instance it answers is adopted once its writes are in.
    pub fn decide(&self, asked: AskedRequest) -> Result<Decided, EngineError> {
        self.write(|writer, instance| {
            let call = Call::new(asked.request(instance));
            let mut rounds = Rounds::new(call.request().name());
            let turn = writer.turn(&self.replica).map_err(TurnError::File)?;
            let decided = turn.decide(call, &*self.entropy, &mut rounds)?;

            if let Some(instance) = decided.instance() {
                self.held().instance = instance.clone();
            }
            Ok(decided)
        })
    }

    // One query, over the store as the last turn before it left it. It waits for no turn.
    pub fn read(&self, asked: AskedQuery) -> Result<Answer, EngineError> {
        let query = asked.query(self.instance()?);

        // Taken out while it reads, so a reading that panics closes its connection and no other's.
        let idle = self.idle_readers().pop();
        let mut reader = match idle {
            Some(reader) => reader,
            None => self.file.open_reader().map_err(EngineError::Open)?,
        };
        let answered = reader.read(&self.replica, &query);

        let mut idle = self.idle_readers();
        if idle.len() < Self::IDLE_READERS {
            idle.push(reader);
        }
        drop(idle);

        self.ended(answered)
    }

    // Leaves nothing in the store's log of what the turns before removed, which whoever removed what must not stay on the phone asks for (`Writer::empty_log`).
    pub fn empty_log(&self) -> Result<(), EngineError> {
        self.write(|writer, _| writer.empty_log().map_err(TurnError::File))
    }

    // One use of the connection that writes: every call that may write passes here, one at a time.
    fn write<Answer>(
        &self,
        work: impl FnOnce(&mut Writer, Instance) -> Result<Answer, TurnError>,
    ) -> Result<Answer, EngineError> {
        let mut idle = self.idle_writer.lock().unwrap_or_else(PoisonError::into_inner);
        let instance = self.instance()?;
        let mut writer = match idle.take() {
            Some(writer) => writer,
            None => self.file.open_writer().map_err(EngineError::Open)?,
        };

        let answered = work(&mut writer, instance);
        *idle = Some(writer);
        self.held().panicked = false;

        self.ended(answered)
    }

    // The instance a call starts from, or what stopped the engine. A turn that panicked left the writer's lock poisoned, and the first call to come after it counts it.
    fn instance(&self) -> Result<Instance, EngineError> {
        let mut held = self.held();

        if self.idle_writer.is_poisoned() {
            self.idle_writer.clear_poison();
            if held.panicked {
                held.stopped.get_or_insert(Stop::Panicked);
            }
            held.panicked = true;
        }

        match &held.stopped {
            Some(stop) => Err(EngineError::Stopped(stop.clone())),
            None => Ok(held.instance.clone()),
        }
    }

    // What a call answers of how its turn or its reading ended. A store that is corrupt stops the engine.
    fn ended<Answer>(&self, answered: Result<Answer, TurnError>) -> Result<Answer, EngineError> {
        if let Err(TurnError::Corrupt(error)) = &answered {
            self.held().stopped.get_or_insert(Stop::Corrupt(error.clone()));
        }

        answered.map_err(EngineError::Turn)
    }

    // Nothing that can fail runs under either lock, so a poisoned one holds what it held.
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn idle_readers(&self) -> MutexGuard<'_, Vec<Reader>> {
        self.idle_readers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::panic::{self, AssertUnwindSafe};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::{Arc, Barrier};
    use std::thread;

    use rusqlite::Connection;
    use sync_conformance::probe::load_probe_registry;
    use sync_conformance::scratch_folder::ScratchFolder;
    use sync_core::id::{AccountId, ReplicaId, ScopeRef, TreeId};
    use sync_core::json::Json;
    use sync_replica::call::{Query, Request};
    use sync_replica::clock::ClockReading;
    use sync_replica::decisions::seed_device::SeedDevice;
    use sync_replica::errors::{Malformed, MalformedReason, Refusal};
    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::instance::open::OpenScope;
    use sync_replica::model::device::Device;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::outcome::DecidedAnswer;
    use sync_replica::queries::device::DeviceQuery;
    use sync_replica::queries::view::ViewQuery;
    use sync_replica::store::key::Handle;
    use sync_replica::views::view::{ViewKind, ViewPart};

    use super::*;
    use crate::entropy::SystemEntropy;
    use crate::errors::FileFault;

    // The bytes 0, 1, 2 and on, from one further at each draw, so every id is known. A gesture's has 36 symbols to choose from, so the 37th is the first again. Where a test says so it has none to give, or panics, as any code a turn runs might.
    #[derive(Default)]
    struct KnownBytes {
        draws: AtomicU8,
        empty: AtomicBool,
        panics: AtomicBool,
    }

    impl Entropy for Arc<KnownBytes> {
        fn draw(&self, count: usize) -> Option<Vec<u8>> {
            assert!(!self.panics.load(Ordering::Relaxed), "Dear diary");
            if self.empty.load(Ordering::Relaxed) {
                return None;
            }

            let first = self.draws.fetch_add(1, Ordering::Relaxed);
            Some((first..=u8::MAX).cycle().take(count).collect())
        }
    }

    // Bytes a turn waits for: until the test has met it there, and then until the test lets it go.
    struct HeldBytes {
        meeting: Arc<Barrier>,
    }

    impl Entropy for HeldBytes {
        fn draw(&self, count: usize) -> Option<Vec<u8>> {
            self.meeting.wait();
            self.meeting.wait();
            SystemEntropy.draw(count)
        }
    }

    // A store of John Doe's, whose replica knows of one tree that it was not found.
    fn seeded_store(path: &Path) -> StoreFile {
        let device = r#"{"active":"rp_00000000000000000000000000000001","replicas":[{
            "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false},
            "known":{"tree/b_00000001":"not-found"}}]}"#;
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

    fn engine(file: StoreFile, entropy: Box<dyn Entropy>) -> Engine {
        Engine::new(file, Replica::new(load_probe_registry().unwrap()), entropy).unwrap()
    }

    // The device an engine's store holds, read past the engine.
    fn stored(engine: &Engine) -> String {
        let device = Query::Device(DeviceQuery);
        let answer = engine.file.open_reader().unwrap().read(&engine.replica, &device);
        answer.unwrap().canonical().into_string()
    }

    fn subscribe() -> AskedRequest {
        let tree = TreeId::new("b_00000001").unwrap();
        AskedRequest::Subscribe(OpenScope::Tree(tree))
    }

    // John Doe's gesture in the probe's own scope.
    fn commit(changes: &str, opts: &str) -> AskedRequest {
        let registry = load_probe_registry().unwrap();
        let [changes, opts] = [changes, opts].map(|part| Json::parse(part.as_bytes()).unwrap());
        let scope = Json::String("self/probe".into());
        let gesture = Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts));

        AskedRequest::Commit {
            planned: Some(john_does()),
            gesture: Box::new(gesture.unwrap()),
            moment: ClockReading::new(5000, 1000, "first boot"),
        }
    }

    fn john_does() -> Binding {
        let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let account = AccountId::new("John Doe").unwrap();
        Binding::new(Handle::new(&replica), Some(account))
    }

    fn create(id: &str) -> AskedRequest {
        let create =
            format!(r#"[{{"op":"create","t":"card","id":"{id}","f":{{"title":"Big task"}}}}]"#);
        commit(&create, "{}")
    }

    fn answered(decided: Result<Decided, EngineError>) -> String {
        decided.unwrap().answer().map(DecidedAnswer::canonical).unwrap().into_string()
    }

    #[test]
    fn an_instance_is_adopted_once_its_turn_has_committed() {
        let folder = ScratchFolder::new("adopted").unwrap();
        let path = folder.new_store();
        let engine = engine(
            seeded_store(&path),
            Box::new(Arc::new(KnownBytes::default())),
        );
        let held = || engine.held().instance.canonical().into_string();
        let before = stored(&engine);

        // What the turn deletes leaves a row that owes another, which SQLite asks after at the commit alone: every write is in, and the commit fails.
        let beside = Connection::open(&path).unwrap();
        let owing = "CREATE TABLE owner (id INTEGER PRIMARY KEY); \
                     CREATE TABLE owing (owner INTEGER REFERENCES owner (id) DEFERRABLE INITIALLY DEFERRED); \
                     CREATE TRIGGER owes AFTER DELETE ON body BEGIN INSERT INTO owing VALUES (1); END;";
        beside.execute_batch(owing).unwrap();
        let uncommitted = engine.decide(subscribe()).unwrap_err();
        let held_after = held();
        let stored_after = stored(&engine);

        beside.execute_batch("DROP TRIGGER owes").unwrap();
        engine.decide(subscribe()).unwrap();
        engine.decide(subscribe()).unwrap();
        let subscriptions = engine.read(AskedQuery::Subscriptions).unwrap().canonical();
        let gate = engine.read(AskedQuery::Head {
            planned: Some(john_does()),
            moment: ClockReading::new(5000, 1000, "first boot"),
        });
        let head = gate.unwrap().canonical();

        let failed = TurnError::File(FileFault::Failed { code: 787 });
        assert_eq!(uncommitted, EngineError::Turn(failed));
        assert_eq!(
            held_after,
            r#"{"actor":"r_0123456789ab","open":{"held":[],"peers":[]},"presence":{"present":true}}"#
        );
        assert_eq!(stored_after, before);
        assert_eq!(
            held(),
            r#"{"actor":"r_0123456789ab","open":{"held":[{"holders":2,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true}}"#
        );
        assert_eq!(
            subscriptions.as_str(),
            r#"["self/probe","tree/b_00000001","self/overlay/b_00000001"]"#
        );
        assert_eq!(
            head.as_str(),
            concat!(
                r#"{"actor":"r_0123456789ab","binding":{"account":"John Doe","handle":"rp_00000000000000000000000000000001"},"#,
                r#""now":5000,"replica":"rp_00000000000000000000000000000001"}"#
            )
        );
        assert_ne!(stored(&engine), before);
    }

    #[test]
    fn a_gesture_is_handed_the_id_it_lacks_and_one_that_takes_none_draws_no_byte() {
        let folder = ScratchFolder::new("minted").unwrap();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(
            seeded_store(&folder.new_store()),
            Box::new(Arc::clone(&bytes)),
        );

        let minted = answered(engine.decide(create("card0001")));
        let named = commit(
            r#"[{"op":"create","t":"card","id":"card0002","f":{"title":"Small task"}}]"#,
            r#"{"gestureId":"First gesture"}"#,
        );
        let named = answered(engine.decide(named));
        let absent = r#"[{"op":"update","t":"card","id":"card0003","f":{"title":"No task"}}]"#;
        let refused = engine.decide(commit(absent, "{}")).unwrap_err();
        let draws = bytes.draws.load(Ordering::Relaxed);

        let before = stored(&engine);
        bytes.empty.store(true, Ordering::Relaxed);
        let unminted = engine.decide(create("card0004")).unwrap_err();
        let after = stored(&engine);

        assert_eq!(
            [minted, named],
            [
                r#"{"localIds":["g_123456789abcdefghijklmno/0"],"retired":[],"stamp":"5000:0:r_0123456789ab"}"#,
                r#"{"localIds":["First gesture/0"],"retired":[],"stamp":"5000:1:r_0123456789ab"}"#,
            ]
        );
        let absent = Refusal::Malformed(Malformed::at(MalformedReason::Absent, 0));
        assert_eq!(refused, EngineError::Turn(TurnError::Refused(absent)));
        // The engine's own actor and the first gesture's id.
        assert_eq!(draws, 2);

        let lacking = TurnError::LacksIds {
            call: "commit",
            kinds: vec![IdKind::Gesture],
        };
        assert_eq!(unminted, EngineError::Turn(lacking));
        assert_eq!(after, before);
    }

    // Two records whose types mint their ids: the bytes of both are drawn at once, and what each id was minted from stays the same through the rounds that follow.
    #[test]
    fn a_record_that_leaves_its_id_to_its_type_takes_one_of_the_engines_bytes() {
        let folder = ScratchFolder::new("drawn").unwrap();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(
            seeded_store(&folder.new_store()),
            Box::new(Arc::clone(&bytes)),
        );
        let two_records = r#"[{"op":"create","t":"run"},{"op":"create","t":"board"}]"#;

        engine.decide(commit(two_records, "{}")).unwrap();
        let draws = bytes.draws.load(Ordering::Relaxed);

        let before = stored(&engine);
        bytes.empty.store(true, Ordering::Relaxed);
        let unminted = engine.decide(commit(two_records, "{}")).unwrap_err();
        let after = stored(&engine);

        let scope = ScopeRef::new("self/probe").unwrap();
        let view = ViewQuery::new(scope, ViewKind::Drawn, ViewPart::Whole);
        let drawn = engine.read(AskedQuery::View(view)).unwrap().canonical();
        assert_eq!(
            drawn.as_str(),
            concat!(
                r#"{"records":[{"born":"5000:0:r_0123456789ab","id":"b_12345678","life":["alive","5000:0:r_0123456789ab"],"t":"board"},"#,
                r#"{"born":"5000:0:r_0123456789ab","f":{"startedAt":[5000,"5000:0:r_0123456789ab"]},"id":"123456789ABCDEFG","#,
                r#""life":["alive","5000:0:r_0123456789ab"],"t":"run"}],"visible":[["board","b_12345678"],["run","123456789ABCDEFG"]]}"#
            )
        );
        // The engine's own actor, both records' ids and the gesture's. A run asks 66 bytes of its recipe, and a board 8.
        assert_eq!(draws, 3);
        let lacking = TurnError::LacksDraws {
            call: "commit",
            draws: 74,
        };
        assert_eq!(unminted, EngineError::Turn(lacking));
        assert_eq!(after, before);
    }

    // The panic is caught where a phone's one entry catches it, above the engine.
    #[test]
    fn the_engine_goes_on_after_a_turn_that_panicked_and_stops_after_two_in_a_row() {
        let folder = ScratchFolder::new("panicked").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(seeded_store(&path), Box::new(Arc::clone(&bytes)));
        let panics = |id: &str| {
            bytes.panics.store(true, Ordering::Relaxed);
            let caught = panic::catch_unwind(AssertUnwindSafe(|| engine.decide(create(id))));
            bytes.panics.store(false, Ordering::Relaxed);
            assert!(caught.is_err());
        };
        let opened = || engine.idle_writer.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        let binding = || engine.read(AskedQuery::Binding).map(|answer| answer.canonical());

        // Its transaction is gone with its connection, and the next turn opens another and holds what the instance held.
        engine.decide(subscribe()).unwrap();
        let before = stored(&engine);
        panics("card0001");
        let closed = !opened();
        let after = stored(&engine);
        engine.decide(subscribe()).unwrap();
        assert!(closed && opened());
        assert_eq!(after, before);
        assert_eq!(
            engine.held().instance.canonical().as_str(),
            r#"{"actor":"r_0123456789ab","open":{"held":[{"holders":2,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true}}"#
        );

        // A turn has ended since, so this one is the first again. A reading between two does not part them, and hears of the second.
        panics("card0001");
        assert!(binding().is_ok());
        panics("card0001");
        let after = stored(&engine);
        let stopped = EngineError::Stopped(Stop::Panicked);
        assert_eq!(binding().unwrap_err(), stopped);
        assert_eq!(engine.decide(create("card0001")).unwrap_err(), stopped);
        assert_eq!(engine.empty_log().unwrap_err(), stopped);
        assert_eq!(after, before);

        // Nothing is wrong with the store: the next engine over it goes on.
        let next = super::tests::engine(StoreFile::new(&path), Box::new(SystemEntropy));
        assert!(next.decide(create("card0001")).is_ok());
    }

    #[test]
    fn a_corrupt_store_stops_the_engine_whether_a_turn_met_it_or_a_reading() {
        let folder = ScratchFolder::new("corrupt").unwrap();
        let corrupt = || {
            let path = folder.new_store();
            let engine = engine(seeded_store(&path), Box::new(SystemEntropy));
            let beside = Connection::open(&path).unwrap();
            beside.execute("UPDATE body SET value = CAST('Dear diary' AS BLOB)", []).unwrap();
            engine
        };

        let by_a_turn = corrupt();
        let met = by_a_turn.decide(subscribe()).unwrap_err();
        let EngineError::Turn(TurnError::Corrupt(error)) = met else {
            panic!("the turn ended otherwise: {met}");
        };
        let stopped = EngineError::Stopped(Stop::Corrupt(error.clone()));
        assert_eq!(by_a_turn.read(AskedQuery::Binding).unwrap_err(), stopped);
        assert_eq!(by_a_turn.decide(subscribe()).unwrap_err(), stopped);
        assert_eq!(
            stopped.to_string(),
            "the engine has stopped: its store is corrupt: a ReplicaMeta body is not JSON at byte 0"
        );

        let by_a_reading = corrupt();
        let met = by_a_reading.read(AskedQuery::Binding).unwrap_err();
        assert_eq!(met, EngineError::Turn(TurnError::Corrupt(error)));
        assert_eq!(by_a_reading.decide(subscribe()).unwrap_err(), stopped);
        assert_eq!(by_a_reading.empty_log().unwrap_err(), stopped);
    }

    #[test]
    fn while_a_turn_runs_no_other_begins_and_readings_wait_for_none() {
        let folder = ScratchFolder::new("readings").unwrap();
        let mut engine = engine(seeded_store(&folder.new_store()), Box::new(SystemEntropy));
        let meeting = Arc::new(Barrier::new(2));
        engine.entropy = Box::new(HeldBytes {
            meeting: Arc::clone(&meeting),
        });

        thread::scope(|scope| {
            let turn = scope.spawn(|| engine.decide(create("card0001")));
            meeting.wait();
            let writer_is_held = engine.idle_writer.try_lock().is_err();
            for _ in 0..5 {
                engine.read(AskedQuery::Binding).unwrap();
            }
            meeting.wait();
            turn.join().unwrap().unwrap();

            assert!(writer_is_held);
        });
        let kept_of_one_at_a_time = engine.idle_readers().len();

        let as_after_many_at_once = [(); 5].map(|()| engine.file.open_reader().unwrap());
        engine.idle_readers().extend(as_after_many_at_once);
        for _ in 0..5 {
            engine.read(AskedQuery::Binding).unwrap();
        }

        assert_eq!(kept_of_one_at_a_time, 1);
        assert_eq!(engine.idle_readers().len(), 3);
    }

    // Each gesture creates two runs, whose type has no cap, and opens the tree once more, from two threads at a time, while a third reads.
    #[test]
    fn turns_of_two_threads_come_one_by_one_and_a_reading_beside_them_meets_each_whole() {
        let folder = ScratchFolder::new("threads").unwrap();
        let path = folder.new_store();
        let engine = engine(seeded_store(&path), Box::new(SystemEntropy));
        let drawn = || {
            let scope = ScopeRef::new("self/probe").unwrap();
            let view = ViewQuery::new(scope, ViewKind::Drawn, ViewPart::Whole);
            let Answer::View(view) = engine.read(AskedQuery::View(view)).unwrap() else {
                panic!("a view is answered a view");
            };
            view.records().len()
        };
        let writes = |writer: &str| {
            for number in 100..140 {
                let two_runs = format!(
                    r#"[{{"op":"create","t":"run","id":"{writer}{number}a","f":{{"label":"Big task"}}}},
                        {{"op":"create","t":"run","id":"{writer}{number}b","f":{{"label":"Small task"}}}}]"#
                );
                engine.decide(commit(&two_runs, "{}")).unwrap();
                engine.decide(subscribe()).unwrap();
            }
        };

        let mut met = thread::scope(|scope| {
            let writers = ["runA", "runB"].map(|writer| scope.spawn(move || writes(writer)));
            let reader = scope.spawn(move || {
                let mut met = Vec::new();
                while !writers.iter().all(|writer| writer.is_finished()) {
                    met.push(drawn());
                }
                met
            });
            reader.join().unwrap()
        });
        met.push(drawn());

        assert!(met.is_sorted() && met.iter().all(|runs| runs % 2 == 0));
        assert_eq!(met.last(), Some(&160));
        let instance = engine.held().instance.clone();
        let open = r#"{"held":[{"holders":80,"scope":"tree/b_00000001"}],"peers":[]}"#;
        assert_eq!(
            instance.canonical().as_str(),
            format!(
                r#"{{"actor":"{}","open":{open},"presence":{{"present":true}}}}"#,
                instance.actor().as_str()
            )
        );

        engine.empty_log().unwrap();
        assert_eq!(
            fs::metadata(path.with_extension("db-wal")).unwrap().len(),
            0
        );
    }
}
