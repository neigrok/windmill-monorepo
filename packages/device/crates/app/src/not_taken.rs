use device_gym::acts::GymAct;
use device_gym::errors::Refused;
use device_gym::not_taken::acts::NotTakenAct;
use device_gym::not_taken::fix::WorkoutFix;
use device_gym::picture::GymPicture;
use device_kit::acts::Held;
use product_gym::ids::WorkoutId;

use crate::device::Device;
use crate::report::CallName;
use crate::turn::{Answer, End};

// What becomes of a workout that the account has not taken. One that was sent or given up since is left alone.
impl Device {
    // As it stands. Sets that fit no time of their workout go apart from it in a write of their own, and stand where they were if the phone dies between the two.
    pub fn retry_workout(&self, gym: &Held<GymPicture>, workout: WorkoutId) -> Answer<Refused> {
        let call = CallName::new("gym.retry_workout");
        let retried = self.to_not_taken(call, gym, workout.clone(), Ok(NotTakenAct::Retry));

        self.with_the_rest(retried, gym, workout, None)
    }

    // One that is open is over with its last set.
    pub fn keep_workout_as_finished(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
    ) -> Answer<Refused> {
        let call = CallName::new("gym.keep_workout_as_finished");

        self.to_not_taken(call, gym, workout, Ok(NotTakenAct::KeepAsFinished))
    }

    // As a person left it in its form.
    pub fn fix_workout(
        &self,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        fix: Result<WorkoutFix, Refused>,
    ) -> Answer<Refused> {
        let call = CallName::new("gym.fix_workout");
        let act = fix.clone().map(NotTakenAct::Fix);
        let fixed = self.to_not_taken(call, gym, workout.clone(), act);

        self.with_the_rest(fixed, gym, workout, fix.ok())
    }

    // Nothing of it stands anywhere after this.
    pub fn discard_not_taken(&self, gym: &Held<GymPicture>, workout: WorkoutId) -> Answer<Refused> {
        let call = CallName::new("gym.discard_not_taken");

        self.to_not_taken(call, gym, workout, Ok(NotTakenAct::Discard))
    }

    // The first of the finished workouts that were refused only for another one that was open.
    pub(crate) fn send_not_taken(&self, gym: &Held<GymPicture>) -> Answer<Refused> {
        let call = CallName::new("gym.send_not_taken");

        self.gym.act(call, self.gym_plan(gym), || Ok(GymAct::SendNotTaken))
    }

    fn with_the_rest(
        &self,
        sent: Answer<Refused>,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        fix: Option<WorkoutFix>,
    ) -> Answer<Refused> {
        match sent.end() {
            End::Done(()) => {}
            End::Refused(_) | End::NotWritten | End::NotKnown => return sent,
        }

        let call = CallName::new("gym.retry_workout_rest");
        let rest = self.to_not_taken(call, gym, workout, Ok(NotTakenAct::RetryRest(fix)));
        let turn = sent.turn().clone().followed_by(rest.turn().clone());
        Answer::new(rest.end().clone(), turn)
    }

    fn to_not_taken(
        &self,
        call: CallName,
        gym: &Held<GymPicture>,
        workout: WorkoutId,
        act: Result<NotTakenAct, Refused>,
    ) -> Answer<Refused> {
        self.gym.act(call, self.gym_plan(gym), || {
            act.map(|act| GymAct::ToNotTaken(workout, act))
        })
    }
}
