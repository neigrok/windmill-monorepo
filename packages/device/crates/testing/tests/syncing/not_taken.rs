use std::array;
use std::time::{Duration, Instant};

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::device::Device;
use device_app::gym::{MadeMovement, TypedMovement};
use device_app::turn::{Answer, End, Lane};
use device_gym::errors::Refused;
use device_gym::not_taken::fix::{FixedSet, WorkoutFix};
use device_gym::not_taken::workouts::{NotTakenWorkout, Remedy, WhyNotTaken};
use device_gym::picture::GymPicture;
use device_gym::workout::rack_set::RackSet;
use device_gym::workout::sets::{NewSet, SetValues};
use device_kit::acts::Held;
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::movement::{Equipment, Loading, Pattern};
use product_gym::time::EpochMillis;
use product_gym::values::HeldLoad;
use product_gym::workout::NotedSet;
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Two phones of one person with one routine. The second is not reached, and is told nothing of what the first does.
fn two_phones<'s>(services: &'s Services, folders: &'s [Folder; 2]) -> [WholePhone<'s>; 2] {
    let [mut first, mut second] =
        array::from_fn(|place| WholePhone::signed_in(&folders[place], services));
    first.comes_to_the_front();
    first.makes_routine("Big day");
    second.comes_to_the_front();

    second.down = Some(Lane::Gym);
    [first, second]
}

fn folders(test: &str) -> [Folder; 2] {
    ["first", "second"].map(|phone| Folder::new(&format!("not_taken_{test}_{phone}")))
}

fn comes_back(phone: &mut WholePhone<'_>) {
    phone.down = None;
    phone.comes_to_the_front();
}

fn trains(phone: &mut WholePhone<'_>, sets: usize) {
    phone.starts_workout("Big day");
    (0..sets).for_each(|_| phone.logs_set());
}

fn open(phone: &WholePhone<'_>) -> Option<WorkoutId> {
    let gym = phone.gym();
    gym.shown().workout().unwrap().map(|open| open.id().clone())
}

fn not_taken(phone: &WholePhone<'_>) -> Vec<NotTakenWorkout> {
    phone.gym().shown().not_taken().all().to_vec()
}

fn told(phone: &WholePhone<'_>) -> Vec<(WhyNotTaken, Option<Remedy>, usize)> {
    let workouts = not_taken(phone);
    let told = workouts.iter().map(|not_taken| {
        (
            not_taken.why().clone(),
            not_taken.remedy(),
            not_taken.held().sets().len(),
        )
    });
    told.collect()
}

fn set_ids(sets: &[NotedSet]) -> Vec<String> {
    sets.iter().map(|noted| noted.set().id().as_str().to_owned()).collect()
}

// Every workout of the log with the sets in it, the oldest first.
fn logged(phone: &WholePhone<'_>) -> Vec<(WorkoutId, Vec<String>)> {
    let gym = phone.gym();
    let workouts = gym.shown().logbook().unwrap().workouts();
    let mut workouts: Vec<_> = workouts.iter().collect();
    workouts.sort_by(|left, right| left.workout().compare_start(right.workout()));

    workouts.iter().map(|noted| (noted.id().clone(), set_ids(noted.sets()))).collect()
}

fn does(
    phone: &mut WholePhone<'_>,
    act: impl FnOnce(&Device, &Held<GymPicture>) -> Answer<Refused>,
) {
    let answer = act(&phone.device, &phone.gym());
    assert_eq!(answer.end(), &End::Done(()));
    phone.follow(answer.turn().clone());
}

fn retries(phone: &mut WholePhone<'_>) {
    let id = not_taken(phone)[0].id().clone();
    does(phone, |device, gym| device.retry_workout(gym, id));
}

// As the form leaves it with an hour earlier in it, and its sets moved along.
fn moved_back(not_taken: &NotTakenWorkout) -> WorkoutFix {
    let earlier = |at: EpochMillis| at.before(Duration::from_secs(3_600));
    let sets = not_taken.held().sets().iter().map(|noted| {
        let set = noted.set();
        let moved = earlier(set.completed_at());
        FixedSet::new(
            set.id().clone(),
            set.movement().clone(),
            SetValues::from(noted),
            moved,
        )
    });
    let sets = sets.collect::<Result<Vec<FixedSet>, Refused>>().unwrap();
    let last = not_taken.held().sets().last().unwrap().set().completed_at();
    let workout = not_taken.held().workout();
    let finished_at = workout.finish().map_or(last, |finish| finish.at());

    WorkoutFix::new(earlier(workout.started_at()), earlier(finished_at), sets)
}

#[test]
fn a_workout_begun_beside_another_is_kept_as_finished_under_the_names_it_had() {
    let services = Services::new();
    let folders = folders("kept");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 2);
    let own = open(&second).unwrap();
    comes_back(&mut second);

    let kept = Some(Remedy::KeepAsFinished);
    assert_eq!(told(&second), [(WhyNotTaken::AccountWorkoutOpen, kept, 2)]);
    assert_eq!(open(&second), open(&first));
    let sets = set_ids(not_taken(&second)[0].held().sets());

    does(&mut second, |device, gym| {
        device.keep_workout_as_finished(gym, own.clone())
    });
    assert_eq!(told(&second), []);
    assert_eq!(second.unsent_workouts(), [false]);

    first.comes_to_the_front();
    assert_eq!(logged(&first)[1], (own, sets));
    assert_eq!(logged(&first), logged(&second));
}

#[test]
fn a_workout_whose_way_is_free_again_goes_on_at_the_rack() {
    let services = Services::new();
    let folders = folders("goes_on");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 2);
    let own = open(&second).unwrap();
    comes_back(&mut second);
    first.finishes_workout();
    second.comes_to_the_front();
    assert_eq!(
        told(&second),
        [(WhyNotTaken::Waits, Some(Remedy::Retry), 2)]
    );

    retries(&mut second);
    assert_eq!((told(&second), open(&second)), (vec![], Some(own)));
    assert_eq!(second.gym().shown().refused(), None);
    second.logs_set();
    second.finishes_workout();
    first.comes_to_the_front();
    assert_eq!(logged(&first)[1].1.len(), 3);
}

#[test]
fn finished_workouts_refused_for_an_open_one_go_once_by_themselves_and_then_ask_for_their_times() {
    let services = Services::new();
    let folders = folders("by_itself");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    for _ in 0..2 {
        trains(&mut second, 1);
        second.finishes_workout();
    }
    let own = logged(&second);
    comes_back(&mut second);

    // The other one ends before they go, so all of them cross.
    second.down = Some(Lane::Gym);
    first.finishes_workout();
    let (seen, turn) = second.device.gym_picture();
    second.follow(turn);
    assert_eq!(seen.unwrap().shown().not_taken().all().len(), 0);
    assert_eq!(told(&second), []);
    assert_eq!(logged(&second)[1..], own);
    comes_back(&mut second);

    let crossed = || (WhyNotTaken::Overlap, Some(Remedy::Fix), 1);
    for _ in 0..2 {
        second.looks_around();
        second.comes_to_the_front();
        assert_eq!(told(&second), [crossed(), crossed()]);
    }

    for not_taken in not_taken(&second) {
        let fix = moved_back(&not_taken);
        does(&mut second, |device, gym| {
            device.fix_workout(gym, not_taken.id().clone(), Ok(fix))
        });
    }
    assert_eq!(told(&second), []);
    first.comes_to_the_front();
    assert_eq!(logged(&first)[..2], own);
    assert_eq!(logged(&first), logged(&second));
}

// One was lifted before the workout was finished elsewhere, and one after.
#[test]
fn sets_that_missed_their_workout_go_back_into_it_and_those_after_its_end_apart_as_they_were_mended()
 {
    let services = Services::new();
    let folders = folders("missed");
    let [mut first, mut second] = two_phones(&services, &folders);
    trains(&mut first, 1);
    comes_back(&mut second);
    second.down = Some(Lane::Gym);
    second.logs_set();
    first.finishes_workout();
    second.logs_set();
    comes_back(&mut second);
    assert_eq!(
        told(&second),
        [(WhyNotTaken::SetsMissed, Some(Remedy::Retry), 2)]
    );
    let missed = not_taken(&second)[0].clone();
    let sets = set_ids(missed.held().sets());

    let lighter = missed.held().sets().iter().map(|noted| {
        let set = noted.set();
        let light = SetValues::new(HeldLoad::new(20.0).unwrap(), 5, "Lighter").unwrap();
        FixedSet::new(
            set.id().clone(),
            set.movement().clone(),
            light,
            set.completed_at(),
        )
    });
    let lighter = lighter.collect::<Result<Vec<FixedSet>, Refused>>().unwrap();
    let started_at = missed.held().workout().started_at();
    let fix = WorkoutFix::new(started_at, started_at, lighter);
    does(&mut second, |device, gym| {
        device.fix_workout(gym, missed.id().clone(), Ok(fix))
    });

    assert_eq!(told(&second), []);
    first.comes_to_the_front();
    let workouts = logged(&first);
    assert_eq!(workouts[0].1[1..], sets[..1]);
    assert_eq!(workouts[1].1, sets[1..]);
    assert_eq!(logged(&first), logged(&second));

    let gym = first.gym();
    let landed = gym.shown().logbook().unwrap().workouts().iter();
    let notes = landed.flat_map(|noted| noted.sets()).filter(|noted| noted.note() == "Lighter");
    assert_eq!(notes.count(), 2);
}

#[test]
fn sets_of_a_workout_discarded_elsewhere_become_a_workout_of_their_own() {
    let services = Services::new();
    let folders = folders("discarded");
    let [mut first, mut second] = two_phones(&services, &folders);
    trains(&mut first, 1);
    comes_back(&mut second);
    second.down = Some(Lane::Gym);
    second.logs_set();
    second.logs_set();
    second.finishes_workout();
    let gone = open(&first).unwrap();
    does(&mut first, |device, gym| {
        device.discard_workout(gym, gone.clone())
    });
    comes_back(&mut second);
    assert_eq!(
        told(&second),
        [(WhyNotTaken::WorkoutDiscarded, Some(Remedy::Retry), 2)]
    );
    let sets = set_ids(not_taken(&second)[0].held().sets());

    retries(&mut second);
    assert_eq!(told(&second), []);
    first.comes_to_the_front();
    let workouts = logged(&first);
    assert_eq!(workouts.len(), 1);
    assert_eq!(workouts[0].1, sets);
    assert_ne!(workouts[0].0, gone);
}

#[test]
fn a_set_logged_in_the_moment_its_workout_is_refused_stays_with_it() {
    let services = Services::new();
    let folders = folders("same_second");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 1);
    let rack = second.gym();
    let own = open(&second).unwrap();
    let lifted = rack.shown().workout().unwrap().unwrap().movements()[0].next_set();
    comes_back(&mut second);

    let logs = |device: &Device, _: &Held<GymPicture>| {
        device.log_set(&rack, own.clone(), Ok(NewSet::new(lifted.clone())))
    };
    does(&mut second, logs);

    let kept = Some(Remedy::KeepAsFinished);
    assert_eq!(told(&second), [(WhyNotTaken::AccountWorkoutOpen, kept, 2)]);
    // A second tap finds the set there.
    let again = second.device.log_set(&rack, own.clone(), Ok(NewSet::new(lifted.clone())));
    assert!(matches!(again.end(), End::Refused(Refused::OtherSet(_))));
}

#[test]
fn a_workout_not_taken_stays_with_whoever_made_it() {
    let services = Services::new();
    let folders = folders("two_people");
    let mut first = WholePhone::new(&folders[0], &services);
    first.signs_in("John Doe");
    first.makes_routine("Big day");
    let mut second = WholePhone::new(&folders[1], &services);
    second.signs_in("John Doe");
    second.down = Some(Lane::Gym);
    first.starts_workout("Big day");
    trains(&mut second, 1);
    comes_back(&mut second);
    let kept = not_taken(&second);
    assert_eq!(kept.len(), 1);

    let rests = Progress::Stands(Standstill::Rests);
    for (next, shown) in [("Jane Doe", vec![]), ("John Doe", kept)] {
        let leaves = second.credentials[0].as_str().to_owned();
        second.leaves(&leaves);
        assert_eq!(second.answers_to_leave(SignOutAnswer::Keep), rests);
        assert_eq!(not_taken(&second), []);
        assert_eq!(second.signs_in(next), rests);
        assert_eq!(not_taken(&second), shown);
    }
}

#[test]
fn a_set_outside_its_workout_is_named_and_mended_from_either_side() {
    let services = Services::new();
    let folders = folders("outside");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 2);
    comes_back(&mut second);
    let held = not_taken(&second)[0].clone();
    let sets = held.held().sets().to_vec();
    let [early, late] = [0, 1].map(|place| sets[place].set().id().clone());
    let started_at = held.held().workout().started_at();
    let last = sets[1].set().completed_at();

    let bench = MovementId::new("bench-press").unwrap();
    let hour = Duration::from_secs(3_600);
    let fix = |finished_at: EpochMillis, early_at: EpochMillis| {
        let times = [early_at, last];
        let sets = sets.iter().zip(times).map(|(noted, at)| {
            FixedSet::new(
                noted.set().id().clone(),
                bench.clone(),
                SetValues::from(noted),
                at,
            )
        });
        let sets = sets.collect::<Result<Vec<FixedSet>, Refused>>().unwrap();
        WorkoutFix::new(started_at, finished_at, sets)
    };
    let trouble = |fix: &WorkoutFix| second.gym().shown().trouble(&held, fix).unwrap();
    let outside = |set: &SetId| {
        Some(WhyNotTaken::Undated {
            outside: vec![set.clone()],
        })
    };

    let too_early = started_at.before(hour);
    assert_eq!(trouble(&fix(last, too_early)), outside(&early));
    assert_eq!(trouble(&fix(started_at, started_at)), outside(&late));
    let mended = fix(last, started_at);
    assert_eq!(trouble(&mended), None);

    let id = held.id().clone();
    does(&mut second, |device, gym| {
        device.fix_workout(gym, id, Ok(mended))
    });
    first.comes_to_the_front();
    let gym = first.gym();
    let workouts = gym.shown().logbook().unwrap().workouts();
    let landed = workouts.iter().find(|noted| noted.id() == held.id()).unwrap();
    assert_eq!(landed.movement_sets(&bench).len(), 2);
}

#[test]
fn a_workout_with_too_many_sets_lands_once_some_are_given_up() {
    let services = Services::new();
    let folders = folders("too_many");
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 201);
    second.finishes_workout();
    comes_back(&mut second);
    let fixed = Some(Remedy::Fix);
    assert_eq!(
        told(&second),
        [(WhyNotTaken::TooManySets { excess: 1 }, fixed, 201)]
    );
    second.looks_around();
    assert_eq!(told(&second).len(), 1);

    let held = not_taken(&second)[0].clone();
    let left = held.held().sets()[1..].iter().map(|noted| {
        let set = noted.set();
        let values = SetValues::from(noted);
        FixedSet::new(
            set.id().clone(),
            set.movement().clone(),
            values,
            set.completed_at(),
        )
    });
    let left = left.collect::<Result<Vec<FixedSet>, Refused>>().unwrap();
    let workout = held.held().workout();
    let finished_at = workout.finish().unwrap().at();
    let fix = WorkoutFix::new(workout.started_at(), finished_at, left);
    does(&mut second, |device, gym| {
        device.fix_workout(gym, held.id().clone(), Ok(fix))
    });

    assert_eq!(told(&second), []);
    first.comes_to_the_front();
    assert_eq!(logged(&first)[1].1.len(), 200);
}

// An id is one for everybody: a movement made without a network under one that is taken is not on the account, nor are the sets of it.
#[test]
fn a_workout_whose_movement_the_account_does_not_have_lands_with_another_one_in_its_place() {
    let services = Services::new();
    let folders = folders("movement_gone");
    let own = MovementId::new("own-press").unwrap();
    let makes_press = |phone: &mut WholePhone<'_>| {
        let press = Loading::new(Equipment::Barbell, 1).unwrap();
        let made = MadeMovement::new(own.clone(), "Own press".to_owned(), Pattern::Press, press);
        does(phone, |device, gym| {
            device.save_movement(gym, TypedMovement::New(made))
        });
    };
    let mut other = WholePhone::new(&Folder::new("not_taken_movement_taken"), &services);
    other.signs_in("Jane Doe");
    makes_press(&mut other);

    let [mut first, mut second] = two_phones(&services, &folders);
    makes_press(&mut second);
    trains(&mut second, 1);
    let lifted = RackSet::typed(own.clone(), 1, HeldLoad::new(60.0).unwrap(), 5).unwrap();
    let id = open(&second).unwrap();
    does(&mut second, |device, gym| {
        device.log_set(gym, id, Ok(NewSet::new(lifted)))
    });
    second.finishes_workout();
    comes_back(&mut second);

    // The set goes down with its movement at first, and is refused for itself once it is sent alone.
    let gone = [(WhyNotTaken::MovementGone, Some(Remedy::Fix), 1)];
    let refused = |phone: &WholePhone<'_>| {
        let set = not_taken(phone)[0].clone();
        set.parts()[0].refusal().code().to_owned()
    };
    assert_eq!(told(&second), gone);
    assert_eq!(refused(&second), "id-taken");
    retries(&mut second);
    assert_eq!(told(&second), gone);
    assert_eq!(refused(&second), "unknown-exercise");

    let held = not_taken(&second)[0].clone();
    let sets = held.held().sets();
    let swapped = sets.iter().map(|noted| {
        FixedSet::new(
            noted.set().id().clone(),
            MovementId::new("bench-press").unwrap(),
            SetValues::from(noted),
            noted.set().completed_at(),
        )
    });
    let swapped = swapped.collect::<Result<Vec<FixedSet>, Refused>>().unwrap();
    let workout = held.held().workout();
    let finished_at = workout.finish().unwrap().at();
    let fix = WorkoutFix::new(workout.started_at(), finished_at, swapped);
    does(&mut second, |device, gym| {
        device.fix_workout(gym, held.id().clone(), Ok(fix))
    });
    assert_eq!(told(&second), []);

    first.comes_to_the_front();
    assert_eq!(logged(&first), logged(&second));
    let gym = first.gym();
    let landed = gym.shown().logbook().unwrap().workouts()[0].sets().to_vec();
    let movements = landed.iter().map(|noted| noted.set().movement().as_str());
    assert_eq!(movements.collect::<Vec<_>>(), ["back-squat", "bench-press"]);
}

#[test]
fn a_set_at_the_rack_is_told_to_be_on_this_phone_alone_while_something_keeps_it_here() {
    let services = Services::new();
    let folder = Folder::new("rack_unsent");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    trains(&mut phone, 1);
    let marked = |phone: &WholePhone<'_>| {
        let gym = phone.gym();
        let open = gym.shown().workout().unwrap().unwrap();
        let sets = set_ids(open.movements()[0].sets());
        let unsent = open.unsent_sets().into_iter().map(SetId::as_str);
        let places = unsent.map(|id| sets.iter().position(|set| set == id).unwrap());
        places.collect::<Vec<usize>>()
    };
    assert!(marked(&phone).is_empty());

    phone.down = Some(Lane::Gym);
    phone.logs_set();
    assert_eq!(marked(&phone), [1]);

    comes_back(&mut phone);
    assert!(marked(&phone).is_empty());

    // What is merely on its way is not kept here.
    phone.slow = Some(Lane::Gym);
    phone.logs_set();
    assert_eq!(phone.out.len(), 1);
    assert!(marked(&phone).is_empty());
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_gym_takes_beside_three_hundred_workouts_and_with_ten_refused_ones_is_told() {
    let services = Services::new();
    let own_folders = folders("measured");
    let [_, mut second] = two_phones(&services, &own_folders);
    let takes = |phone: &WholePhone<'_>, named: &str| {
        for _ in 0..5 {
            let started = Instant::now();
            let gym = phone.device.gym_picture().0.unwrap();
            let told = started.elapsed();
            let refused = gym.shown().not_taken().all().len();
            println!("{named}, {refused} refused: {told:?}");
        }
    };
    for _ in 0..300 {
        trains(&mut second, 20);
        second.finishes_workout();
    }
    takes(&second, "300 workouts");

    // On phones of their own, since a test phone gives up before it has heard of three hundred.
    let services = Services::new();
    let folders = folders("measured_refused");
    let [mut first, mut second] = two_phones(&services, &folders);
    second.down = Some(Lane::Gym);
    first.starts_workout("Big day");
    for _ in 0..10 {
        trains(&mut second, 20);
        second.finishes_workout();
    }
    comes_back(&mut second);
    second.down = Some(Lane::Gym);
    first.finishes_workout();
    second.looks_around();
    comes_back(&mut second);
    takes(&second, "1 workout");
}

#[derive(Clone, Copy, Debug)]
enum Sent {
    ByItself,
    Retried,
    Fixed,
    Discarded,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Struck {
    Nothing,
    KilledBeforeItWent,
    AnswerLost,
}

// What the account and the phone hold in the end of a workout that was sent again, or given up.
fn end_of(sent: Sent, struck: Struck) -> (Vec<String>, usize, bool) {
    let services = Services::new();
    let folders = folders(&format!("{sent:?}_{struck:?}"));
    let [mut first, mut second] = two_phones(&services, &folders);
    first.starts_workout("Big day");
    trains(&mut second, 2);
    let id = open(&second).unwrap();
    match sent {
        Sent::ByItself => second.finishes_workout(),
        Sent::Retried | Sent::Fixed | Sent::Discarded => {}
    }
    comes_back(&mut second);
    match sent {
        Sent::Retried => {
            first.finishes_workout();
            second.comes_to_the_front();
        }
        Sent::ByItself | Sent::Fixed | Sent::Discarded => {}
    }

    match struck {
        Struck::Nothing => {}
        Struck::KilledBeforeItWent => second.down = Some(Lane::Gym),
        Struck::AnswerLost => second.slow = Some(Lane::Gym),
    }
    let own = id.clone();
    match sent {
        Sent::ByItself => second.looks_around(),
        Sent::Retried => does(&mut second, |device, gym| device.retry_workout(gym, id)),
        Sent::Fixed => {
            let fix = moved_back(&not_taken(&second)[0]);
            does(&mut second, |device, gym| {
                device.fix_workout(gym, id, Ok(fix))
            });
        }
        Sent::Discarded => does(&mut second, |device, gym| device.discard_not_taken(gym, id)),
    }
    drop(second);

    let mut second = WholePhone::new(&folders[1], &services);
    second.comes_to_the_front();
    let is_logged = logged(&second).iter().any(|(id, sets)| *id == own && sets.len() == 2);
    let is_there = is_logged || open(&second) == Some(own);
    (services.counts(Lane::Gym), told(&second).len(), is_there)
}

#[test]
fn a_kill_or_a_lost_answer_neither_loses_nor_doubles_what_was_sent_again() {
    for sent in [Sent::ByItself, Sent::Retried, Sent::Fixed, Sent::Discarded] {
        let expected = match sent {
            Sent::ByItself | Sent::Retried | Sent::Fixed => (
                vec![
                    "routine 1".to_owned(),
                    "session 2".to_owned(),
                    "set 2".to_owned(),
                ],
                0,
                true,
            ),
            Sent::Discarded => (
                vec!["routine 1".to_owned(), "session 1".to_owned()],
                0,
                false,
            ),
        };
        for struck in [
            Struck::Nothing,
            Struck::KilledBeforeItWent,
            Struck::AnswerLost,
        ] {
            assert_eq!(end_of(sent, struck), expected, "{sent:?} {struck:?}");
        }
    }
}

// The two ways its sets go, back into the workout and apart from it, are two writes.
#[test]
fn sets_put_back_after_a_kill_or_a_lost_answer_are_there_once() {
    for struck in [Struck::KilledBeforeItWent, Struck::AnswerLost] {
        let services = Services::new();
        let folders = folders(&format!("put_back_{struck:?}"));
        let [mut first, mut second] = two_phones(&services, &folders);
        trains(&mut first, 1);
        comes_back(&mut second);
        second.down = Some(Lane::Gym);
        second.logs_set();
        first.finishes_workout();
        second.logs_set();
        comes_back(&mut second);

        match struck {
            Struck::Nothing => {}
            Struck::KilledBeforeItWent => second.down = Some(Lane::Gym),
            Struck::AnswerLost => second.slow = Some(Lane::Gym),
        }
        retries(&mut second);
        drop(second);

        let mut second = WholePhone::new(&folders[1], &services);
        second.comes_to_the_front();
        assert_eq!(told(&second), []);
        assert_eq!(
            services.counts(Lane::Gym),
            ["routine 1", "session 2", "set 3"],
            "{struck:?}"
        );
    }
}
