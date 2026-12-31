use std::time::Instant;

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::turn::Lane;
use device_gym::gym::Gym;
use device_gym::workout::sets::NewSet;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::Heard;
use rusqlite::Connection;
use sync_replica::instance::presence::Presence;
use sync_replica::store::key::Table;

use crate::forgetting::bodies;
use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn trains(phone: &mut WholePhone<'_>) {
    phone.starts_workout("Big day");
    phone.logs_set();
    phone.finishes_workout();
}

#[test]
fn a_workout_is_told_to_be_on_this_phone_alone_while_its_service_cannot_be_reached() {
    let services = Services::new();
    let folder = Folder::new("unsent_workouts");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [false]);

    phone.down = Some(Lane::Gym);
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [true, false]);

    // One that was finished before its first set is a workout like any other.
    phone.starts_workout("Big day");
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [true, true, false]);

    phone.down = None;
    phone.comes_to_the_front();
    assert_eq!(phone.unsent_workouts(), [false, false, false]);
}

// The account knows of both workouts, and not of all that was lifted in the second.
#[test]
fn a_workout_the_account_knows_is_here_alone_for_a_set_it_has_not_and_not_for_a_removed_one_or_its_finish()
 {
    let services = Services::new();
    let folder = Folder::new("unsent_set");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.starts_workout("Big day");
    phone.logs_set();

    let gone = phone.device.hear(Lane::Gym, Heard::NetworkGone);
    phone.follow(gone);
    phone.down = Some(Lane::Gym);
    phone.deletes_set();
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [false]);

    phone.down = None;
    let back = phone.device.hear(Lane::Gym, Heard::NetworkBack);
    phone.follow(back);
    phone.starts_workout("Big day");
    phone.logs_set();
    phone.down = Some(Lane::Gym);
    phone.logs_set();
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [true, false]);
}

#[test]
fn a_correction_of_a_set_the_account_has_keeps_its_workout_here_alone_until_the_account_has_that_too()
 {
    let services = Services::new();
    let folder = Folder::new("unsent_correction");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.starts_workout("Big day");
    phone.logs_set();

    phone.down = Some(Lane::Gym);
    phone.corrects_set();
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [true]);

    phone.down = None;
    phone.comes_to_the_front();
    assert_eq!(phone.unsent_workouts(), [false]);
}

// The service took it, and the network went before this phone heard so.
#[test]
fn a_workout_that_was_sent_and_not_answered_is_here_alone_once_the_network_went() {
    let services = Services::new();
    let folder = Folder::new("unsent_unanswered");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");

    phone.slow = Some(Lane::Gym);
    trains(&mut phone);
    assert_eq!(phone.out.len(), 1);
    assert_eq!(services.counts(Lane::Gym), ["routine 1", "session 1"]);
    assert_eq!(phone.unsent_workouts(), [false]);

    let gone = phone.device.hear(Lane::Gym, Heard::NetworkGone);
    phone.follow(gone);
    assert_eq!(phone.unsent_workouts(), [true]);

    phone.slow = None;
    let back = phone.device.hear(Lane::Gym, Heard::NetworkBack);
    phone.follow(back);
    assert_eq!(phone.unsent_workouts(), [false]);
}

#[test]
fn a_workout_made_before_the_sign_in_is_here_alone_until_the_account_has_it() {
    let services = Services::new();
    let folder = Folder::new("unsent_joined");
    let mut phone = WholePhone::new(&folder, &services);
    phone.makes_routine("Big day");
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [false]);

    phone.slow = Some(Lane::Gym);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.signs_in("John Doe"), rests);
    let gone = phone.device.hear(Lane::Gym, Heard::NetworkGone);
    phone.follow(gone);
    assert_eq!(phone.unsent_workouts(), [true]);

    phone.slow = None;
    let back = phone.device.hear(Lane::Gym, Heard::NetworkBack);
    phone.follow(back);
    assert_eq!(phone.unsent_workouts(), [false]);
}

#[test]
fn a_workout_is_on_no_phone_alone_where_nobody_signed_in_and_on_this_one_where_the_session_ended() {
    let services = Services::new();
    let anonymous_folder = Folder::new("unsent_anonymous");
    let mut anonymous = WholePhone::new(&anonymous_folder, &services);
    let gone = anonymous.device.hear(Lane::Gym, Heard::NetworkGone);
    anonymous.follow(gone);
    anonymous.makes_routine("Big day");
    trains(&mut anonymous);
    assert_eq!(anonymous.unsent_workouts(), [false]);

    let folder = Folder::new("unsent_session");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.is_let_in = false;
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [true]);
}

// How many bodies of the queue a gym reads for an answer: each that keeps it from answering while it is torn. A gym that met a torn one answers no more, so each is met by a new one.
fn queued_bodies_read(folder: &Folder, answers: impl Fn(&Gym) -> bool) -> usize {
    let place = DataPlace::new(folder.path(), folder.path());
    let store = Connection::open(place.store("gym")).unwrap();
    let write = |key: &[u8], value: &[u8]| {
        let written = "UPDATE body SET value = ?2 WHERE place = ?1";
        assert_eq!(store.execute(written, (key, value)).unwrap(), 1);
    };

    let queued = bodies(&store, Table::OutboxEntry).into_iter();
    let read = queued.filter(|(key, value)| {
        let gym = Gym::new(&place, Presence::new(true)).unwrap();
        gym.store().hear(Heard::NetworkGone);
        assert!(answers(&gym));

        write(key, b"Dear diary");
        let is_answered = answers(&gym);
        write(key, value);
        !is_answered
    });
    read.count()
}

// A set that waits is two bodies, how it stands and what it writes.
#[test]
fn the_sets_of_an_open_workout_are_marked_from_what_waits_of_them_however_much_else_waits() {
    let services = Services::new();
    let folder = Folder::new("unsent_rack");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.down = Some(Lane::Gym);

    let mut read = Vec::new();
    for others in [0, 1, 3] {
        (0..others).for_each(|_| trains(&mut phone));
        phone.starts_workout("Big day");
        phone.logs_set();
        phone.logs_set();

        let shown = phone.gym();
        let open = shown.shown().workout().unwrap().unwrap();
        let for_the_rack =
            queued_bodies_read(&folder, |gym| gym.unsent_sets("1.0.0", open).is_ok());
        let for_the_log = queued_bodies_read(&folder, |gym| {
            matches!(gym.unsent_workouts("1.0.0"), Ok(Ok(_)))
        });
        read.push((for_the_rack, for_the_log));
        phone.finishes_workout();
    }
    assert_eq!(read, [(4, 6), (4, 20), (4, 46)]);
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_drawing_of_the_gym_takes_beside_what_waits_is_told() {
    let services = Services::new();
    for account in [None, Some("John Doe")] {
        let folder = Folder::new("drawing_measured");
        let mut phone = match account {
            None => WholePhone::new(&folder, &services),
            Some(_) => WholePhone::signed_in(&folder, &services),
        };
        phone.comes_to_the_front();
        phone.makes_routine("Big day");
        phone.down = Some(Lane::Gym);

        for waiting in [0, 10, 90, 200] {
            for _ in 0..waiting {
                phone.starts_workout("Big day");
                (0..20).for_each(|_| phone.logs_set());
                phone.finishes_workout();
            }

            phone.starts_workout("Big day");
            (0..20).for_each(|_| phone.logs_set());
            let drawings = (0..20).map(|_| {
                let started = Instant::now();
                phone.gym();
                started.elapsed()
            });
            let least = drawings.min().unwrap();
            println!("account {account:?}, {waiting} more workouts wait: drawn in {least:?}");
            phone.finishes_workout();
        }
    }
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_set_takes_to_be_written_and_drawn_after_years_of_training_is_told() {
    let services = Services::new();
    for account in [None, Some("John Doe")] {
        let folder = Folder::new("sets_measured");
        let mut phone = match account {
            None => WholePhone::new(&folder, &services),
            Some(_) => WholePhone::signed_in(&folder, &services),
        };
        phone.comes_to_the_front();
        phone.makes_routine("Big day");

        for years in [1, 3, 6] {
            while phone.gym().shown().logbook().unwrap().workouts().len() < years * 100 {
                phone.starts_workout("Big day");
                (0..20).for_each(|_| phone.logs_set());
                phone.finishes_workout();
            }

            phone.starts_workout("Big day");
            let mut written = vec![];
            let mut drawn = vec![];
            for _ in 0..40 {
                let gym = phone.gym();
                let open = gym.shown().workout().unwrap().unwrap();
                let set = NewSet::new(open.movements()[0].next_set());

                let started = Instant::now();
                let answer = phone.device.log_set(&gym, open.id().clone(), Ok(set));
                written.push(started.elapsed());

                let started = Instant::now();
                phone.gym();
                drawn.push(started.elapsed());
                phone.follow(answer.turn().clone());
            }
            phone.finishes_workout();

            written.sort();
            drawn.sort();
            println!(
                "account {account:?}, {years} years: a set written in {:?} (least {:?}), drawn in {:?} (least {:?})",
                written[20], written[0], drawn[20], drawn[0]
            );
        }
    }
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_it_takes_to_tell_what_is_unsent_beside_three_hundred_workouts_is_told() {
    let services = Services::new();
    let folder = Folder::new("unsent_measured");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    let trains_long = |phone: &mut WholePhone<'_>| {
        phone.starts_workout("Big day");
        for _ in 0..20 {
            phone.logs_set();
        }
        phone.finishes_workout();
    };
    for _ in 0..300 {
        trains_long(&mut phone);
    }

    for waiting in [0, 1, 300] {
        phone.down = None;
        phone.comes_to_the_front();
        phone.down = Some(Lane::Gym);
        for _ in 0..waiting {
            trains_long(&mut phone);
        }

        for _ in 0..3 {
            let started = Instant::now();
            let unsent = phone.unsent_workouts();
            let told = started.elapsed();
            let marked = unsent.iter().filter(|is_unsent| **is_unsent).count();
            println!("{waiting} wait, {marked} marked: the log and its marks in {told:?}");
        }
    }
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_sixty_workouts_take_to_be_pushed_and_to_arrive_is_told() {
    let services = Services::new();
    let folder = Folder::new("workouts_pushed");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.down = Some(Lane::Gym);
    for _ in 0..60 {
        phone.starts_workout("Big day");
        for _ in 0..15 {
            phone.logs_set();
        }
        phone.finishes_workout();
    }

    phone.down = None;
    let started = Instant::now();
    phone.comes_to_the_front();
    println!("pushed in {:?}", started.elapsed());
    let sent = phone.unsent_workouts();
    assert!(!sent.contains(&true));

    for round in 0..60 {
        let folder = Folder::new(&format!("workouts_arrive_{round}"));
        let mut arriving = WholePhone::signed_in(&folder, &services);
        let started = Instant::now();
        arriving.comes_to_the_front();
        println!("arrived in {:?}", started.elapsed());
        assert_eq!(arriving.unsent_workouts(), sent);
    }
}
