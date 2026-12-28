use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sync_replica::call::{Call, Heard, Request};
use sync_replica::decisions::commit_act::CommitAct;
use sync_replica::decisions::lifecycle::engine_start::EngineStart;
use sync_replica::errors::FrameFault;
use sync_replica::gestures::act::Act;
use sync_replica::heard::live::LiveWord;
use sync_replica::heard::presence::PresenceWord;
use sync_replica::heard::puller::PullerWord;
use sync_replica::heard::sender::SenderWord;
use sync_replica::hooks::questions::{NoHooks, ProductHooks};
use sync_replica::identity::{IdKind, Minted};
use sync_replica::instance::presence::Presence;
use sync_replica::instance::request_wait::RequestWait;
use sync_replica::instance::value::Instance;
use sync_replica::model::device_meta::{BackupCopy, ForkGuard};
use sync_replica::outcome::{ActAnswer, Answer, Decided, DecidedAnswer, Next};
use sync_replica::queries::head::HeadQuery;
use sync_replica::queries::typed_query::TypedQuery;
use sync_replica::replica::Replica;
use sync_replica::rounds::Rounds;

use crate::asked::{AskedQuery, AskedRequest, SaidWord};
use crate::entropy::Entropy;
use crate::errors::{CallError, FileFault, TurnError};
use crate::file::StoreFile;
use crate::function::{
    Acted, ActingDesk, ActingFunction, LentStore, ReadingFunction, WritePlan, WritingDesk,
    WritingFunction, Written,
};
use crate::kept_views::KeptViews;
use crate::lane::Lane;
use crate::turn::{ActSoFar, Turn};
use crate::watch::{Observed, Revision, Settled, Watch};

// The engine of one product's store on a phone, the only one that runs over its file, called from any thread.
pub struct Engine {
    replica: Replica,
    lane: Lane,
    entropy: Box<dyn Entropy>,
    products: Box<dyn ProductHooks>,
    // Locked for a moment and never through a call. Only a turn changes it, and the lane lets one run at a time.
    instance: Mutex<Instance>,
    // The turns that ended with their writes in, counted once they are.
    turns: AtomicU64,
    kept_views: KeptViews,
}

impl Engine {
    // Opens the store, or makes it where its file holds nothing, and starts over it in its first turns. Only the caller knows whether a person is there or the system woke the process alone, and what stands in the copy of the fork guard it keeps outside every backup: none where the copy is missing. It is handed what the start decided, and keeps a copy of the guard that names, if any.
    pub fn new(
        file: StoreFile,
        replica: Replica,
        entropy: Box<dyn Entropy>,
        presence: Presence,
        guard_copy: Option<ForkGuard>,
    ) -> Result<(Self, Decided), CallError<TurnError>> {
        let lane = Lane::new(file.into_database()).map_err(CallError::Open)?;

        let backup = guard_copy.map_or(BackupCopy::Missing, BackupCopy::Held);
        let mut start = EngineStart::new(presence, backup, None, Vec::new(), None);
        // A store another registry keyed is keyed again a turn at a time, and starts in the last of them.
        let started = loop {
            let call = Call::new(Request::EngineStart(start.clone()));
            let started = lane.write(|writer| {
                let mut rounds = Rounds::new(call.request().name());
                let turn = writer.turn(&replica).map_err(TurnError::File)?;
                turn.decide(call, &*entropy, &mut rounds)
            })?;

            match started.next().keyed_through() {
                Some(keyed_through) => {
                    start = start.with_keyed_through(Some(keyed_through.clone()));
                }
                None => break started,
            }
        };
        let Some(instance) = started.instance().cloned() else {
            unreachable!("an engine start answers the first instance");
        };

        let engine = Self {
            replica,
            lane,
            entropy,
            products: Box::new(NoHooks),
            instance: Mutex::new(instance),
            turns: AtomicU64::new(0),
            kept_views: KeptViews::default(),
        };
        Ok((engine, started))
    }

    // The same engine for products that have hooks, which each turn that asks them calls inside its transaction. No start asks any.
    pub fn with_products(self, products: Box<dyn ProductHooks>) -> Result<Self, FrameFault> {
        Ok(Self {
            replica: self.replica.with_hooks(products.hooks())?,
            products,
            ..self
        })
    }

    // One request, decided and written in one turn. The instance it answers is adopted once its writes are in.
    pub fn decide(&self, asked: AskedRequest) -> Result<Settled, CallError<TurnError>> {
        self.lane.write(|writer| {
            let turn = writer.turn(&self.replica).map_err(TurnError::File)?;
            self.settle(turn, asked)
        })
    }

    // What wakes the sender or the puller, or lets either sleep, heard between two turns, and what its caller asks the server next. It reads and writes no store.
    pub fn hear(&self, said: SaidWord) -> Result<Next, CallError<TurnError>> {
        self.lane.write(|_| {
            let heard = match said {
                SaidWord::Kick(moment) => Heard::Sender(SenderWord::Kick { moment }),
                SaidWord::Unanswered { moment, live } => Heard::Sender(SenderWord::Unanswered {
                    moment,
                    live,
                    drawn: self.draw_sleep()?,
                }),
                SaidWord::Woken(moment) => Heard::Puller(PullerWord::Wake { moment }),
                SaidWord::PullUnanswered { moment, live } => {
                    Heard::Puller(PullerWord::Unanswered {
                        moment,
                        live,
                        drawn: self.draw_sleep()?,
                    })
                }
                SaidWord::LiveOpened {
                    binding,
                    missed,
                    moment,
                } => Heard::Live(LiveWord::Opened {
                    binding,
                    missed,
                    moment,
                }),
                SaidWord::LiveEnded(moment) => Heard::Live(LiveWord::Ended { moment }),
                SaidWord::LiveClosed(moment) => Heard::Live(LiveWord::Closed { moment }),
                SaidWord::Front(moment) => Heard::Presence(PresenceWord::Front { moment }),
                SaidWord::Behind => Heard::Presence(PresenceWord::Behind),
            };

            let instance = self.instance().clone();
            let prepared = self.replica.prepare(&heard, instance);
            *self.instance() = prepared.instance().clone();
            Ok(prepared.next().clone())
        })
    }

    fn draw_sleep(&self) -> Result<[u8; RequestWait::DRAWS], TurnError> {
        let drawn = self.entropy.draw(RequestWait::DRAWS);
        let drawn = drawn.and_then(|drawn| drawn.try_into().ok());
        drawn.ok_or(TurnError::LacksDraws {
            call: "prepare",
            draws: RequestWait::DRAWS,
        })
    }

    // One query, over the store and the instance as the last turn before it left them. It waits for no turn.
    pub fn read(&self, asked: AskedQuery) -> Result<Observed<Answer>, CallError<TurnError>> {
        let as_of = self.revision();
        let instance = self.instance().clone();
        let query = asked.query(instance);
        let answer = self.lane.read(|reader| reader.read(&self.replica, &query))?;

        Ok(Observed::new(answer, Watch::new(query.basis(), as_of)))
    }

    // A product's function that reads, over the store as the last turn before it left it, however many questions it asks. It waits for no turn.
    pub fn read_through<F: ReadingFunction>(
        &self,
        function: F,
    ) -> Result<Observed<F::Answer>, CallError<TurnError>> {
        let as_of = self.revision();
        self.lane.read(|reader| {
            let turn = reader.turn(&self.replica).map_err(TurnError::File)?;
            let instance = self.instance().clone();
            let mut store = LentStore::new(&turn, &self.kept_views, instance);
            let answered = function.run(&mut store);
            let watch = Watch::new(store.basis().clone(), as_of);

            let answer = store.settle(answered)?;
            Ok(Observed::new(answer, watch))
        })
    }

    // A product's function that writes, in one turn: the gate, the function over the store as it stands there, and the commit of the gesture it made. Where it made none, or a step before the commit failed, the store is left as it was.
    pub fn write_through<F: WritingFunction>(
        &self,
        plan: WritePlan,
        function: F,
    ) -> Result<Written<F::Answer>, CallError<TurnError>> {
        self.lane.write(|writer| {
            let turn = writer.turn(&self.replica).map_err(TurnError::File)?;

            let instance = self.instance().clone();
            let moment = plan.moment().clone();
            let gate = HeadQuery::new(plan.planned().cloned(), moment, instance.clone());
            let head = turn.read(&gate)?;

            let mut desk =
                WritingDesk::new(&turn, &self.kept_views, instance, head, &*self.entropy);
            let drafted = function.run(&mut desk);
            let (answer, gesture) = desk.settle(drafted)?.into_parts();
            let Some(gesture) = gesture else {
                return Ok(Written::new(answer, None));
            };

            let asked = AskedRequest::Commit {
                planned: plan.planned().cloned(),
                gesture,
                moment: plan.moment().clone(),
            };
            let settled = self.settle(turn, asked)?;
            Ok(Written::new(answer, Some(settled)))
        })
    }

    // A product's function that writes in several gestures, in one turn: the gate, the function over the store as its act so far would leave it, and the commit of the act. Where it staged none, or a step before the commit failed, the store is left as it was.
    pub fn act_through<F: ActingFunction>(
        &self,
        plan: WritePlan,
        hold: bool,
        function: F,
    ) -> Result<Acted<F::Answer>, CallError<TurnError>> {
        self.lane.write(|writer| {
            let turn = writer.turn(&self.replica).map_err(TurnError::File)?;

            let instance = self.instance().clone();
            let gate = HeadQuery::new(
                plan.planned().cloned(),
                plan.moment().clone(),
                instance.clone(),
            );
            let head = turn.read(&gate)?;

            // The act has its id from the start: what the function reads of its own gestures is what the commit writes.
            let Some(Minted::Gesture(gesture_id)) = self.entropy.mint(IdKind::Gesture) else {
                return Err(TurnError::LacksIds {
                    call: CommitAct::NAME,
                    kinds: vec![IdKind::Gesture],
                });
            };
            let planned = plan.planned().cloned();
            let act = Act::new(hold, Some(gesture_id));
            let moment = plan.moment().clone();
            let so_far = CommitAct::new(planned, act, instance.clone(), moment, None, Vec::new());

            let desk = WritingDesk::new(&turn, &self.kept_views, instance, head, &*self.entropy);
            let mut desk = ActingDesk::new(desk, ActSoFar::new(so_far, &*self.entropy));
            let answered = function.run(&mut desk);
            let (answer, commit_act) = match desk.settle(answered) {
                Ok(made) => made,
                Err(TurnError::ActRefused(refusal)) => return Ok(Acted::Refused(refusal)),
                Err(error) => return Err(error),
            };
            if commit_act.act().gestures().is_empty() {
                return Ok(Acted::Written(Written::new(answer, None)));
            }

            // With the bytes it was read through by, so its labels make the ids the function saw.
            let asked = AskedRequest::CommitAct {
                planned: plan.planned().cloned(),
                act: Box::new(commit_act.act().clone()),
                moment: plan.moment().clone(),
                draws: commit_act.draws().to_vec(),
            };
            let settled = self.settle(turn, asked)?;
            match settled.decided().answer() {
                Some(DecidedAnswer::Act(ActAnswer::Refused(refusal))) => {
                    Ok(Acted::Refused(refusal.clone()))
                }
                Some(_) | None => Ok(Acted::Written(Written::new(answer, Some(settled)))),
            }
        })
    }

    // Leaves nothing in the store's log of what the turns before removed, which whoever removed what must not stay on the phone asks for.
    pub fn empty_log(&self) -> Result<(), CallError<FileFault>> {
        self.lane.empty_log()
    }

    // The end of a turn: its one decision, over the instance as the turn before left it, adopted once the writes are in.
    fn settle(&self, turn: Turn<'_>, asked: AskedRequest) -> Result<Settled, TurnError> {
        let instance = self.instance().clone();
        let call = Call::new(asked.request(instance));
        let mut rounds = Rounds::new(call.request().name());
        let began_at = turn.begins_at()?;
        let turn = turn.with_products(&*self.products);
        let decided = turn.decide(call, &*self.entropy, &mut rounds)?;

        // Nothing else writes the file while a turn runs, so one that wrote is the next by the file's count.
        if !decided.writes().is_empty() {
            self.kept_views.settle(self.replica.registry(), began_at.next(), &decided);
        }
        if let Some(instance) = decided.instance() {
            *self.instance() = instance.clone();
        }
        // The lane lets one turn run at a time, so this one is the next.
        let before = self.turns.fetch_add(1, Ordering::AcqRel);
        Ok(Settled::new(decided, Revision::new(before + 1)))
    }

    // The last turn that is in. A reading takes it before its transaction begins, so it saw that turn at least.
    fn revision(&self) -> Revision {
        Revision::new(self.turns.load(Ordering::Acquire))
    }

    // Nothing that can fail runs under this lock, so a poisoned one holds what it held.
    fn instance(&self) -> MutexGuard<'_, Instance> {
        self.instance.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::panic::{self, AssertUnwindSafe};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;
    use std::{env, fs, thread};

    use rusqlite::Connection;
    use sync_conformance::probe::{PROBE_REGISTRY, load_probe_registry};
    use sync_conformance::scratch_folder::ScratchFolder;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, RecordId, ReplicaId, ScopeRef, TreeId};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_replica::call::{Query, Request};
    use sync_replica::clock::ClockReading;
    use sync_replica::decisions::lifecycle::sign_in::{SignInAnswer, SignInChoice};
    use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
    use sync_replica::decisions::seed_device::SeedDevice;
    use sync_replica::errors::{Malformed, MalformedReason, Refusal};
    use sync_replica::gestures::gesture::{Gesture, SaidChange};
    use sync_replica::identity::IdKind;
    use sync_replica::instance::open::OpenScope;
    use sync_replica::model::device::Device;
    use sync_replica::model::device_meta::CleanupToken;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::outcome::{CommitAnswer, DecidedAnswer};
    use sync_replica::queries::arguments::{ScopePart, ScopeType};
    use sync_replica::queries::device::DeviceQuery;
    use sync_replica::queries::room::RoomQuery;
    use sync_replica::queries::view::ViewQuery;
    use sync_replica::store::key::Handle;
    use sync_replica::views::view::{View, ViewKind};

    use super::*;
    use crate::entropy::SystemEntropy;
    use crate::errors::Stop;
    use crate::failing::FailingDisk;
    use crate::function::Drafted;
    use crate::killing::DoomedWrite;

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

    // A store of John Doe's, whose replica knows of one tree that it was not found.
    fn seeded_store(path: &Path) -> StoreFile {
        store_of_john_does(path, r#""known":{"tree/b_00000001":"not-found"}"#)
    }

    // One whose replica holds what is given beside its meta.
    fn store_of_john_does(path: &Path, held: &str) -> StoreFile {
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001",
            "meta":{{"forkGuard":"fg_00000000000000000000000000000001"}},"replicas":[{{
            "meta":{{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                    "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                    "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}},{held}}}]}}"#
        );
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

    // An engine started over such a store, whose guard its host kept, with a person before it.
    fn engine(file: StoreFile, entropy: Box<dyn Entropy>) -> Engine {
        let replica = Replica::new(load_probe_registry().unwrap());
        let guard = ForkGuard::new("fg_00000000000000000000000000000001");
        Engine::new(file, replica, entropy, Presence::new(true), Some(guard)).unwrap().0
    }

    // The device a store holds, read past its engine.
    fn stored(path: &Path) -> String {
        let replica = Replica::new(load_probe_registry().unwrap());
        let mut reader = StoreFile::new(path).open_reader().unwrap();
        let device = reader.read(&replica, &Query::Device(DeviceQuery::Stored));
        device.unwrap().canonical().into_string()
    }

    fn subscribe() -> AskedRequest {
        let tree = TreeId::new("b_00000001").unwrap();
        AskedRequest::Subscribe(OpenScope::Tree(tree))
    }

    // A gesture in the probe's own scope.
    fn gesture(changes: &str, opts: &str) -> Gesture<SaidChange> {
        let registry = load_probe_registry().unwrap();
        let [changes, opts] = [changes, opts].map(|part| Json::parse(part.as_bytes()).unwrap());
        let scope = Json::String("self/probe".into());
        Gesture::decode(&registry, Some(&scope), Some(&changes), Some(&opts)).unwrap()
    }

    fn commit(changes: &str, opts: &str) -> AskedRequest {
        AskedRequest::Commit {
            planned: Some(john_does()),
            gesture: Box::new(gesture(changes, opts)),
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

    fn answered(settled: Result<Settled, CallError<TurnError>>) -> String {
        let settled = settled.unwrap();
        settled.decided().answer().map(DecidedAnswer::canonical).unwrap().into_string()
    }

    // A phone's first launch, a wake-up with nobody there, and a store that came back from a backup, which carries no copy of the guard. Each id is minted from one draw, in the order the start names them.
    #[test]
    fn an_engine_starts_over_a_new_store_over_its_own_and_over_one_that_was_restored() {
        let folder = ScratchFolder::new("started").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        let started = |present: bool, guard_copy: Option<&ForkGuard>| {
            let (engine, started) = Engine::new(
                StoreFile::new(&path),
                Replica::new(load_probe_registry().unwrap()),
                Box::new(Arc::clone(&bytes)),
                Presence::new(present),
                guard_copy.cloned(),
            )
            .unwrap();
            let told = [
                started.answer().unwrap().canonical().into_string(),
                engine.instance().canonical().into_string(),
                started.events().iter().map(|event| event.canonical().into_string()).collect(),
            ];
            (told, started.next().keep_guard().cloned())
        };

        let (launched, guard) = started(true, None);
        let made = stored(&path);
        assert_eq!(
            launched,
            [
                r#"{"actor":"r_0123456789ab","reidentified":false}"#,
                r#"{"actor":"r_0123456789ab","open":{"held":[],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
                "",
            ]
        );
        assert_eq!(
            made,
            concat!(
                r#"{"active":"rp_123456789abcdef0123456789abcdef0","meta":{"forkGuard":"fg_23456789abcdef0123456789abcdef01"},"#,
                r#""replicas":[{"meta":{"ackThrough":0,"admittedHigh":"0:0:","authPaused":false,"hlc":{"counter":0,"ms":0},"#,
                r#""hlcHigh":"0:0:","nextN":1,"offsetSamples":[],"replica":"rp_123456789abcdef0123456789abcdef0","#,
                r#""serverEpoch":null,"serverOffsetMs":0,"state":"anon"}}]}"#
            )
        );
        let first_guard = ForkGuard::new("fg_23456789abcdef0123456789abcdef01");
        assert_eq!(guard, Some(first_guard.clone()));

        let (woken, guard) = started(false, Some(&first_guard));
        assert_eq!(
            woken,
            [
                r#"{"actor":"r_3456789abcde","reidentified":false}"#,
                r#"{"actor":"r_3456789abcde","open":{"held":[],"peers":[]},"presence":{"present":false},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
                "",
            ]
        );
        assert_eq!((stored(&path), guard), (made.clone(), None));

        let (restored, guard) = started(true, None);
        assert_eq!(
            restored,
            [
                r#"{"actor":"r_456789abcdef","reidentified":true}"#,
                r#"{"actor":"r_456789abcdef","open":{"held":[],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#,
                concat!(
                    r#"{"event":"activeReplicaChanged","previous":"rp_123456789abcdef0123456789abcdef0","#,
                    r#""replica":"rp_56789abcdef0123456789abcdef01234"}"#
                ),
            ]
        );
        let second_guard = ForkGuard::new("fg_6789abcdef0123456789abcdef012345");
        let renamed = made
            .replace(
                "rp_123456789abcdef0123456789abcdef0",
                "rp_56789abcdef0123456789abcdef01234",
            )
            .replace(first_guard.as_str(), second_guard.as_str());
        assert_eq!((stored(&path), guard), (renamed, Some(second_guard)));
    }

    #[test]
    fn a_start_whose_source_has_no_bytes_makes_no_engine_and_says_every_id_it_lacks() {
        let folder = ScratchFolder::new("not_started").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        bytes.empty.store(true, Ordering::Relaxed);

        let started = Engine::new(
            StoreFile::new(&path),
            Replica::new(load_probe_registry().unwrap()),
            Box::new(bytes),
            Presence::new(true),
            None,
        );

        let lacking = TurnError::LacksIds {
            call: "engineStart",
            kinds: vec![IdKind::Actor, IdKind::Replica, IdKind::ForkGuard],
        };
        assert_eq!(started.err(), Some(CallError::Failed(lacking)));
        assert_eq!(stored(&path), r#"{"replicas":[]}"#);
    }

    // What is still to come of a scope is told by its first pull and its checkpoint, and by what the engine holds open: a tree nobody opened is waited for by nobody. Signed out, nothing is to come.
    #[test]
    fn a_function_is_told_whether_all_of_a_scope_is_here_and_whether_it_caught_up() {
        struct Received(&'static str);

        impl ReadingFunction for Received {
            type Answer = (bool, bool);

            fn run(self, store: &mut LentStore<'_, '_>) -> Result<(bool, bool), TurnError> {
                let scope = ScopeRef::new(self.0).unwrap();
                Ok((store.is_whole(&scope)?, store.has_caught_up(&scope)?))
            }
        }

        let folder = ScratchFolder::new("received").unwrap();
        let started = |file: StoreFile| engine(file, Box::new(Arc::new(KnownBytes::default())));
        let received =
            |engine: &Engine, scope| *engine.read_through(Received(scope)).unwrap().answer();
        let pulled = |cursor: &str| {
            let cursors = format!(
                r#""cursors":{{"self/probe":{{"cursor":"{cursor}","digest":"617418f16c3b7b1c1b9c75a077405160ba5cc6945c7c780cbd6fd81b6bb0f1d8","booted":true}}}}"#
            );
            started(store_of_john_does(&folder.new_store(), &cursors))
        };

        let signed_out = started(StoreFile::new(&folder.new_store()));
        assert_eq!(received(&signed_out, "self/probe"), (true, true));

        let not_pulled = started(seeded_store(&folder.new_store()));
        assert_eq!(received(&not_pulled, "self/probe"), (false, false));
        assert_eq!(received(&not_pulled, "tree/b_00000001"), (true, false));
        not_pulled.decide(subscribe()).unwrap();
        assert_eq!(received(&not_pulled, "tree/b_00000001"), (false, false));

        // Pulled once, and behind since or not.
        let is_behind = pulled("eyJhIjoyLCJlIjoiZXAtMSIsIm0iOiJib290IiwicyI6Mn0");
        assert_eq!(received(&is_behind, "self/probe"), (true, false));
        let is_through = pulled("eyJlIjoiZXAtMSIsIm0iOiJsaXZlIiwicyI6Mn0");
        assert_eq!(received(&is_through, "self/probe"), (true, true));
    }

    #[test]
    fn an_instance_is_adopted_once_its_turn_has_committed() {
        let folder = ScratchFolder::new("adopted").unwrap();
        let path = folder.new_store();
        let stopped = engine(
            seeded_store(&path),
            Box::new(Arc::new(KnownBytes::default())),
        );
        let before = stored(&path);

        // What the turn deletes leaves a row that owes another, which SQLite asks after at the commit alone: every write is in, and the commit fails.
        let beside = Connection::open(&path).unwrap();
        let owing = "CREATE TABLE owner (id INTEGER PRIMARY KEY); \
                     CREATE TABLE owing (owner INTEGER REFERENCES owner (id) DEFERRABLE INITIALLY DEFERRED); \
                     CREATE TRIGGER owes AFTER DELETE ON body BEGIN INSERT INTO owing VALUES (1); END;";
        beside.execute_batch(owing).unwrap();
        let uncommitted = stopped.decide(subscribe()).unwrap_err();
        let held_after = stopped.instance().canonical().into_string();
        let stored_after = stored(&path);
        let later = stopped.read(AskedQuery::Subscriptions).unwrap_err();

        // The next engine begins from the file.
        beside.execute_batch("DROP TRIGGER owes").unwrap();
        let engine = engine(
            StoreFile::new(&path),
            Box::new(Arc::new(KnownBytes::default())),
        );
        engine.decide(subscribe()).unwrap();
        engine.decide(subscribe()).unwrap();
        let subscriptions = engine.read(AskedQuery::Subscriptions).unwrap().answer().canonical();
        let gate = engine.read(AskedQuery::Head {
            planned: Some(john_does()),
            moment: ClockReading::new(5000, 1000, "first boot"),
        });
        let head = gate.unwrap().answer().canonical();

        let fault = FileFault::Unsettled { code: 787 };
        assert_eq!(uncommitted, CallError::Unsettled(fault.clone()));
        assert_eq!(later, CallError::Stopped(Stop::Unsettled(fault)));
        assert_eq!(
            held_after,
            r#"{"actor":"r_0123456789ab","open":{"held":[],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":[]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
        );
        assert_eq!(stored_after, before);
        assert_eq!(
            engine.instance().canonical().as_str(),
            r#"{"actor":"r_0123456789ab","open":{"held":[{"holders":2,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":["tree/b_00000001","self/overlay/b_00000001"]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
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
        assert_ne!(stored(&path), before);
    }

    // A turn is stopped as it commits and again before its instance is adopted, and then another as it commits, while a third waits to begin.
    #[test]
    fn no_other_turn_begins_between_a_turns_beginning_and_the_adoption_of_its_instance() {
        let folder = ScratchFolder::new("adopting").unwrap();
        let engine = engine(
            seeded_store(&folder.new_store()),
            Box::new(Arc::new(KnownBytes::default())),
        );
        let (commits, committing) = mpsc::channel();
        let (go, goes_on) = mpsc::channel();
        let stop_at_commit = move || {
            commits.send(()).unwrap();
            goes_on.recv().unwrap();
            false
        };
        let hooked = engine.lane.write::<(), FileFault>(|writer| {
            writer.connection().commit_hook(Some(stop_at_commit)).unwrap();
            Ok(())
        });
        hooked.unwrap();

        let turn_runs = thread::scope(|scope| {
            scope.spawn(|| engine.decide(subscribe()).unwrap());
            committing.recv().unwrap();
            let instance = engine.instance();
            go.send(()).unwrap();
            thread::sleep(Duration::from_millis(50));
            let turn_runs = engine.lane.runs_a_turn();
            drop(instance);

            scope.spawn(|| engine.decide(subscribe()).unwrap());
            committing.recv().unwrap();
            scope.spawn(|| engine.decide(subscribe()).unwrap());
            thread::sleep(Duration::from_millis(50));
            go.send(()).unwrap();
            go.send(()).unwrap();
            turn_runs
        });

        assert!(turn_runs);
        assert_eq!(
            engine.instance().canonical().as_str(),
            r#"{"actor":"r_0123456789ab","open":{"held":[{"holders":3,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":["tree/b_00000001","self/overlay/b_00000001"]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
        );
    }

    #[test]
    fn a_gesture_is_handed_the_id_it_lacks_and_one_that_takes_none_draws_no_byte() {
        let folder = ScratchFolder::new("minted").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(seeded_store(&path), Box::new(Arc::clone(&bytes)));

        let minted = answered(engine.decide(create("card0001")));
        let named = commit(
            r#"[{"op":"create","t":"card","id":"card0002","f":{"title":"Small task"}}]"#,
            r#"{"gestureId":"First gesture"}"#,
        );
        let named = answered(engine.decide(named));
        let absent = r#"[{"op":"update","t":"card","id":"card0003","f":{"title":"No task"}}]"#;
        let refused = engine.decide(commit(absent, "{}")).unwrap_err();
        let draws = bytes.draws.load(Ordering::Relaxed);

        let before = stored(&path);
        bytes.empty.store(true, Ordering::Relaxed);
        let unminted = engine.decide(create("card0004")).unwrap_err();
        let after = stored(&path);

        assert_eq!(
            [minted, named],
            [
                r#"{"localIds":["g_123456789abcdefghijklmno/0"],"retired":[],"stamp":"5000:0:r_0123456789ab"}"#,
                r#"{"localIds":["First gesture/0"],"retired":[],"stamp":"5000:1:r_0123456789ab"}"#,
            ]
        );
        let absent = Refusal::Malformed(Malformed::at(MalformedReason::Absent, 0));
        assert_eq!(refused, CallError::Failed(TurnError::Refused(absent)));
        // The engine's own actor and the first gesture's id.
        assert_eq!(draws, 2);

        let lacking = TurnError::LacksIds {
            call: "commit",
            kinds: vec![IdKind::Gesture],
        };
        assert_eq!(unminted, CallError::Failed(lacking));
        assert_eq!(after, before);
    }

    // Two records whose types mint their ids: the bytes of both are drawn at once, and what each id was minted from stays the same through the rounds that follow.
    #[test]
    fn a_record_that_leaves_its_id_to_its_type_takes_one_of_the_engines_bytes() {
        let folder = ScratchFolder::new("drawn").unwrap();
        let bytes = Arc::new(KnownBytes::default());
        let path = folder.new_store();
        let engine = engine(seeded_store(&path), Box::new(Arc::clone(&bytes)));
        let two_records = r#"[{"op":"create","t":"run"},{"op":"create","t":"board"}]"#;

        engine.decide(commit(two_records, "{}")).unwrap();
        let draws = bytes.draws.load(Ordering::Relaxed);

        let before = stored(&path);
        bytes.empty.store(true, Ordering::Relaxed);
        let unminted = engine.decide(commit(two_records, "{}")).unwrap_err();
        let after = stored(&path);

        let scope = ScopeRef::new("self/probe").unwrap();
        let view = ViewQuery::new(ScopePart::Whole(scope), ViewKind::Drawn);
        let drawn = engine.read(AskedQuery::View(view)).unwrap().answer().canonical();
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
        assert_eq!(unminted, CallError::Failed(lacking));
        assert_eq!(after, before);
    }

    // Of 16 bytes for two boards the second eight mint an id that stands already, so eight more are drawn, and the first board keeps the id it had.
    #[test]
    fn the_bytes_a_commit_asks_for_again_follow_those_it_had() {
        let folder = ScratchFolder::new("drawn_again").unwrap();
        let engine = engine(
            seeded_store(&folder.new_store()),
            Box::new(Arc::new(KnownBytes::default())),
        );
        let standing = r#"[{"op":"create","t":"board","id":"b_9abcdef0"}]"#;
        engine.decide(commit(standing, r#"{"gestureId":"First gesture"}"#)).unwrap();

        let two_boards = r#"[{"op":"create","t":"board"},{"op":"create","t":"board"}]"#;
        engine.decide(commit(two_boards, "{}")).unwrap();

        let scope = ScopeRef::new("self/probe").unwrap();
        let view = ViewQuery::new(ScopePart::Whole(scope), ViewKind::Drawn);
        let view = engine.read(AskedQuery::View(view)).unwrap().answer().canonical();
        let view = Json::parse(view.as_str().as_bytes()).unwrap();
        assert_eq!(
            Canonical::new(view.get("visible").unwrap()).as_str(),
            r#"[["board","b_12345678"],["board","b_23456789"],["board","b_9abcdef0"]]"#
        );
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
        let binding =
            || engine.read(AskedQuery::Binding).map(|observed| observed.answer().canonical());

        // Its transaction is gone with its connection, and the next turn goes on from what the instance held.
        engine.decide(subscribe()).unwrap();
        let before = stored(&path);
        panics("card0001");
        let after = stored(&path);
        engine.decide(subscribe()).unwrap();
        assert_eq!(after, before);
        assert_eq!(
            engine.instance().canonical().as_str(),
            r#"{"actor":"r_0123456789ab","open":{"held":[{"holders":2,"scope":"tree/b_00000001"}],"peers":[]},"presence":{"present":true},"puller":{"asleep":false,"awaiting":[],"every":true,"faults":{"runs":[]},"joined":false,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0},"wanted":["tree/b_00000001","self/overlay/b_00000001"]},"sender":{"awaitsHello":true,"wait":{"afterSkew":false,"failures":0,"floor":0,"until":0}}}"#
        );

        // A turn has ended since, so this one is the first again. A reading between two does not part them, and hears of the second.
        panics("card0001");
        assert!(binding().is_ok());
        panics("card0001");
        let after = stored(&path);
        let stopped = CallError::Stopped(Stop::Panicked);
        assert_eq!(binding().unwrap_err(), stopped);
        assert_eq!(engine.decide(create("card0001")).unwrap_err(), stopped);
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
            beside
                .execute(
                    "UPDATE body SET value = CAST('Dear diary' AS BLOB) WHERE place > x'00'",
                    [],
                )
                .unwrap();
            engine
        };

        let by_a_turn = corrupt();
        let met = by_a_turn.decide(subscribe()).unwrap_err();
        let CallError::Failed(TurnError::Corrupt(error)) = met else {
            panic!("the turn ended otherwise: {met}");
        };
        let stopped = CallError::Stopped(Stop::Corrupt(error.clone()));
        assert_eq!(by_a_turn.read(AskedQuery::Binding).unwrap_err(), stopped);
        assert_eq!(by_a_turn.decide(subscribe()).unwrap_err(), stopped);
        assert_eq!(
            stopped.to_string(),
            "no call is taken any more: the store is corrupt: a ReplicaMeta body is not JSON at byte 0"
        );

        let by_a_reading = corrupt();
        let met = by_a_reading.read(AskedQuery::Binding).unwrap_err();
        assert_eq!(met, CallError::Failed(TurnError::Corrupt(error)));
        assert_eq!(by_a_reading.decide(subscribe()).unwrap_err(), stopped);
    }

    // What is known of the tree is torn, which the server tells again: no call is lost to it, and none after it is stopped.
    #[test]
    fn a_row_the_server_gives_again_stops_no_call_once_the_engine_forgot_its_scope() {
        let folder = ScratchFolder::new("forgotten").unwrap();
        let path = folder.new_store();
        let engine = engine(seeded_store(&path), Box::new(SystemEntropy));
        let beside = Connection::open(&path).unwrap();
        let known = "UPDATE body SET value = CAST('Dear diary' AS BLOB) WHERE place >= x'06' AND place < x'07'";
        assert_eq!(beside.execute(known, []).unwrap(), 1);

        let met = engine.read(AskedQuery::Subscriptions).unwrap_err();
        assert_eq!(engine.decide(subscribe()).unwrap_err(), met);
        assert_eq!(
            met.to_string(),
            "1 scopes are to be forgotten, for what does not decode of: KnownScope"
        );
        let CallError::Failed(TurnError::Forgets(unread)) = met else {
            panic!("the reading ended otherwise: {met}");
        };
        let moment = ClockReading::new(5000, 1000, "first boot");
        let forgotten = engine.decide(AskedRequest::Forget { unread, moment }).unwrap();

        let told =
            forgotten.decided().telemetry().iter().map(|word| word.canonical().into_string());
        assert_eq!(
            told.collect::<Vec<String>>(),
            [r#"{"event":"sync-undecodable","table":"KnownScope"}"#]
        );
        assert!(engine.decide(subscribe()).is_ok());
        assert_eq!(
            engine.read(AskedQuery::Subscriptions).unwrap().answer().canonical().as_str(),
            r#"["self/probe","tree/b_00000001","self/overlay/b_00000001"]"#
        );
    }

    // Each gesture creates two runs, whose type has no cap, and opens the tree once more, from two threads at a time, while a third reads.
    #[test]
    fn turns_of_two_threads_come_one_by_one_and_a_reading_beside_them_meets_each_whole() {
        let folder = ScratchFolder::new("threads").unwrap();
        let path = folder.new_store();
        let engine = engine(seeded_store(&path), Box::new(SystemEntropy));
        let drawn = || {
            let scope = ScopeRef::new("self/probe").unwrap();
            let view = ViewQuery::new(ScopePart::Whole(scope), ViewKind::Drawn);
            let (Answer::View(view), _) = engine.read(AskedQuery::View(view)).unwrap().into_parts()
            else {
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
        let instance = engine.instance().clone();
        let open = r#"{"held":[{"holders":80,"scope":"tree/b_00000001"}],"peers":[]}"#;
        assert_eq!(
            instance.canonical().as_str(),
            format!(
                r#"{{"actor":"{}","open":{open},"presence":{{"present":true}},"puller":{{"asleep":false,"awaiting":[],"every":true,"faults":{{"runs":[]}},"joined":false,"wait":{{"afterSkew":false,"failures":0,"floor":0,"until":0}},"wanted":["tree/b_00000001","self/overlay/b_00000001"]}},"sender":{{"awaitsHello":true,"wait":{{"afterSkew":false,"failures":0,"floor":0,"until":0}}}}}}"#,
                instance.actor().as_str()
            )
        );

        engine.empty_log().unwrap();
        assert_eq!(
            fs::metadata(path.with_extension("db-wal")).unwrap().len(),
            0
        );
    }

    // Its store holds one more device row than one turn keys, so the start takes two, and nobody is handed an engine before the last.
    #[test]
    fn an_engine_starts_over_the_store_of_an_older_build_once_it_is_keyed_whole() {
        let folder = ScratchFolder::new("keyed_again").unwrap();
        let path = folder.new_store();
        let older = fs::read_to_string(PROBE_REGISTRY).unwrap();
        let older = older.replace(r#""version": 6"#, r#""version": 5"#);
        let older = Registry::load(&Json::parse(older.as_bytes()).unwrap()).unwrap();
        let marks = || {
            let store = Connection::open(&path).unwrap();
            let marks = "SELECT CAST(value AS TEXT) FROM body WHERE value LIKE '%keyedFor%'";
            let mark: String = store.query_row(marks, [], |row| row.get(0)).unwrap();
            mark
        };

        let pictures: Vec<String> = (1..=17)
            .map(|place| format!(r#""picture:card{place:04}":"Picture {place}""#))
            .collect();
        let device = format!(
            r#"{{"active":"rp_00000000000000000000000000000001",
                "meta":{{"forkGuard":"fg_00000000000000000000000000000001"}},"replicas":[{{
                "meta":{{"replica":"rp_00000000000000000000000000000001","state":"anon","nextN":1,
                         "hlc":{{"ms":0,"counter":0}},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                         "offsetSamples":[],"serverEpoch":null,"ackThrough":0,"authPaused":false}},
                "device":{{"probe":{{{}}}}}}}]}}"#,
            pictures.join(",")
        );
        let device = Json::parse(device.as_bytes()).unwrap();
        let device = Device::decode(&device, &older).unwrap();
        let mut writer = StoreFile::new(&path).open_writer().unwrap();
        let older = Replica::new(older);
        let turn = writer.turn(&older).unwrap();
        let seed = Call::new(Request::SeedDevice(SeedDevice::new(device)));
        turn.decide(seed, &SystemEntropy, &mut Rounds::new("seedDevice")).unwrap();
        drop(writer);
        let before = (marks(), stored(&path));

        engine(StoreFile::new(&path), Box::new(SystemEntropy));

        let guard = r#""forkGuard":"fg_00000000000000000000000000000001""#;
        assert_eq!(before.0, format!(r#"{{{guard},"keyedFor":5}}"#));
        assert_eq!(marks(), format!(r#"{{{guard},"keyedFor":6}}"#));
        assert_eq!(stored(&path), before.1);
    }

    // An account leaves, another takes the work made while nobody was signed in, once the person said so, and what the first left is given up. Each screen draws from the replica that is the active one.
    #[test]
    fn an_account_leaves_and_another_takes_what_was_made_signed_out_by_a_persons_word() {
        let folder = ScratchFolder::new("accounts").unwrap();
        let path = folder.new_store();
        let engine = engine(
            seeded_store(&path),
            Box::new(Arc::new(KnownBytes::default())),
        );
        let binding =
            || engine.read(AskedQuery::Binding).unwrap().answer().canonical().into_string();
        let drawn = || {
            let whole = ScopePart::Whole(ScopeRef::new("self/probe").unwrap());
            let view = AskedQuery::View(ViewQuery::new(whole, ViewKind::Drawn));
            let view = engine.read(view).unwrap().answer().canonical().into_string();
            ["card0001", "card0002"].map(|card| view.contains(card))
        };
        let john_leaves = |choice: Option<SignOutChoice>| {
            let cleanup = Some(CleanupToken::new("cleanup-1"));
            let settled = engine.decide(AskedRequest::SignOut { choice, cleanup }).unwrap();
            settled.decided().answer().unwrap().canonical().into_string()
        };
        let owed =
            || engine.read(AskedQuery::CleanupOwed).unwrap().answer().canonical().into_string();
        let jane_comes = |answers: BTreeMap<ProductName, SignInAnswer>| {
            let settled = engine.decide(AskedRequest::SignIn {
                account: AccountId::new("Jane Roe").unwrap(),
                holds_records: BTreeSet::from([ProductName::new("probe").unwrap()]),
                answers,
                asks: true,
            });
            settled.unwrap().decided().answer().unwrap().canonical().into_string()
        };

        engine.decide(create("card0001")).unwrap();
        engine.decide(AskedRequest::ReleaseAll).unwrap();
        let entry = r#""counted":["g_123456789abcdefghijklmno/0"]"#;
        assert_eq!(drawn(), [true, false]);
        assert_eq!(
            john_leaves(None),
            format!(r#"{{"complete":false,{entry},"ready":1,"sent":0,"unsent":1}}"#)
        );
        let asked = engine.decide(AskedRequest::SignOut {
            choice: None,
            cleanup: None,
        });
        let asked = asked.unwrap();
        let Some(DecidedAnswer::SignedOut(asked)) = asked.decided().answer() else {
            panic!("it does not say what a sign-out would ask");
        };
        assert_eq!((asked.work().queued(), asked.work().refused()), (1, 0));
        assert_eq!(owed(), "null");
        assert_eq!(
            john_leaves(Some(SignOutChoice::Keep)),
            format!(r#"{{"complete":true,{entry},"ready":1,"sent":0,"unsent":1}}"#)
        );
        assert_eq!(drawn(), [false, false]);

        let cleared = AskedRequest::ClearCleanup(CleanupToken::new("cleanup-1"));
        assert_eq!(owed(), r#"{"account":"John Doe","token":"cleanup-1"}"#);
        engine.decide(cleared).unwrap();
        assert_eq!(owed(), "null");

        let nobodys = binding();
        assert_eq!(
            nobodys,
            r#"{"handle":"rp_23456789abcdef0123456789abcdef01"}"#
        );

        let nobodys = Binding::decode(&Json::parse(nobodys.as_bytes()).unwrap()).unwrap();
        engine
            .decide(AskedRequest::Commit {
                planned: Some(nobodys),
                gesture: Box::new(gesture(
                    r#"[{"op":"create","t":"card","id":"card0002","f":{"title":"Small task"}}]"#,
                    "{}",
                )),
                moment: ClockReading::new(6000, 2000, "first boot"),
            })
            .unwrap();
        let due = r#""due":[{"count":{"card":1},"counted":["g_3456789abcdefghijklmnopq/0"],"kind":"signed-out","product":"probe"}]"#;
        assert_eq!(
            jane_comes(BTreeMap::new()),
            format!(r#"{{"complete":false,{due}}}"#)
        );
        assert_eq!(drawn(), [false, true]);

        let probe = ProductName::new("probe").unwrap();
        let asked = engine.decide(AskedRequest::AskSignIn {
            holds_records: BTreeSet::from([probe.clone()]),
        });
        let asked = asked.unwrap();
        let Some(DecidedAnswer::SignedIn(asked)) = asked.decided().answer() else {
            panic!("it does not say what a sign-in would ask");
        };
        let counts = asked.due().iter().map(|work| work.count().by_type().clone());
        assert_eq!(
            counts.collect::<Vec<_>>(),
            [BTreeMap::from([("card".into(), 1)])]
        );

        let add = SignInAnswer::new(SignInChoice::Add, None);
        assert_eq!(
            jane_comes(BTreeMap::from([(probe, add)])),
            format!(r#"{{"complete":true,{due}}}"#)
        );
        assert_eq!(
            binding(),
            r#"{"account":"Jane Roe","handle":"rp_23456789abcdef0123456789abcdef01"}"#
        );
        assert_eq!(drawn(), [false, true]);

        let johns = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        assert!(stored(&path).contains("card0001"));
        engine.decide(AskedRequest::DiscardUnsent(johns)).unwrap();
        assert!(!stored(&path).contains("card0001"));
        assert_eq!(drawn(), [false, true]);
    }

    #[test]
    #[ignore = "its disk fails and it waits to be killed: the test below runs it, in processes of its own"]
    fn a_gesture_whose_commit_fails_and_that_waits_to_be_killed() {
        let doomed = DoomedWrite::new();
        let disk = FailingDisk::new(doomed.store());
        let engine = engine(StoreFile::new(doomed.store()), Box::new(SystemEntropy));
        engine.decide(create("card0001")).unwrap();

        match env::var("SYNC_ROOM") {
            Ok(room) => disk.end_log_at(disk.log_size() + room.parse::<u64>().unwrap()),
            Err(_) => disk.fail_syncs(),
        }
        let met = engine.decide(create("card0002")).unwrap_err();
        println!("\nmet: {met}");
        match engine.read(AskedQuery::Binding) {
            Ok(_) => println!("later: answered"),
            Err(error) => println!("later: {error}"),
        }
        DoomedWrite::wait();
    }

    #[test]
    fn after_a_death_a_gesture_that_found_no_room_is_gone_and_one_that_was_not_synced_stands() {
        let folder = ScratchFolder::new("died").unwrap();
        let waiting = "engine::tests::a_gesture_whose_commit_fails_and_that_waits_to_be_killed";
        let died = |room: Option<&str>| {
            let path = folder.new_store();
            seeded_store(&path);
            let mut gesture = FailingDisk::command(waiting, &folder);
            gesture.env("SYNC_KILLED_STORE", &path).env("SYNC_KILLED_AT", "0");
            gesture.envs(room.map(|room| ("SYNC_ROOM", room)));
            let said = DoomedWrite::kill(&mut gesture);
            FailingDisk::new(&path).mend();

            let next = engine(StoreFile::new(&path), Box::new(SystemEntropy));
            next.decide(create("card0003")).unwrap();
            let stored = stored(&path);
            let cards = ["card0001", "card0002", "card0003"];
            let stand = cards.into_iter().filter(|card| stored.contains(card));
            (
                said[said.len() - 2..].join("\n"),
                stand.collect::<Vec<&str>>().join(" "),
            )
        };

        let no_room = "met: the file has no room (SQLite's 13)\nlater: answered";
        assert_eq!(
            died(Some("5000")),
            (no_room.into(), "card0001 card0003".into())
        );

        let unsettled = "it is not known whether this was written: the commit failed (SQLite's 1034), \
                         and the file has to be opened again and asked";
        let unsettled = format!("met: {unsettled}\nlater: no call is taken any more: {unsettled}");
        assert_eq!(died(None), (unsettled, "card0001 card0002 card0003".into()));
    }

    #[test]
    #[ignore = "its disk fails: the test below runs it, in a process of its own"]
    fn gestures_behind_one_that_was_not_synced() {
        let folder = ScratchFolder::new("behind_unsynced_gesture").unwrap();
        let path = folder.new_store();
        seeded_store(&path);
        let disk = FailingDisk::new(&path);
        disk.keep_apart_what_reaches_it();
        // The probe has no cap on runs.
        let create_run = |number: i32| {
            let create = format!(
                r#"[{{"op":"create","t":"run","id":"run0000{number}","f":{{"label":"Big task"}}}}]"#
            );
            commit(&create, "{}")
        };

        let stopped = engine(StoreFile::new(&path), Box::new(SystemEntropy));
        stopped.decide(create("card0001")).unwrap();
        disk.fail_next_sync();
        stopped.decide(create_run(0)).unwrap_err();
        drop(stopped);

        let next = engine(StoreFile::new(&path), Box::new(SystemEntropy));
        for number in 1..=9 {
            next.decide(create_run(number)).unwrap();
        }
        let after_a_cut = stored(&disk.as_after_a_cut(&folder));
        let stand = (0..=9).filter(|run| after_a_cut.contains(&format!("run0000{run}")));

        assert_eq!(stand.collect::<Vec<i32>>(), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(after_a_cut, stored(&path));
    }

    #[test]
    fn gestures_behind_one_that_an_opening_showed_stand_after_a_cut_of_the_power() {
        let folder = ScratchFolder::new("runs_behind_unsynced_gesture").unwrap();
        FailingDisk::run(
            "engine::tests::gestures_behind_one_that_was_not_synced",
            &folder,
        );
    }

    // John Doe adds a card where there is room for one, and hears whether there was.
    struct AddCard;

    impl WritingFunction for AddCard {
        type Answer = bool;

        fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<bool>, TurnError> {
            let scope = ScopeRef::new("self/probe").unwrap();
            let card = ScopeType::new(desk.store().registry(), scope, "card")?;
            let room = desk.store().read(&RoomQuery::new(card.clone())?)?;
            if room.used() == room.cap() {
                return Ok(Drafted::new(false, None));
            }

            let id = desk.mint_record_id(card)?.text().unwrap();
            let gesture = gesture(
                &format!(r#"[{{"op":"create","t":"card","id":"{id}"}}]"#),
                "{}",
            );
            Ok(Drafted::new(true, Some(gesture)))
        }
    }

    fn plan() -> WritePlan {
        WritePlan::new(
            Some(john_does()),
            ClockReading::new(5000, 1000, "first boot"),
        )
    }

    // Eight at once, over a type that has room for three. Were the count read before the turn, more than three would find room, and the commit would refuse them.
    #[test]
    fn what_a_writing_function_read_still_holds_when_its_gesture_is_committed() {
        let folder = ScratchFolder::new("room_for_three").unwrap();
        let engine = engine(seeded_store(&folder.new_store()), Box::new(SystemEntropy));

        let written: Vec<Written<bool>> = thread::scope(|scope| {
            let writers: Vec<_> =
                (0..8).map(|_| scope.spawn(|| engine.write_through(plan(), AddCard))).collect();
            writers.into_iter().map(|writer| writer.join().unwrap().unwrap()).collect()
        });

        let added = written.iter().filter(|written| *written.answer()).count();
        let committed = written.iter().filter_map(Written::settled).filter(|settled| {
            matches!(
                settled.decided().answer(),
                Some(DecidedAnswer::Commit(CommitAnswer::Committed { .. }))
            )
        });
        assert_eq!((added, committed.count()), (3, 3));
    }

    // The first two draws are the same eight bytes, so the second board's would mint the first one's id, and eight more are drawn.
    #[test]
    fn a_writing_function_is_given_no_id_twice() {
        struct SameBytesTwice(AtomicU8);

        impl Entropy for SameBytesTwice {
            fn draw(&self, count: usize) -> Option<Vec<u8>> {
                let draws = self.0.fetch_add(1, Ordering::Relaxed);
                Some(vec![draws / 2; count])
            }
        }

        struct TwoBoards;

        impl WritingFunction for TwoBoards {
            type Answer = Vec<Box<str>>;

            fn run(
                self,
                desk: &mut WritingDesk<'_, '_>,
            ) -> Result<Drafted<Vec<Box<str>>>, TurnError> {
                let scope = ScopeRef::new("self/probe").unwrap();
                let board = ScopeType::new(desk.store().registry(), scope, "board")?;
                let first = desk.mint_record_id(board.clone())?;
                let second = desk.mint_record_id(board)?;

                let ids = [first, second].iter().filter_map(RecordId::text).collect();
                Ok(Drafted::new(ids, None))
            }
        }

        let folder = ScratchFolder::new("two_boards").unwrap();
        let path = folder.new_store();
        let engine = engine(
            seeded_store(&path),
            Box::new(SameBytesTwice(AtomicU8::new(1))),
        );
        let before = stored(&path);

        let written = engine.write_through(plan(), TwoBoards).unwrap();

        // It made no gesture, so nothing was written for it.
        let ids: Vec<&str> = written.answer().iter().map(|id| &**id).collect();
        assert_eq!(ids, ["b_11111111", "b_22222222"]);
        assert!(written.settled().is_none());
        assert_eq!(stored(&path), before);
    }

    // The turn does not commit beside a question that failed, nor run a function whose gate is shut.
    #[test]
    fn a_write_whose_reading_failed_or_whose_binding_is_gone_leaves_the_store_as_it_was() {
        struct NeverRun;

        impl WritingFunction for NeverRun {
            type Answer = ();

            fn run(self, _: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
                unreachable!("the gate is shut")
            }
        }

        // It asks for an id after the source has run dry, and goes on without one.
        struct GoesOn;

        impl WritingFunction for GoesOn {
            type Answer = ();

            fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
                let scope = ScopeRef::new("self/probe").unwrap();
                let board = ScopeType::new(desk.store().registry(), scope, "board")?;
                let _ignored = desk.mint_record_id(board);

                let create = r#"[{"op":"create","t":"card","id":"big_task"}]"#;
                Ok(Drafted::new(
                    (),
                    Some(gesture(create, r#"{"gestureId":"Big gesture"}"#)),
                ))
            }
        }

        let folder = ScratchFolder::new("left_alone").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(seeded_store(&path), Box::new(Arc::clone(&bytes)));
        let before = stored(&path);

        bytes.empty.store(true, Ordering::Relaxed);
        let without_an_id = engine.write_through(plan(), GoesOn).unwrap_err();
        let signed_out = WritePlan::new(None, ClockReading::new(5000, 1000, "first boot"));
        let under_no_binding = engine.write_through(signed_out, NeverRun).unwrap_err();

        let lacking = TurnError::LacksDraws {
            call: "recordId",
            draws: 8,
        };
        assert_eq!(without_an_id, CallError::Failed(lacking));
        let refused = TurnError::Refused(Refusal::ReplicaChanged);
        assert_eq!(under_no_binding, CallError::Failed(refused));
        assert_eq!(stored(&path), before);
    }

    // A card is written between its two questions, by a turn that does not wait for it.
    #[test]
    fn a_reading_function_reads_one_state_of_the_store() {
        struct RoomTwice<'e>(&'e Engine);

        impl ReadingFunction for RoomTwice<'_> {
            type Answer = [u64; 2];

            fn run(self, store: &mut LentStore<'_, '_>) -> Result<[u64; 2], TurnError> {
                let scope = ScopeRef::new("self/probe").unwrap();
                let room = RoomQuery::new(ScopeType::new(store.registry(), scope, "card")?)?;

                let before = store.read(&room)?.used();
                self.0.decide(create("big_task")).unwrap();
                let after = store.read(&room)?.used();
                Ok([before, after])
            }
        }

        let folder = ScratchFolder::new("one_state").unwrap();
        let engine = engine(seeded_store(&folder.new_store()), Box::new(SystemEntropy));

        assert_eq!(
            engine.read_through(RoomTwice(&engine)).unwrap().answer(),
            &[0, 0]
        );
    }

    // A card is written while the first reading still runs, so its answer is old before anybody has it. A reading begun after that turn has seen it, and only the next one outdates it.
    #[test]
    fn an_answer_is_outdated_by_each_later_turn_that_moved_what_it_was_made_from() {
        struct CardsDuringATurn<'e>(&'e Engine);

        impl ReadingFunction for CardsDuringATurn<'_> {
            type Answer = Settled;

            fn run(self, store: &mut LentStore<'_, '_>) -> Result<Settled, TurnError> {
                store.read(&view_of("card"))?;
                Ok(self.0.decide(create("first_task")).unwrap())
            }
        }

        fn view_of(type_name: &str) -> ViewQuery {
            let registry = load_probe_registry().unwrap();
            let scope = ScopeRef::new("self/probe").unwrap();
            let of_type = ScopeType::new(&registry, scope, type_name).unwrap();
            ViewQuery::new(ScopePart::OneType(of_type), ViewKind::Drawn)
        }

        let folder = ScratchFolder::new("outdated").unwrap();
        let engine = engine(seeded_store(&folder.new_store()), Box::new(SystemEntropy));
        let asked = |type_name: &str| {
            let observed = engine.read(AskedQuery::View(view_of(type_name))).unwrap();
            observed.watch().clone()
        };

        let boards = asked("board");
        let (first, during) = engine.read_through(CardsDuringATurn(&engine)).unwrap().into_parts();
        let after = asked("card");
        let second = engine.decide(create("second_task")).unwrap();

        let outdated =
            |settled: &Settled| [&boards, &during, &after].map(|watch| settled.outdates(watch));
        assert_eq!(outdated(&first), [false, true, false]);
        assert_eq!(outdated(&second), [false, true, true]);
    }

    // What is drawn is one value until something it draws moves. A turn of this engine, of another process, one that panicked, the second in a row and the next engine each leave it what the whole scope then reads as.
    #[test]
    fn a_view_is_kept_until_its_records_move_and_is_never_old() {
        struct Drawn(&'static str);

        impl ReadingFunction for Drawn {
            type Answer = (Arc<View>, View);

            fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
                let part = |store: &LentStore<'_, '_>| {
                    let scope = ScopeRef::new("self/probe").unwrap();
                    ScopePart::OneType(ScopeType::new(store.registry(), scope, self.0).unwrap())
                };

                let kept = store.drawn(part(store))?;
                let fresh = store.read(&ViewQuery::new(part(store), ViewKind::Drawn))?;
                Ok((kept, fresh))
            }
        }

        let folder = ScratchFolder::new("kept").unwrap();
        let path = folder.new_store();
        let bytes = Arc::new(KnownBytes::default());
        let engine = engine(seeded_store(&path), Box::new(Arc::clone(&bytes)));
        let drawn = |engine: &Engine, type_name: &'static str| {
            let (kept, fresh) = engine.read_through(Drawn(type_name)).unwrap().into_parts().0;
            assert_eq!(*kept, fresh);
            kept
        };
        let a_run = r#"[{"op":"create","t":"run","id":"lost_run","f":{"startedAt":1000}}]"#;
        let panics = || {
            bytes.panics.store(true, Ordering::Relaxed);
            let caught =
                panic::catch_unwind(AssertUnwindSafe(|| engine.decide(commit(a_run, "{}"))));
            bytes.panics.store(false, Ordering::Relaxed);
            assert!(caught.is_err());
        };

        let boards = drawn(&engine, "board");
        let cards = drawn(&engine, "card");
        engine.decide(create("first_task")).unwrap();
        assert!(Arc::ptr_eq(&boards, &drawn(&engine, "board")));
        assert_eq!(cards.records().len(), 0);
        assert_eq!(drawn(&engine, "card").records().len(), 1);

        let beside = super::tests::engine(StoreFile::new(&path), Box::new(SystemEntropy));
        beside.decide(create("second_task")).unwrap();
        assert_eq!(drawn(&engine, "card").records().len(), 2);

        panics();
        assert_eq!(drawn(&engine, "card").records().len(), 2);
        engine.decide(create("third_task")).unwrap();
        assert_eq!(drawn(&engine, "card").records().len(), 3);

        panics();
        panics();
        let stopped = engine.read_through(Drawn("card")).map(|_| ()).unwrap_err();
        assert_eq!(stopped, CallError::Stopped(Stop::Panicked));
        let next = super::tests::engine(StoreFile::new(&path), Box::new(SystemEntropy));
        assert_eq!(drawn(&next, "card").records().len(), 3);
    }
}
