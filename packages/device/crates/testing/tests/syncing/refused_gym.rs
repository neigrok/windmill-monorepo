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

#[test]
fn a_set_logged_after_the_workout_was_finished_elsewhere_is_told_until_its_line_is_closed() {
    let services = Services::new();
    let folders = [Folder::new("set_first"), Folder::new("set_second")];
    let [mut first, mut second] = in_one_workout(&services, &folders);
    logs_squat(&mut second);
    assert_eq!(why(&second), None);

    first.finishes_workout();
    comes_back(&mut second);

    let shown = second.gym();
    let refused = shown.shown().refused().unwrap();
    let set = refused.set().unwrap();
    assert_eq!(refused.why(), WhyRefused::WorkoutFinished);
    assert_eq!(set.movement().unwrap().as_str(), "Back Squat");
    assert_eq!((set.load().kg(), set.reps().count()), (100.0, 5));
    assert_eq!(why(&first), None);

    let closed = second.device.close_refused_change(&shown);
    assert_eq!(closed.end(), &End::Done(()));
    second.follow(closed.turn().clone());
    assert_eq!(why(&second), None);
}

// It is gone with all that was lifted in it, and the phone that is started again still says so, a line for each until it is closed.
#[test]
fn a_finished_workout_that_was_discarded_elsewhere_is_told_with_its_sets() {
    let services = Services::new();
    let folders = [Folder::new("kept_first"), Folder::new("kept_second")];
    let [mut first, mut second] = in_one_workout(&services, &folders);
    let open = workout(&first);
    logs_squat(&mut second);
    second.finishes_workout();
    discards(&mut first, open);
    comes_back(&mut second);
    drop(second);

    let mut second = WholePhone::new(&folders[1], &services);
    second.comes_to_the_front();
    for lifted in [None, Some((100.0, 5))] {
        let shown = second.gym();
        let refused = shown.shown().refused().unwrap();
        let set = refused.set().map(|set| (set.load().kg(), set.reps().count()));
        assert_eq!((refused.why(), set), (WhyRefused::Gone, lifted));

        let closed = second.device.close_refused_change(&shown);
        assert_eq!(closed.end(), &End::Done(()));
        second.follow(closed.turn().clone());
    }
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
