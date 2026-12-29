use device_app::gym::TypedRoutine;
use device_app::turn::{End, Lane};
use device_gym::refused_change::{RefusedChange, WhyRefused};
use device_gym::workout::rack_set::RackSet;
use device_gym::workout::sets::NewSet;
use product_gym::ids::{MovementId, WorkoutId};
use product_gym::values::HeldLoad;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Two phones of one person, who is in one workout on both.
fn in_one_workout<'s>(services: &'s Services, folders: &'s [Folder; 2]) -> [WholePhone<'s>; 2] {
    let [mut first, mut second] =
        [&folders[0], &folders[1]].map(|folder| WholePhone::signed_in(folder, services));
    first.comes_to_the_front();
    first.makes_routine("Big day");
    first.starts_workout("Big day");
    second.comes_to_the_front();

    second.down = Some(Lane::Gym);
    [first, second]
}

fn comes_back(phone: &mut WholePhone<'_>) {
    phone.down = None;
    phone.comes_to_the_front();
}

fn workout(phone: &WholePhone<'_>) -> WorkoutId {
    phone.gym().shown().workout().unwrap().unwrap().id().clone()
}

fn logs_squat(phone: &mut WholePhone<'_>) {
    let squat = MovementId::new("back-squat").unwrap();
    let lifted = RackSet::typed(squat, 1, HeldLoad::new(100.0).unwrap(), 5).unwrap();
    let logged = phone.device.log_set(&phone.gym(), workout(phone), Ok(NewSet::new(lifted)));
    assert_eq!(logged.end(), &End::Done(()));
    phone.follow(logged.turn().clone());
}

fn discards(phone: &mut WholePhone<'_>, workout: WorkoutId) {
    let answer = phone.device.discard_workout(&phone.gym(), workout);
    assert_eq!(answer.end(), &End::Done(()));
    phone.follow(answer.turn().clone());
}

fn why(phone: &WholePhone<'_>) -> Option<WhyRefused> {
    phone.gym().shown().refused().map(RefusedChange::why)
}

// The workout that was refused after it is told among those that were not taken, and does not take its place.
#[test]
fn a_change_the_account_refused_is_told_in_a_line_until_a_person_closes_it() {
    let services = Services::new();
    let folders = [Folder::new("line_first"), Folder::new("line_second")];
    let [mut first, mut second] = in_one_workout(&services, &folders);
    let gym = second.gym();
    let routine = gym.shown().program().routines().all()[0].clone();
    let lines = routine.entries().to_vec();
    let typed = TypedRoutine::new(routine.id().clone(), "Small day".to_owned(), lines);
    let renamed = second.device.save_routine(&gym, typed.edited());
    assert_eq!(renamed.end(), &End::Done(()));
    logs_squat(&mut second);

    let deleted = first.device.delete_routine(&first.gym(), routine.id().clone());
    first.follow(deleted.turn().clone());
    first.finishes_workout();
    comes_back(&mut second);
    let shown = second.gym();
    assert_eq!(why(&second), Some(WhyRefused::Gone));
    assert_eq!(shown.shown().not_taken().all().len(), 1);

    let closed = second.device.close_refused_change(&shown);
    assert_eq!(closed.end(), &End::Done(()));
    second.follow(closed.turn().clone());
    assert_eq!(why(&second), None);
    assert_eq!(second.gym().shown().not_taken().all().len(), 1);
}

// The phone that is started again still holds what was lifted in it, among the workouts that were not taken and in no line.
#[test]
fn a_finished_workout_that_was_discarded_elsewhere_keeps_its_sets_until_a_person_gives_them_up() {
    let services = Services::new();
    let folders = [Folder::new("kept_first"), Folder::new("kept_second")];
    let [mut first, mut second] = in_one_workout(&services, &folders);
    let open = workout(&first);
    logs_squat(&mut second);
    second.finishes_workout();
    discards(&mut first, open.clone());
    comes_back(&mut second);
    drop(second);

    let mut second = WholePhone::new(&folders[1], &services);
    second.comes_to_the_front();
    let shown = second.gym();
    let not_taken = shown.shown().not_taken().find(&open).unwrap();
    let set = not_taken.held().sets()[0].set();
    assert_eq!((set.load().kg(), set.reps().count()), (100.0, 5));
    assert_eq!(why(&second), None);

    let given_up = second.device.discard_not_taken(&shown, open);
    assert_eq!(given_up.end(), &End::Done(()));
    second.follow(given_up.turn().clone());
    assert_eq!(second.gym().shown().not_taken().all(), []);
    assert_eq!([why(&first), why(&second)], [None, None]);
}

// The later one finds nothing to finish, and all that was asked for has come about.
#[test]
fn a_workout_discarded_on_both_phones_is_told_on_neither() {
    let services = Services::new();
    let folders = [Folder::new("dropped_first"), Folder::new("dropped_second")];
    let [mut first, mut second] = in_one_workout(&services, &folders);
    let open = workout(&first);
    discards(&mut second, open.clone());
    discards(&mut first, open);

    // Another one that goes the same way does not make the phone forget the first.
    second.starts_workout("Big day");
    let another = workout(&second);
    discards(&mut second, another);
    drop(second);

    let mut second = WholePhone::new(&folders[1], &services);
    second.comes_to_the_front();
    assert_eq!([why(&first), why(&second)], [None, None]);
    drop(second);

    let second = WholePhone::new(&folders[1], &services);
    assert_eq!(why(&second), None);
}
