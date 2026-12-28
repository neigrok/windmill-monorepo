use std::fs;

use device_account::account_desk::{AccountDesk, Standstill};
use device_account::phone_file::{KeptSignOut, PhoneFile};
use device_account::phone_stores::PhoneStores;
use device_app::account::Progress;
use device_app::store_on_phone::{StoreOnPhone, Tried};
use device_app::turn::Lane;
use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::store::DataPlace;
use device_roadmap::roadmaps::Roadmaps;
use sync_core::id::AccountId;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::queries::due::{Due, DueQuery};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction, WritePlan};

use crate::pages::{Folder, WhoseItIs, WritePage};
use crate::whole_phone::{Services, WholePhone};

// What a process met before it ended.
struct Ended {
    is_at_rest: bool,
    // How many changes the last question counted, in all stores.
    asked: Option<u64>,
    // The step after which the answer was kept in the phone's file.
    kept_after: Option<usize>,
    steps: usize,
}

// One process of a phone no service of which can be reached. John leaves in it, or it takes up what one before it left. It ends at rest, or after so many steps: whatever it held in its mind is gone then.
struct Process {
    answer: SignOutAnswer,
    begins: bool,
    steps: usize,
    // After so many steps the person writes one more page.
    writes_after: Option<usize>,
}

impl Process {
    fn run(&self, folder: &Folder) -> Ended {
        assert!(self.steps <= 100, "no process before this one came to rest");

        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        let roadmap = Roadmaps::new(&place, presence).unwrap();
        let journal = Journal::new(&place, presence).unwrap();
        let gym = Gym::new(&place, presence).unwrap();
        let phone = PhoneFile::new(&place.made_store("phone").unwrap()).unwrap();
        let beside = vec![journal.store(), gym.store()];
        let stores = PhoneStores::new("1.0.0", &phone, roadmap.store(), beside);

        let account = AccountId::new("John Doe").unwrap();
        let mut credentials = vec![account.clone()];
        let mut desk = AccountDesk::new();
        match self.begins {
            true => desk.begin_sign_out(account),
            false => desk.resume(),
        }

        let mut ended = Ended {
            is_at_rest: false,
            asked: None,
            kept_after: None,
            steps: 0,
        };
        for step in 0..=self.steps {
            if self.writes_after == Some(step) {
                let whose = journal.store().read(WhoseItIs).unwrap().into_parts().0;
                let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
                let page = WritePage {
                    day: "2026-01-03".to_owned(),
                    is_held: false,
                };
                journal.store().write(WritePlan::new(whose, moment), page).unwrap();
            }
            if step == self.steps {
                return ended;
            }

            ended.steps += 1;
            match desk.step(&stores, &credentials).unwrap() {
                None => {}
                Some(Standstill::Sends) => desk.stop_sending(),
                Some(Standstill::AsksToLeave(question)) => {
                    let changes = question.unsent().iter().map(|unsent| unsent.changes());
                    ended.asked = Some(changes.sum());
                    desk.chosen_to_leave(self.answer);
                }
                Some(Standstill::Forgets(account)) => credentials.retain(|kept| *kept != account),
                Some(Standstill::Clears(product)) => desk.cleared(product),
                Some(Standstill::Rests) => {
                    ended.is_at_rest = true;
                    return ended;
                }
                Some(
                    other @ (Standstill::Greets(_)
                    | Standstill::Asks(_)
                    | Standstill::Waits(_)
                    | Standstill::Taken(_)),
                ) => panic!("nobody signs in: {other:?}"),
            }

            let is_kept = phone.answered_sign_out().unwrap() != KeptSignOut::Nothing;
            if is_kept && ended.kept_after.is_none() {
                ended.kept_after = Some(ended.steps);
            }
        }
        unreachable!("the last step returns")
    }
}

// John is signed in, with a page and a routine that no service has.
fn phone_with_unsent_work(folder: &Folder, services: &Services) {
    WholePhone::new(folder, services).signs_in("John Doe");

    let place = DataPlace::new(folder.path(), folder.path());
    let journal = Journal::new(&place, Presence::new(true)).unwrap();
    let whose = journal.store().read(WhoseItIs).unwrap().into_parts().0;
    let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
    let page = WritePage {
        day: "2026-01-02".to_owned(),
        is_held: false,
    };
    journal.store().write(WritePlan::new(whose, moment), page).unwrap();

    let mut phone = WholePhone::new(folder, services);
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Small day");
}

// John signs in on the phone, again or for the first time since, and all it holds of his is sent.
fn returns(folder: &Folder, services: &Services) {
    let mut phone = WholePhone::new(folder, services);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.signs_in("John Doe"), rests);
    phone.comes_to_the_front();
}

fn page_count(services: &Services) -> usize {
    let counts = services.counts(Lane::Journal);
    let pages = counts.iter().find_map(|count| count.strip_prefix("page "));
    pages.map_or(0, |pages| pages.parse().unwrap())
}

#[test]
fn a_discard_that_dies_after_any_step_ends_as_it_was_answered_and_asks_nobody_again() {
    let mut deaths = 0;
    let mut goes_on = 0;

    loop {
        let folder = Folder::new(&format!("leaving_{deaths}"));
        let services = Services::new();
        phone_with_unsent_work(&folder, &services);
        let process = |begins: bool, steps: usize| Process {
            answer: SignOutAnswer::Discard,
            begins,
            steps,
            writes_after: None,
        };

        let first = process(true, deaths).run(&folder);
        let second = process(false, 100).run(&folder);
        assert!(second.is_at_rest, "after {deaths} steps");
        assert_eq!(second.asked, None, "after {deaths} steps");
        returns(&folder, &services);

        // Until the answer is kept nobody has left, and John goes on as he was.
        let kept = usize::from(first.kept_after.is_none());
        assert_eq!(page_count(&services), kept, "after {deaths} steps");
        assert_eq!(
            services.counts(Lane::Gym).len(),
            kept,
            "after {deaths} steps"
        );
        if first.is_at_rest {
            break;
        }
        goes_on += usize::from(first.kept_after.is_some());
        deaths += 1;
    }
    assert!(goes_on > 6, "it was taken up {goes_on} times alone");
}

#[test]
fn a_keep_that_dies_after_any_step_loses_nothing() {
    let mut deaths = 0;

    loop {
        let folder = Folder::new(&format!("keeping_{deaths}"));
        let services = Services::new();
        phone_with_unsent_work(&folder, &services);
        let process = |begins: bool, steps: usize| Process {
            answer: SignOutAnswer::Keep,
            begins,
            steps,
            writes_after: None,
        };

        let first = process(true, deaths).run(&folder);
        assert!(process(false, 100).run(&folder).is_at_rest);
        returns(&folder, &services);

        assert_eq!(page_count(&services), 1, "after {deaths} steps");
        assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
        if first.is_at_rest {
            break;
        }
        deaths += 1;
    }
}

// The answer is of a page and a routine. The page written after it, before the process dies, is asked about with them, and nothing goes by the old answer.
#[test]
fn a_page_written_between_the_answer_and_the_kill_is_asked_about_again() {
    let folder = Folder::new("written_before_the_kill");
    let services = Services::new();
    phone_with_unsent_work(&folder, &services);
    let discards = |steps: usize, writes_after: Option<usize>| Process {
        answer: SignOutAnswer::Discard,
        begins: true,
        steps,
        writes_after,
    };
    let rehearsal_folder = Folder::new("rehearsed");
    phone_with_unsent_work(&rehearsal_folder, &services);
    let rehearsed = discards(100, None).run(&rehearsal_folder);
    let kept_after = rehearsed.kept_after.unwrap();

    let first = discards(kept_after, Some(kept_after)).run(&folder);
    assert_eq!((first.asked, first.kept_after), (Some(2), Some(kept_after)));
    let second = Process {
        answer: SignOutAnswer::Keep,
        begins: false,
        steps: 100,
        writes_after: None,
    };
    let second = second.run(&folder);
    assert!(second.is_at_rest);
    assert_eq!(second.asked, Some(3));

    returns(&folder, &services);
    assert_eq!(page_count(&services), 2);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
}

// Wherever the page falls it is asked about, or it stays: under John's name where he has left already, and nobody's where the journal is nobody's.
#[test]
fn a_discard_takes_no_page_that_its_question_did_not_count() {
    let mut writes_after = 0;

    loop {
        let folder = Folder::new(&format!("written_leaving_{writes_after}"));
        let services = Services::new();
        phone_with_unsent_work(&folder, &services);

        let discards = Process {
            answer: SignOutAnswer::Discard,
            begins: true,
            steps: 100,
            writes_after: Some(writes_after),
        };
        let ended = discards.run(&folder);
        assert!(ended.is_at_rest);
        if ended.steps <= writes_after {
            break;
        }
        returns(&folder, &services);

        let is_counted = ended.asked == Some(3);
        assert_eq!(
            page_count(&services) == 0,
            is_counted,
            "after {writes_after} steps"
        );
        writes_after += 1;
    }
    assert!(writes_after > 6, "{writes_after}");
}

#[derive(Clone)]
struct ReadDue;

impl ReadingFunction for ReadDue {
    type Answer = Due;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Due, TurnError> {
        store.read(&DueQuery::new("1.0.0"))
    }
}

// A page that could still be taken back goes with the rest, while the services are waited for.
#[test]
fn nothing_is_held_any_more_once_somebody_asks_to_leave() {
    let folder = Folder::new("held_as_one_leaves");
    let services = Services::new();
    WholePhone::new(&folder, &services).signs_in("John Doe");
    let place = DataPlace::new(folder.path(), folder.path());
    let presence = Presence::new(true);
    let roadmap = Roadmaps::new(&place, presence).unwrap();
    let journal = Journal::new(&place, presence).unwrap();
    let gym = Gym::new(&place, presence).unwrap();
    let phone = PhoneFile::new(&place.made_store("phone").unwrap()).unwrap();
    let beside = vec![journal.store(), gym.store()];
    let stores = PhoneStores::new("1.0.0", &phone, roadmap.store(), beside);

    let whose = journal.store().read(WhoseItIs).unwrap().into_parts().0;
    let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
    let page = WritePage {
        day: "2026-01-02".to_owned(),
        is_held: true,
    };
    journal.store().write(WritePlan::new(whose, moment), page).unwrap();
    let first_hold = || journal.store().read(ReadDue).unwrap().into_parts().0.first_hold();
    assert!(first_hold().is_some());

    let john = AccountId::new("John Doe").unwrap();
    let mut desk = AccountDesk::new();
    desk.begin_sign_out(john.clone());
    let standstill = desk.step(&stores, &[john]).unwrap();
    assert_eq!(standstill, Some(Standstill::Sends));
    assert_eq!(first_hold(), None);
}

// The process of a sign-out ended before the first store left, and somebody else signs in as the first thing of the next. Every service can be reached, and still none is sent anything of the person who leaves.
#[test]
fn a_sign_out_that_was_answered_ends_before_the_next_person_signs_in() {
    for answer in [SignOutAnswer::Keep, SignOutAnswer::Discard] {
        let folder = Folder::new(&format!("another_after_{answer:?}"));
        let services = Services::new();
        phone_with_unsent_work(&folder, &services);
        let process = |steps: usize| Process {
            answer,
            begins: true,
            steps,
            writes_after: None,
        };
        let mut steps = 1;
        let mut first = process(steps).run(&folder);
        while first.kept_after.is_none() {
            steps += 1;
            first = process(steps).run(&folder);
        }
        assert!(!first.is_at_rest);

        let mut phone = WholePhone::new(&folder, &services);
        phone.credentials.push(AccountId::new("John Doe").unwrap());
        let rests = Progress::Stands(Standstill::Rests);
        assert_eq!(phone.signs_in("Jane Doe"), rests);
        phone.comes_to_the_front();
        assert_eq!(phone.credentials, [AccountId::new("Jane Doe").unwrap()]);
        assert_eq!(services.behind(Lane::Journal).records(), [""; 0]);
        assert_eq!(services.behind(Lane::Gym).records(), [""; 0]);

        phone.leaves("Jane Doe");
        assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);
        assert_eq!(phone.signs_in("John Doe"), rests);
        phone.comes_to_the_front();
        let is_kept = usize::from(answer == SignOutAnswer::Keep);
        assert_eq!(page_count(&services), is_kept);
        assert_eq!(services.counts(Lane::Gym).len(), is_kept);
    }
}

// Whether the seat, the journal and the gym are somebody's.
fn held_stores(folder: &Folder) -> [bool; 3] {
    let place = DataPlace::new(folder.path(), folder.path());
    let presence = Presence::new(true);
    let roadmap = Roadmaps::new(&place, presence).unwrap();
    let journal = Journal::new(&place, presence).unwrap();
    let gym = Gym::new(&place, presence).unwrap();

    [roadmap.store(), journal.store(), gym.store()].map(|store| {
        let whose = store.read(WhoseItIs).unwrap().into_parts().0;
        whose.is_some_and(|binding| binding.account().is_some())
    })
}

// The phone's own file is broken with the answer in it and set aside, and the stores alone tell how far the sign-out came. Nobody can prove a Discard any more.
#[test]
fn a_discard_whose_answer_is_lost_goes_on_as_a_keep_or_leaves_its_person_signed_in() {
    let mut deaths = 0;
    let mut half_left = 0;

    loop {
        let folder = Folder::new(&format!("answer_lost_{deaths}"));
        let services = Services::new();
        phone_with_unsent_work(&folder, &services);
        let process = |begins: bool, steps: usize| Process {
            answer: SignOutAnswer::Discard,
            begins,
            steps,
            writes_after: None,
        };

        let first = process(true, deaths).run(&folder);
        let [seat, journal, gym] = held_stores(&folder);
        fs::write(
            folder.path().join("stores/phone/phone.db"),
            "Original entity ".repeat(100),
        )
        .unwrap();
        for file in ["phone.db-wal", "phone.db-shm"] {
            let _ = fs::remove_file(folder.path().join("stores/phone").join(file));
        }

        let phone = WholePhone::new(&folder, &services);
        assert_eq!(
            phone.device.set_store_aside(StoreOnPhone::Phone).0,
            Tried::Opens
        );
        drop(phone);
        let second = process(false, 100).run(&folder);
        assert!(second.is_at_rest, "after {deaths} steps");
        assert_eq!(second.asked, None, "after {deaths} steps");
        assert_eq!(held_stores(&folder), [seat; 3], "after {deaths} steps");

        returns(&folder, &services);
        assert_eq!(page_count(&services) == 1, journal, "after {deaths} steps");
        let has_routine = !services.counts(Lane::Gym).is_empty();
        assert_eq!(has_routine, gym, "after {deaths} steps");
        if first.is_at_rest {
            break;
        }
        half_left += usize::from(!seat && (journal || gym));
        deaths += 1;
    }
    assert!(half_left > 1, "{half_left}");
}
