use device_gym::acts::GymAct;
use device_gym::errors::{Found, Refused};
use device_gym::gym::Gym;
use device_gym::routines::Program;
use device_gym::workout::acts::WorkoutAct;
use device_gym::workout::edit::WorkoutEdit;
use device_gym::workout::open::OpenWorkout;
use device_gym::workout::receipt::WorkoutReceipt;
use device_gym::workout::sets::{NewSet, SetFix};
use device_kit::acts::Held;
use device_kit::errors::StoreError;
use device_kit::watch::Observed;
use product_gym::ids::{MovementId, RoutineId, SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, RestSeconds};
use sync_replica::model::replica_meta::Binding;
use sync_replica_sqlite::function::WritePlan;

use crate::device::Device;
use crate::door::Door;
use crate::report::CallName;
use crate::turn::{Answer, End, Turn};

// What a call found of one thing. That it could not be read says nothing of whether it is there.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen<S> {
    Here(Held<S>),
    Nothing,
    NotRead,
}

// Each act is done on what it was asked from, at the moment of the call, and goes to nobody else's gym.
impl Device {
    // The workout a person is in.
    pub fn open_workout(&self) -> (Seen<OpenWorkout>, Turn) {
        self.seen(CallName::new("gym.workout"), Gym::open_workout)
    }

    // How a workout that is over went.
    pub fn receipt(&self, id: &WorkoutId) -> (Seen<WorkoutReceipt>, Turn) {
        self.seen(CallName::new("gym.receipt"), |gym, now| {
            gym.receipt(id, now)
        })
    }

    // After a routine, or with nothing planned.
    pub fn start_workout(
        &self,
        program: &Held<Program>,
        routine: Option<RoutineId>,
    ) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.start_workout"),
            self.workout_plan(program.binding()),
            || Ok(GymAct::StartWorkout(routine)),
        )
    }

    pub fn log_set(
        &self,
        open: &Held<OpenWorkout>,
        movement: MovementId,
        load: HeldLoad,
        reps: i64,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.log_set"), open, || {
            let set = NewSet::new(movement, load, reps)?;

            Ok(WorkoutAct::LogSet(set))
        })
    }

    // The set as its form was left: its load, its reps and its note, changed or not.
    pub fn correct_set(
        &self,
        open: &Held<OpenWorkout>,
        id: SetId,
        load: HeldLoad,
        reps: i64,
        note: &str,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.correct_set"), open, || {
            let fix = SetFix::new(id, load, reps, note)?;

            Ok(WorkoutAct::CorrectSet(fix))
        })
    }

    pub fn delete_set(&self, open: &Held<OpenWorkout>, id: SetId) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.delete_set"), open, || {
            Ok(WorkoutAct::DeleteSet(id))
        })
    }

    pub fn edit_workout(&self, open: &Held<OpenWorkout>, edit: WorkoutEdit) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.edit_workout"), open, || {
            let seen = open.shown().plan().cloned();

            Ok(WorkoutAct::Edit { seen, edit })
        })
    }

    // How long the person rests where a movement has no rest of its own, none for not at all.
    pub fn set_rest(&self, open: &Held<OpenWorkout>, rest: Option<RestSeconds>) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.set_rest"),
            self.workout_plan(open.binding()),
            || Ok(GymAct::SetRest(rest)),
        )
    }

    pub fn finish_workout(&self, open: &Held<OpenWorkout>) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.finish_workout"), open, || {
            Ok(WorkoutAct::Finish)
        })
    }

    // The account deletes no workout that is open, so it is finished first. A phone that dies between the two is left with a finished one to discard.
    pub fn discard_workout(&self, open: &Held<OpenWorkout>) -> Answer<Refused> {
        let finished = self.finish_workout(open);
        match finished.end() {
            End::NotWritten | End::NotKnown => return finished,
            End::Done(()) | End::Refused(_) => {}
        }

        let call = CallName::new("gym.discard_workout");
        let discarded = self.in_workout(call, open, || Ok(WorkoutAct::Discard));
        let turn = finished.turn().clone().followed_by(discarded.turn().clone());
        Answer::new(discarded.end().clone(), turn)
    }

    // One that is over, from its receipt.
    pub fn discard_ended(&self, receipt: &Held<WorkoutReceipt>) -> Answer<Refused> {
        self.on_receipt(
            CallName::new("gym.discard_ended"),
            receipt,
            WorkoutAct::Discard,
        )
    }

    // The plan the workout ended with becomes its routine's.
    pub fn keep_plan(&self, receipt: &Held<WorkoutReceipt>) -> Answer<Refused> {
        self.on_receipt(
            CallName::new("gym.keep_plan"),
            receipt,
            WorkoutAct::KeepPlan,
        )
    }

    fn seen<S>(
        &self,
        call: CallName,
        read: impl FnOnce(&Gym, EpochMillis) -> Result<Observed<Found<S>>, StoreError>,
    ) -> (Seen<S>, Turn) {
        let now = EpochMillis::new(self.clock.now().wall());
        let (observed, turn) = self.gym.ask(call, |gym| read(gym, now));

        match observed.map(|observed| observed.into_parts().0) {
            Some(Found::Here(held)) => (Seen::Here(held), turn),
            Some(Found::Nothing) => (Seen::Nothing, turn),
            Some(Found::Unreadable(_)) => {
                let report = Door::<Gym>::unreadable(call);
                (Seen::NotRead, turn.with_report(report))
            }
            None => (Seen::NotRead, turn),
        }
    }

    fn in_workout(
        &self,
        call: CallName,
        open: &Held<OpenWorkout>,
        asked: impl FnOnce() -> Result<WorkoutAct, Refused>,
    ) -> Answer<Refused> {
        self.gym.act(call, self.workout_plan(open.binding()), || {
            asked().map(|act| GymAct::InWorkout(open.shown().id().clone(), act))
        })
    }

    fn on_receipt(
        &self,
        call: CallName,
        receipt: &Held<WorkoutReceipt>,
        act: WorkoutAct,
    ) -> Answer<Refused> {
        self.gym.act(call, self.workout_plan(receipt.binding()), || {
            let id = receipt.shown().workout().id().clone();

            Ok(GymAct::InWorkout(id, act))
        })
    }

    fn workout_plan(&self, binding: Option<&Binding>) -> WritePlan {
        WritePlan::new(binding.cloned(), self.clock.now())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_kit::store::DataPlace;
    use product_gym::errors::RecordRef;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::Changed;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_workout_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn start(&self) -> Held<OpenWorkout> {
            let program = self.device.gym_program().0.unwrap();
            assert_eq!(self.device.start_workout(&program, None), written());
            self.open().unwrap()
        }

        fn open(&self) -> Option<Held<OpenWorkout>> {
            let (seen, turn) = self.device.open_workout();
            assert_eq!(turn, Turn::default());
            match seen {
                Seen::Here(open) => Some(open),
                Seen::Nothing => None,
                Seen::NotRead => panic!("the gym was not read"),
            }
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn written() -> Answer<Refused> {
        Answer::new(End::Done(()), Turn::default().with_change(Changed::Gym))
    }

    fn refused(refused: Refused) -> Answer<Refused> {
        Answer::new(End::Refused(refused), Turn::default())
    }

    #[test]
    fn an_open_workout_is_discarded_in_one_call_and_nothing_is_left_of_it() {
        let phone = Phone::new("discarded");
        let open = phone.start();
        let id = open.shown().id().clone();
        let squat = MovementId::new("back-squat").unwrap();
        let logged = |reps: i64| phone.device.log_set(&open, squat.clone(), HeldLoad::ZERO, reps);
        assert_eq!(logged(0), refused(Refused::SetReps));
        assert_eq!(logged(5), written());
        assert_eq!(phone.device.receipt(&id), (Seen::Nothing, Turn::default()));

        assert_eq!(phone.device.discard_workout(&open), written());
        assert_eq!(phone.open(), None);
        assert_eq!(phone.device.receipt(&id), (Seen::Nothing, Turn::default()));

        // The rack that was left open over it is told so, and asking again changes nothing.
        let gone = Refused::Gone(RecordRef::Workout(id));
        assert_eq!(logged(5), refused(gone));
        let again = phone.device.discard_workout(&open);
        assert_eq!(again, Answer::new(End::Done(()), Turn::default()));
    }

    #[test]
    fn a_workout_is_not_read_as_none_where_the_gym_does_not_open() {
        let phone = Phone::new("shut");
        fs::write(phone.root.join("gym.db"), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let (seen, turn) = phone.device.open_workout();
        assert_eq!(seen, Seen::NotRead);
        assert_eq!(turn.reports().len(), 1);
    }
}
