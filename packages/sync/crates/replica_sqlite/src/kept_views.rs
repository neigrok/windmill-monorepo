use std::mem;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sync_core::declarations::registry::Registry;
use sync_replica::outcome::Decided;
use sync_replica::queries::arguments::ScopePart;
use sync_replica::queries::kept_view::KeptView;

use crate::port::FileTurn;

// The views an engine keeps between its calls, so that a screen which asks again after a turn reads what the turn moved and not every record it draws. Each stands at a turn of the file, as the file itself counts them, and is handed to a reading of that same turn alone: one that missed a turn, whoever wrote it, is of no use and is read whole again.
#[derive(Default)]
pub(crate) struct KeptViews {
    // The one asked for last stands last. Locked for a moment and never through a reading.
    views: Mutex<Vec<(FileTurn, KeptView)>>,
}

impl KeptViews {
    // What a screen and the one behind it draw from: a scope and what its owner set over it, of each.
    const MOST: usize = 4;

    // Takes the view of a part out where it stands at this turn. A reading that brings it up to date puts it back, and one beside it reads its own.
    pub fn take(&self, of: &ScopePart, at: FileTurn) -> Option<KeptView> {
        let mut views = self.views();
        let place = views.iter().position(|(stands_at, kept)| *stands_at == at && kept.is_of(of));

        place.map(|place| views.remove(place).1)
    }

    // Keeps a view as it was read at a turn, unless one of the same part was read later, and lets go of the one asked for longest ago where they are too many.
    pub fn keep(&self, of: &ScopePart, at: FileTurn, kept: KeptView) {
        let mut views = self.views();
        if views.iter().any(|(stands_at, other)| *stands_at > at && other.is_of(of)) {
            return;
        }

        views.retain(|(_, other)| !other.is_of(of));
        views.push((at, kept));
        if views.len() > Self::MOST {
            views.remove(0);
        }
    }

    // Tells each view what the turn that ended at `at` moved. One that a reading brought past that turn already has seen it, and one that did not hear of the turn before is let go.
    pub fn settle(&self, registry: &Registry, at: FileTurn, decided: &Decided) {
        let mut views = self.views();

        let told = mem::take(&mut *views).into_iter().filter_map(|(stands_at, kept)| {
            if stands_at >= at {
                return Some((stands_at, kept));
            }
            if stands_at.next() != at {
                return None;
            }
            Some((at, kept.after(registry, decided)?))
        });
        *views = told.collect();
    }

    // A call that panicked under this lock left fewer views, each still at its turn.
    fn views(&self) -> MutexGuard<'_, Vec<(FileTurn, KeptView)>> {
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::thread;

    use sync_conformance::probe::load_probe_registry;
    use sync_conformance::scratch_folder::ScratchFolder;
    use sync_core::id::{AccountId, GestureId, RecordId, ReplicaId, ScopeRef};
    use sync_core::json::Json;
    use sync_core::stamp::Actor;
    use sync_replica::call::{Call, Request};
    use sync_replica::clock::ClockReading;
    use sync_replica::decisions::commit::Commit;
    use sync_replica::decisions::holds::release_due::ReleaseDue;
    use sync_replica::decisions::holds::undo::Undo;
    use sync_replica::decisions::lifecycle::sign_out::{SignOut, SignOutChoice};
    use sync_replica::decisions::seed_device::SeedDevice;
    use sync_replica::gestures::gesture::Gesture;
    use sync_replica::instance::actor::EngineActor;
    use sync_replica::instance::value::Instance;
    use sync_replica::model::device::Device;
    use sync_replica::model::references::RecordName;
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::queries::arguments::{ScopeNames, ScopeType};
    use sync_replica::queries::view::ViewQuery;
    use sync_replica::replica::Replica;
    use sync_replica::rounds::Rounds;
    use sync_replica::store::key::Handle;
    use sync_replica::views::view::{View, ViewKind};

    use super::*;
    use crate::connections::{Reader, Writer};
    use crate::entropy::SystemEntropy;
    use crate::errors::TurnError;
    use crate::file::StoreFile;
    use crate::function::LentStore;
    use crate::turn::Turn;

    // One sequence of draws on every machine (SplitMix64).
    struct Draws(u64);

    impl Draws {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (mixed ^ (mixed >> 31)) % bound
        }
    }

    // A store of John Doe's and the views kept over it, with every request that writes, those no engine is asked for yet too.
    struct Phone {
        file: StoreFile,
        replica: Replica,
        writer: Writer,
        reader: Reader,
        kept_views: KeptViews,
        moment: u64,
        gestures: u64,
    }

    impl Phone {
        fn new(folder: &ScratchFolder) -> Self {
            let device = r#"{"active":"rp_00000000000000000000000000000001",
                "meta":{"forkGuard":"fg_00000000000000000000000000000001"},"replicas":[{
                "meta":{"replica":"rp_00000000000000000000000000000001","state":"bound","account":"John Doe","nextN":1,
                        "hlc":{"ms":0,"counter":0},"hlcHigh":"0:0:","admittedHigh":"0:0:","serverOffsetMs":0,
                        "offsetSamples":[],"serverEpoch":"ep-1","ackThrough":0,"authPaused":false}}]}"#;
            let replica = Replica::new(load_probe_registry().unwrap());
            let device = Json::parse(device.as_bytes()).unwrap();
            let device = Device::decode(&device, replica.registry()).unwrap();

            let file = StoreFile::new(&folder.new_store());
            let writer = file.open_writer().unwrap();
            let reader = file.open_reader().unwrap();
            let mut phone = Self {
                file,
                replica,
                writer,
                reader,
                kept_views: KeptViews::default(),
                moment: 5000,
                gestures: 0,
            };
            phone.decide(Request::SeedDevice(SeedDevice::new(device)), true).unwrap();
            phone
        }

        // One turn, of which the kept views are told, or not where another process wrote it.
        fn decide(&mut self, request: Request, told: bool) -> Result<(), TurnError> {
            let turn = self.writer.turn(&self.replica).unwrap();
            let began_at = turn.begins_at().unwrap();
            let mut rounds = Rounds::new(request.name());
            let decided = turn.decide(Call::new(request), &SystemEntropy, &mut rounds)?;

            if told && !decided.writes().is_empty() {
                self.kept_views.settle(self.replica.registry(), began_at.next(), &decided);
            }
            Ok(())
        }

        fn commit(&mut self, changes: &str, hold: bool) -> Request {
            self.gestures += 1;
            let opts = format!(
                r#"{{"gestureId":"gesture_{}","hold":{hold}}}"#,
                self.gestures
            );
            let [changes, opts] =
                [changes, &opts].map(|part| Json::parse(part.as_bytes()).unwrap());
            let scope = Json::String("self/probe".into());
            let registry = self.replica.registry();
            let gesture = Gesture::decode(registry, Some(&scope), Some(&changes), Some(&opts));

            let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
            let account = AccountId::new("John Doe").unwrap();
            let planned = Binding::new(Handle::new(&replica), Some(account));
            let instance =
                Instance::new(EngineActor::new(Actor::new("r_aaaaaaaaaaaa").unwrap()).unwrap());
            Request::Commit(Box::new(Commit::new(
                Some(planned),
                gesture.unwrap(),
                instance,
                self.moment(),
                None,
                Vec::new(),
            )))
        }

        fn moment(&self) -> ClockReading {
            ClockReading::new(self.moment, self.moment, "first boot")
        }

        // Holds each part a screen may ask for, as it is kept, to a reading of the whole of it in the same turn.
        fn assert_kept_is_fresh(turn: &Turn<'_>, kept_views: &KeptViews, after: &str) {
            let scope = ScopeRef::new("self/probe").unwrap();
            let runs = ScopeType::new(turn.registry(), scope.clone(), "run").unwrap();
            let named = [0, 1].map(|id| RecordName::new("run", RecordId::named(&run(id))));
            let parts = || {
                [
                    ScopePart::Whole(scope.clone()),
                    ScopePart::OneType(runs.clone()),
                    ScopePart::Named(ScopeNames::new(
                        scope.clone(),
                        BTreeSet::from(named.clone()),
                    )),
                ]
            };

            for (kept, whole) in parts().into_iter().zip(parts()) {
                let kept = LentStore::new(turn, kept_views, unopened()).drawn(kept).unwrap();
                let fresh = turn.read(&ViewQuery::new(whole, ViewKind::Drawn)).unwrap();
                assert_eq!(*kept, fresh, "after {after}");
            }
        }
    }

    fn unopened() -> Instance {
        Instance::new(EngineActor::new(Actor::new("r_bbbbbbbbbbbb").unwrap()).unwrap())
    }

    fn run(id: u64) -> String {
        format!("run_{id:05}")
    }

    fn whole_scope(turn: &Turn<'_>, kept_views: &KeptViews) -> Arc<View> {
        let whole = ScopePart::Whole(ScopeRef::new("self/probe").unwrap());
        LentStore::new(turn, kept_views, unopened()).drawn(whole).unwrap()
    }

    // It waits for no later reading, which may never come.
    #[test]
    fn what_is_erased_leaves_the_kept_views_with_its_turn_and_all_of_it_with_its_person() {
        let folder = ScratchFolder::new("kept_views_erased").unwrap();
        let mut phone = Phone::new(&folder);
        let kept_words = |phone: &Phone| {
            let kept = format!("{:?}", phone.kept_views.views());
            ["Private words", "Small task"].map(|words| kept.contains(words))
        };

        let [erased, left] = [run(0), run(1)];
        let made = format!(
            r#"[{{"op":"create","t":"run","id":"{erased}","f":{{"startedAt":1000,"label":"Private words"}}}},{{"op":"create","t":"run","id":"{left}","f":{{"startedAt":1000,"label":"Small task"}}}}]"#
        );
        let made = phone.commit(&made, false);
        phone.decide(made, true).unwrap();
        whole_scope(
            &phone.reader.turn(&phone.replica).unwrap(),
            &phone.kept_views,
        );
        assert_eq!(kept_words(&phone), [true, true]);

        let erasing =
            format!(r#"[{{"op":"update","t":"run","id":"{erased}","f":{{"label":null}}}}]"#);
        let erasing = phone.commit(&erasing, false);
        phone.decide(erasing, true).unwrap();
        assert_eq!(kept_words(&phone), [false, true]);

        let leaving = SignOut::new(Some(SignOutChoice::Keep), None);
        phone.decide(Request::SignOut(leaving), true).unwrap();
        assert!(phone.kept_views.views().is_empty());
    }

    // Gestures held and not, holds undone and run out, turns of another process, turns that end without their commit, a new start, and readings that began before a turn and ask after it.
    #[test]
    fn a_kept_view_is_what_a_reading_of_the_whole_answers_after_any_turns() {
        let play = |seed: u64| {
            let folder = ScratchFolder::new(&format!("kept_views_{seed}")).unwrap();
            let mut phone = Phone::new(&folder);
            let mut draws = Draws(seed);
            let mut written = 0;

            for step in 0..120 {
                phone.moment += draws.below(4000);
                let id = run(draws.below(12));
                let day = 10 + draws.below(8);
                let changes = match draws.below(7) {
                    0 | 1 => format!(
                        r#"[{{"op":"create","t":"run","id":"{id}","f":{{"startedAt":1000,"label":"Run {step}"}}}}]"#
                    ),
                    2 => format!(
                        r#"[{{"op":"update","t":"run","id":"{id}","f":{{"label":"Run {step}"}}}}]"#
                    ),
                    3 => format!(r#"[{{"op":"delete","t":"run","id":"{id}"}}]"#),
                    4 => format!(
                        r#"[{{"op":"create","t":"lap","id":"lap_{step:05}","f":{{"runId":"{id}","at":1000}}}}]"#
                    ),
                    5 => format!(
                        r#"[{{"op":"put","t":"day","id":"2030-01-{day}","present":true,"f":{{"score":{}}}}}]"#,
                        step % 10
                    ),
                    _ => format!(
                        r#"[{{"op":"create","t":"run","id":"new_{step:05}","f":{{"startedAt":1000}}}},{{"op":"update","t":"run","id":"{id}","f":{{"label":null}}}}]"#
                    ),
                };

                let hold = draws.below(2) == 0;
                let what = draws.below(12);
                let (request, told) = match what {
                    0 | 1 => {
                        let gesture = 1 + phone.gestures.saturating_sub(draws.below(4));
                        let gesture = GestureId::new(&format!("gesture_{gesture}"));
                        (Request::Undo(Undo::new(gesture)), true)
                    }
                    2 => (Request::ReleaseDue(ReleaseDue::new(phone.moment())), true),
                    3 => (phone.commit(&changes, hold), false),
                    _ => (phone.commit(&changes, hold), true),
                };

                // A reading that began before the turn sees what stood then, however late it asks.
                let mut early = phone.file.open_reader().unwrap();
                let replica = Replica::new(load_probe_registry().unwrap());
                let early = early.turn(&replica).unwrap();
                early.begins_at().unwrap();
                let after = format!("step {step} of seed {seed}: {what} {changes}");

                written += u64::from(phone.decide(request, told).is_ok());
                if draws.below(4) == 0 {
                    Phone::assert_kept_is_fresh(&early, &phone.kept_views, &after);
                }
                drop(early);

                match draws.below(10) {
                    0 => phone.kept_views = KeptViews::default(),
                    1 => {
                        let turn = phone.writer.turn(&phone.replica).unwrap();
                        whole_scope(&turn, &phone.kept_views);
                    }
                    _ => {}
                }
                if draws.below(3) > 0 {
                    let turn = phone.reader.turn(&phone.replica).unwrap();
                    Phone::assert_kept_is_fresh(&turn, &phone.kept_views, &after);
                }
            }

            assert!(written > 60, "{written} turns of seed {seed} were written");
        };

        // Most of a turn is the wait for the disk, so the seeds are played side by side.
        thread::scope(|scope| {
            for seed in 0..6 {
                scope.spawn(move || play(seed));
            }
        });
    }
}
