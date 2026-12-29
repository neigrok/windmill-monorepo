use device_account::phone_file::PhoneFile;
use device_account::workout_notice::WorkoutNotice;
use device_gym::acts::GymAct;
use device_gym::errors::Refused;
use device_gym::picture::GymPicture;
use device_gym::workout::acts::WorkoutAct;
use device_gym::workout::edit::WorkoutEdit;
use device_gym::workout::receipt::WorkoutReceipt;
use device_gym::workout::sets::{NewSet, SetFix, SetValues};
use device_kit::acts::Held;
use product_gym::ids::{RoutineId, SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::values::RestSeconds;

use crate::device::Device;
use crate::gym::MadeMovement;
use crate::report::CallName;
use crate::turn::{Answer, End, Turn};

// Each act names the workout it is about, so one that was meant for a workout since ended changes nothing. It is done at the moment of the call, on the gym it was asked from, and goes to nobody else's.
impl Device {
    // The time that the instants of a workout are measured by.
    pub fn now(&self) -> EpochMillis {
        EpochMillis::new(self.clock.now().wall())
    }

    // How a workout went, once it is over: none within where it is open yet or not there, and none at all where nobody can say.
    pub fn receipt(&self, workout: &WorkoutId) -> (Option<Option<WorkoutReceipt>>, Turn) {
        let now = self.now();

        self.gym.read(CallName::new("gym.receipt"), |gym| {
            Ok(gym.receipt(workout, now)?.into_parts().0.ok())
        })
    }

    // After a routine, or with nothing planned.
    pub fn start_workout(
        &self,
        gym: &Held<GymPicture>,
        routine: Option<RoutineId>,
    ) -> Answer<Refused> {
        self.gym.act(
            CallName::new("gym.start_workout"),
            self.gym_plan(gym),
            || Ok(GymAct::StartWorkout(routine)),
        )
    }

    pub fn log_set(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        set: Result<NewSet, Refused>,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.log_set"), gym, workout, || {
            set.map(WorkoutAct::LogSet)
        })
    }

    // A set as its form was opened, and what the person left there.
    pub fn correct_set(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        id: SetId,
        opened: SetValues,
        left: Result<SetValues, Refused>,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.correct_set"), gym, workout, || {
            SetFix::new(id, opened, left?).map(WorkoutAct::CorrectSet)
        })
    }

    pub fn delete_set(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        id: SetId,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.delete_set"), gym, workout, || {
            Ok(WorkoutAct::DeleteSet(id))
        })
    }

    // With the movement that is made for it, where it brings in a new one.
    pub fn edit_workout(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        edit: WorkoutEdit,
        made: Option<MadeMovement>,
    ) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.edit_workout"), gym, workout, || {
            let made = made.map(MadeMovement::checked).transpose()?;

            Ok(WorkoutAct::Edit { edit, made })
        })
    }

    // How long the person rests where a movement has no rest of its own, none for not at all.
    pub fn set_rest(&self, gym: &Held<GymPicture>, rest: Option<RestSeconds>) -> Answer<Refused> {
        self.gym.act(CallName::new("gym.set_rest"), self.gym_plan(gym), || {
            Ok(GymAct::SetRest(rest))
        })
    }

    pub fn finish_workout(&self, gym: &Held<GymPicture>, workout: WorkoutId) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.finish_workout"), gym, workout, || {
            Ok(WorkoutAct::Finish)
        })
    }

    // The account deletes no workout that is open, so it is finished first. A phone that dies between the two is left with a finished one to discard.
    pub fn discard_workout(&self, gym: &Held<GymPicture>, workout: WorkoutId) -> Answer<Refused> {
        let finished = self.finish_workout(gym, workout.clone());
        match finished.end() {
            End::NotWritten | End::NotKnown => return finished,
            End::Done(()) | End::Refused(_) => {}
        }

        let call = CallName::new("gym.discard_workout");
        let discarded = self.in_workout(call, gym, workout, || Ok(WorkoutAct::Discard));
        let turn = finished.turn().clone().followed_by(discarded.turn().clone());
        Answer::new(discarded.end().clone(), turn)
    }

    // The plan the workout ended with becomes its routine's.
    pub fn keep_plan(&self, gym: &Held<GymPicture>, workout: WorkoutId) -> Answer<Refused> {
        self.in_workout(CallName::new("gym.keep_plan"), gym, workout, || {
            Ok(WorkoutAct::KeepPlan)
        })
    }

    // Where the phone cannot say what its person wanted of the notification, it is as if they had said nothing.
    pub fn workout_notice(&self) -> (WorkoutNotice, Turn) {
        let call = CallName::new("phone.workout_notice");
        let (notice, turn) = self.phone.ask(call, PhoneFile::workout_notice);

        (notice.unwrap_or_default(), turn)
    }

    pub fn keep_workout_notice(&self, notice: &WorkoutNotice) -> Turn {
        let call = CallName::new("phone.keep_workout_notice");
        self.phone.ask(call, |phone| phone.keep_workout_notice(notice)).1
    }

    fn in_workout(
        &self,
        call: CallName,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        asked: impl FnOnce() -> Result<WorkoutAct, Refused>,
    ) -> Answer<Refused> {
        self.gym.act(call, self.gym_plan(gym), || {
            asked().map(|act| GymAct::InWorkout(workout, act))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::{env, fs, process};

    use device_gym::workout::rack_set::RackSet;
    use device_kit::store::DataPlace;
    use product_gym::errors::RecordRef;
    use product_gym::ids::MovementId;
    use product_gym::values::HeldLoad;
    use sync_replica::instance::presence::Presence;

    use super::*;
    use crate::device::DeviceStart;
    use crate::turn::Lane;

    struct Phone {
        root: PathBuf,
        device: Device,
    }

    impl Phone {
        fn new(test: &str) -> Phone {
            let root = env::temp_dir().join(format!("app_workout_{test}_{}", process::id()));
            fs::create_dir_all(&root).unwrap();

            let tables = Path::new("/usr/share/zoneinfo");
            let start = DeviceStart::new(Presence::new(true), "first boot", "1.0.0", tables);
            let device = Device::new(&DataPlace::new(&root, &root), &start);
            Phone { root, device }
        }

        fn gym(&self) -> Held<GymPicture> {
            let (gym, turn) = self.device.gym_picture();
            assert_eq!(turn, Turn::default());
            gym.unwrap()
        }

        fn open(&self) -> Option<WorkoutId> {
            let gym = self.gym();
            let open = gym.shown().workout().unwrap();
            open.map(|open| open.id().clone())
        }
    }

    impl Drop for Phone {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn written() -> Answer<Refused> {
        Answer::new(End::Done(()), Turn::written(Lane::Gym))
    }

    fn refused(refused: Refused) -> Answer<Refused> {
        Answer::new(End::Refused(refused), Turn::default())
    }

    #[test]
    fn an_open_workout_is_discarded_in_one_call_and_nothing_is_left_of_it() {
        let phone = Phone::new("discarded");
        assert_eq!(phone.device.start_workout(&phone.gym(), None), written());
        let gym = phone.gym();
        let id = phone.open().unwrap();

        let squat = MovementId::new("back-squat").unwrap();
        let logged = |reps: i64| {
            let set = RackSet::typed(squat.clone(), 1, HeldLoad::ZERO, reps);
            phone.device.log_set(&gym, id.clone(), set.map(NewSet::new))
        };
        assert_eq!(logged(0), refused(Refused::SetReps));
        assert_eq!(logged(5), written());
        let none_ended = (Some(None), Turn::default());
        assert_eq!(phone.device.receipt(&id), none_ended);

        assert_eq!(phone.device.discard_workout(&gym, id.clone()), written());
        assert_eq!(phone.open(), None);
        assert_eq!(phone.device.receipt(&id), none_ended);

        // The rack that was left open over it is told so, and asking again changes nothing.
        let gone = Refused::Gone(RecordRef::Workout(id.clone()));
        assert_eq!(logged(5), refused(gone));
        let again = phone.device.discard_workout(&gym, id.clone());
        assert_eq!(again, Answer::new(End::Done(()), Turn::default()));
    }

    #[test]
    fn a_gym_that_does_not_open_says_neither_a_picture_nor_that_a_workout_is_not_there() {
        let phone = Phone::new("shut");
        let place = DataPlace::new(&phone.root, &phone.root);
        fs::write(place.made_store("gym").unwrap(), "no store, and more of it than a header holds, so that SQLite reads it, which takes a hundred bytes").unwrap();

        let (gym, turn) = phone.device.gym_picture();
        assert_eq!((gym, turn.reports().len()), (None, 1));
        let workout = WorkoutId::new("big-workout").unwrap();
        let (receipt, turn) = phone.device.receipt(&workout);
        assert_eq!((receipt, turn.reports().len()), (None, 1));
    }
}
