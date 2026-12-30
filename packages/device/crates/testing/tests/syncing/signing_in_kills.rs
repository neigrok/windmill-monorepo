use device_account::account_desk::{AccountDesk, Standstill};
use device_account::phone_file::PhoneFile;
use device_account::phone_stores::{PhoneStores, SignedIn};
use device_app::account::Progress;
use device_app::turn::Lane;
use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::store::DataPlace;
use device_roadmap::roadmaps::Roadmaps;
use sync_core::id::AccountId;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::instance::presence::Presence;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::function::WritePlan;

use crate::closing_kills::files_with;
use crate::pages::{Folder, WhoseItIs, WritePage};
use crate::whole_phone::{Services, WholePhone};

// How a process ended, and what it met before.
struct Ended {
    is_at_rest: bool,
    has_asked: bool,
    // How many pages the last question counted.
    asked_pages: Option<u64>,
    steps: usize,
}

// One process of a phone, which signs John in and answers what is asked. It ends at rest, or after so many steps: whatever it held in its mind is gone then, and what its stores hold stays.
struct Process {
    choice: SignInChoice,
    begins: bool,
    steps: usize,
    // After so many steps the person writes one more page.
    writes_after: Option<usize>,
}

impl Process {
    fn run(&self, folder: &Folder, services: &Services) -> Ended {
        assert!(self.steps <= 100, "no process before this one came to rest");

        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        let roadmap = Roadmaps::new(&place, presence).unwrap();
        let journal = Journal::new(&place, presence).unwrap();
        let gym = Gym::new(&place, presence).unwrap();
        let phone = PhoneFile::new(&place).unwrap();
        let beside = vec![journal.store(), gym.store()];
        let stores = PhoneStores::new("1.0.0", &place, &phone, roadmap.store(), beside);

        let account = AccountId::new("John Doe").unwrap();
        let mut credentials = vec![account.clone()];
        let mut desk = AccountDesk::new();
        match self.begins {
            true => desk.begin(WholePhone::person(account.clone())),
            false => desk.resume(),
        }

        let mut ended = Ended {
            is_at_rest: false,
            has_asked: false,
            asked_pages: None,
            steps: 0,
        };
        for step in 0..self.steps {
            if self.writes_after == Some(step) {
                let whose = journal.store().read(WhoseItIs).unwrap().into_parts().0;
                let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
                let page = WritePage::new("2026-01-03", false);
                journal.store().write(WritePlan::new(whose, moment), page).unwrap();
            }

            ended.steps += 1;
            match desk.step(&stores, &credentials).unwrap() {
                None => {}
                Some(Standstill::Greets(hellos)) => {
                    let answers = hellos.iter().map(|hello| {
                        let lanes = [Lane::Journal, Lane::Gym, Lane::Roadmap];
                        let product = hello.product().as_str();
                        let lane = lanes.into_iter().find(|lane| lane.product() == product);
                        let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
                        let service = services.behind(lane.unwrap());
                        let (status, body) = service.answer(&hello.request(), moment.wall());
                        let answer = ServerAnswer::new(status, &body, moment.clone(), moment);
                        (hello.product().clone(), Some(answer))
                    });
                    let answers: Vec<_> = answers.collect();
                    desk.welcomed(&stores, &account, &answers);
                }
                Some(Standstill::Asks(question)) => {
                    let mut asked = question.asked().iter();
                    let journal = asked.find(|work| work.product().as_str() == "journal");
                    let pages = journal.and_then(|work| work.records().get("page"));
                    ended.asked_pages = pages.copied();
                    ended.has_asked = true;
                    desk.chosen(self.choice);
                }
                Some(Standstill::Forgets(account)) => credentials.retain(|kept| *kept != account),
                Some(Standstill::Clears(product)) => desk.cleared(product),
                Some(Standstill::Rests) => {
                    ended.is_at_rest = true;
                    return ended;
                }
                Some(
                    other @ (Standstill::Waits(_)
                    | Standstill::Taken(_)
                    | Standstill::Sends
                    | Standstill::AsksToLeave(_)
                    | Standstill::Calls { .. }
                    | Standstill::NotClosed(_)),
                ) => {
                    panic!("nothing stands in the way: {other:?}")
                }
            }
        }
        ended
    }
}

// A journal and a gym with work on this phone, and an account whose own services know a page and a routine already.
fn phone_with_work(folder: &Folder, services: &Services, test: &str) {
    let other_folder = Folder::new(&format!("{test}_other"));
    let mut other = WholePhone::new(&other_folder, services);
    other.signs_in("John Doe");
    other.writes_page("2026-01-01");
    other.makes_routine("Big day");

    let mut phone = WholePhone::new(folder, services);
    phone.writes_page("2026-01-02");
    phone.makes_routine("Small day");
}

fn page_and_routine_counts(services: &Services) -> [bool; 2] {
    [
        services.counts(Lane::Journal).contains(&"page 2".to_owned()),
        services.counts(Lane::Gym) == ["routine 2"],
    ]
}

fn sends_all(folder: &Folder, services: &Services) {
    WholePhone::new(folder, services).comes_to_the_front();
}

#[test]
fn a_sign_in_that_dies_after_any_step_goes_on_and_loses_nothing_that_is_added() {
    let mut deaths = 0;

    loop {
        let test = format!("added_{deaths}");
        let folder = Folder::new(&test);
        let services = Services::new();
        phone_with_work(&folder, &services, &test);
        let process = |begins: bool, steps: usize| Process {
            choice: SignInChoice::Add,
            begins,
            steps,
            writes_after: None,
        };

        let first = process(true, deaths).run(&folder, &services);
        // One that died before the seat remembered the sign-in left none to go on with.
        let begins = deaths == 0;
        assert!(
            process(begins, 100).run(&folder, &services).is_at_rest,
            "after {deaths} steps"
        );
        sends_all(&folder, &services);

        assert_eq!(
            page_and_routine_counts(&services),
            [true, true],
            "after {deaths} steps"
        );
        // The process that began it kept who it is, and the one after it was told of an account alone.
        let john = WholePhone::person(AccountId::new("John Doe").unwrap());
        assert_eq!(
            WholePhone::new(&folder, &services).device.signed_in().0,
            Some(SignedIn::Account(john)),
            "after {deaths} steps"
        );
        if first.is_at_rest {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 6, "it died after {deaths} steps alone");
}

// The new phone has no credential, so the sign-in ends there, and its person begins it anew. What of it was joined to the account already is the account's, and waits for them.
#[test]
fn a_phone_copied_after_any_step_of_a_sign_in_loses_nothing_and_names_nobody_who_is_not_signed_in()
{
    let mut deaths = 0;
    let mut paused = 0;

    loop {
        let test = format!("copied_{deaths}");
        let folder = Folder::new(&test);
        let services = Services::new();
        phone_with_work(&folder, &services, &test);
        let first = Process {
            choice: SignInChoice::Add,
            begins: true,
            steps: deaths,
            writes_after: None,
        };
        let first = first.run(&folder, &services);
        let copy = folder.copied(&format!("{test}_new"));

        let mut new = WholePhone::new(&copy, &services);
        new.is_let_in = false;
        let rests = Progress::Stands(Standstill::Rests);
        assert_eq!(new.resumes(), rests, "after {deaths} steps");
        let john = WholePhone::person(AccountId::new("John Doe").unwrap());
        let address = "john.doe@example.com";
        match new.device.signed_in().0.unwrap() {
            SignedIn::Paused(person) => {
                assert_eq!(person, john, "after {deaths} steps");
                paused += 1;
            }
            signed_in @ (SignedIn::Nobody | SignedIn::Account(_)) => {
                assert_eq!(signed_in, SignedIn::Nobody, "after {deaths} steps");
                let named = files_with(copy.path(), &[address]);
                assert_eq!(named, [""; 0], "after {deaths} steps");
            }
        }

        new.is_let_in = true;
        let mut signed_in = new.signs_in("John Doe");
        if let Progress::Stands(Standstill::Asks(_)) = signed_in {
            signed_in = new.answers(SignInChoice::Add);
        }
        assert_eq!(signed_in, rests, "after {deaths} steps");
        new.comes_to_the_front();
        assert_eq!(
            page_and_routine_counts(&services),
            [true, true],
            "after {deaths} steps"
        );
        let [days, routines, _] = new.shown();
        assert_eq!(days, ["2026-01-01", "2026-01-02"], "after {deaths} steps");
        assert_eq!(routines.len(), 2, "after {deaths} steps");
        if first.is_at_rest {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 6, "it was copied after {deaths} steps alone");
    assert!(paused > 1, "it was signed in {paused} times alone");
}

// The answer is given to the process that asked. The one after it asks again of every store that is not joined yet, and nothing there goes by the old answer.
#[test]
fn a_discard_is_not_carried_into_the_next_process() {
    let mut deaths = 1;
    let mut asked_again = 0;

    loop {
        let test = format!("discarded_{deaths}");
        let folder = Folder::new(&test);
        let services = Services::new();
        phone_with_work(&folder, &services, &test);
        let process = |choice: SignInChoice, begins: bool, steps: usize| Process {
            choice,
            begins,
            steps,
            writes_after: None,
        };

        let first = process(SignInChoice::Discard, true, deaths).run(&folder, &services);
        let second = process(SignInChoice::Add, false, 100).run(&folder, &services);
        sends_all(&folder, &services);
        assert!(second.is_at_rest, "after {deaths} steps");

        let [has_page, has_routine] = page_and_routine_counts(&services);
        assert_eq!(second.has_asked, has_routine, "after {deaths} steps");
        assert!(has_routine || !has_page, "after {deaths} steps");
        if first.is_at_rest {
            assert!(!second.has_asked);
            break;
        }
        asked_again += usize::from(first.has_asked && second.has_asked);
        deaths += 1;
    }
    assert!(asked_again > 1, "{asked_again}");
}

// What a run cut short had bound is the account's: it stays under its name and comes back with it, and nothing of it is sent once the person turned away.
#[test]
fn a_sign_in_that_dies_after_any_step_can_be_turned_away_and_begun_anew() {
    let mut deaths = 1;

    loop {
        let test = format!("cancelled_{deaths}");
        let folder = Folder::new(&test);
        let services = Services::new();
        phone_with_work(&folder, &services, &test);
        let process = |steps: usize| Process {
            choice: SignInChoice::Add,
            begins: true,
            steps,
            writes_after: None,
        };

        let first = process(deaths).run(&folder, &services);
        let mut phone = WholePhone::new(&folder, &services);
        phone.credentials.push(AccountId::new("John Doe").unwrap());
        let rests = Progress::Stands(Standstill::Rests);
        assert_eq!(phone.turns_away("John Doe"), rests);
        phone.comes_to_the_front();
        let is_over = !phone.credentials.is_empty();
        let sent = page_and_routine_counts(&services);
        assert_eq!(sent, [is_over; 2], "after {deaths} steps");

        assert!(process(100).run(&folder, &services).is_at_rest);
        sends_all(&folder, &services);
        assert_eq!(
            page_and_routine_counts(&services),
            [true, true],
            "after {deaths} steps"
        );
        if first.is_at_rest {
            break;
        }
        deaths += 1;
    }
}

// A page may be written while the question stands, and in the moment between the answer and the binding.
#[test]
fn a_discard_takes_a_page_only_where_the_question_counted_it() {
    let mut writes_after = 0;

    loop {
        let test = format!("written_{writes_after}");
        let folder = Folder::new(&test);
        let services = Services::new();
        phone_with_work(&folder, &services, &test);

        let discards = Process {
            choice: SignInChoice::Discard,
            begins: true,
            steps: 100,
            writes_after: Some(writes_after),
        };
        let ended = discards.run(&folder, &services);
        assert!(ended.is_at_rest);
        if ended.steps <= writes_after {
            break;
        }
        sends_all(&folder, &services);

        let [has_landed, _] = page_and_routine_counts(&services);
        assert_eq!(
            has_landed,
            ended.asked_pages != Some(2),
            "after {writes_after} steps"
        );
        writes_after += 1;
    }
    assert!(writes_after > 6, "{writes_after}");
}
