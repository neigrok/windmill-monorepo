use std::fs;
use std::path::Path;

use device_account::account_desk::{AccountDesk, Standstill};
use device_account::closing::{KeptClosing, NotClosed};
use device_account::phone_file::PhoneFile;
use device_account::phone_stores::PhoneStores;
use device_app::account::Progress;
use device_app::turn::Lane;
use device_gym::gym::Gym;
use device_journal::journal::Journal;
use device_kit::day::EpochMillis;
use device_kit::service_call::ServiceAnswer;
use device_kit::store::DataPlace;
use device_roadmap::roadmaps::Roadmaps;
use rusqlite::Connection;
use sync_core::id::AccountId;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::instance::presence::Presence;
use sync_replica::model::device_meta::CleanupToken;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, WhoseItIs};
use crate::whole_phone::{Services, WholePhone};

// What the person does first in a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    Deletes,
    // Nothing: it goes on with what a process before it left.
    Resumes,
    SignsIn,
}

// One process of John's phone. It ends where nothing goes on without a person, or after so many steps: whatever it held in its mind is gone then, and an answer that was on its way with it.
struct Process<'p> {
    folder: &'p Folder,
    services: &'p Services,
    word: Word,
    steps: usize,
}

// How it ended.
#[derive(Debug)]
struct Ended {
    // Where it came to rest, and none where it died.
    rests: Option<Standstill>,
    steps: usize,
    // The step after which the phone's file said that the account is closed.
    closed_after: Option<usize>,
}

impl Process<'_> {
    // The accounts whose credential the phone keeps outlive the process.
    fn run(&self, credentials: &mut Vec<AccountId>) -> Ended {
        assert!(self.steps <= 100, "no process before this one came to rest");

        let place = DataPlace::new(self.folder.path(), self.folder.path());
        let presence = Presence::new(true);
        let roadmap = Roadmaps::new(&place, presence).unwrap();
        let journal = Journal::new(&place, presence).unwrap();
        let gym = Gym::new(&place, presence).unwrap();
        let phone = PhoneFile::new(&place).unwrap();
        let beside = vec![journal.store(), gym.store()];
        let stores = PhoneStores::new("1.0.0", &place, &phone, roadmap.store(), beside);

        let john = AccountId::new("John Doe").unwrap();
        let mut desk = AccountDesk::new();
        match self.word {
            Word::Deletes => desk.begin_closing(john.clone()),
            Word::Resumes => desk.resume(),
            Word::SignsIn => {
                self.services.accounts.lets_in("John Doe");
                credentials.retain(|kept| *kept != john);
                credentials.push(john.clone());
                desk.begin(WholePhone::person(john.clone()));
            }
        }

        let mut ended = Ended {
            rests: None,
            steps: 0,
            closed_after: None,
        };
        let mut on_its_way: Option<(u16, Vec<u8>)> = None;
        while ended.steps < self.steps {
            ended.steps += 1;
            if let Some((status, body)) = on_its_way.take() {
                desk.closing_answered(ServiceAnswer::new(Some((status, &body))));
                continue;
            }

            match desk.step(&stores, credentials).unwrap() {
                None => {}
                Some(Standstill::Calls { account, call }) => {
                    assert_eq!(phone.closing(), Ok(KeptClosing::Asked(account.clone())));
                    on_its_way = Some(self.services.accounts.answer(
                        &account,
                        &call,
                        credentials.contains(&account),
                    ));
                }
                Some(Standstill::Greets(hellos)) => {
                    let answers = hellos.iter().map(|hello| {
                        let moment = ClockReading::new(1_800_000_000_000, 0, "first boot");
                        let service = self.services.behind(Lane::serving(hello.product()));
                        let (status, body) = service.answer(&hello.request(), moment.wall());
                        let answer = ServerAnswer::new(status, &body, moment.clone(), moment);
                        (hello.product().clone(), Some(answer))
                    });
                    let answers: Vec<_> = answers.collect();
                    desk.welcomed(&stores, &john, &answers);
                }
                Some(Standstill::Forgets(account)) => credentials.retain(|kept| *kept != account),
                Some(Standstill::Clears(product)) => desk.cleared(product),
                Some(rests @ (Standstill::Rests | Standstill::NotClosed(_))) => {
                    ended.rests = Some(rests);
                    return ended;
                }
                Some(
                    other @ (Standstill::Asks(_)
                    | Standstill::Sends
                    | Standstill::AsksToLeave(_)
                    | Standstill::Waits(_)
                    | Standstill::Taken(_)),
                ) => panic!("nothing is asked of a person: {other:?}"),
            }

            let is_closed = matches!(phone.closing().unwrap(), KeptClosing::Closed(_));
            if is_closed && ended.closed_after.is_none() {
                ended.closed_after = Some(ended.steps);
            }
        }
        ended
    }
}

// Whose the three stores are, by the handle of the seat each has now.
fn handles(folder: &Folder) -> [String; 3] {
    let place = DataPlace::new(folder.path(), folder.path());
    let presence = Presence::new(true);
    let roadmap = Roadmaps::new(&place, presence).unwrap();
    let journal = Journal::new(&place, presence).unwrap();
    let gym = Gym::new(&place, presence).unwrap();

    [roadmap.store(), journal.store(), gym.store()].map(|store| {
        let whose = store.read(WhoseItIs).unwrap().into_parts().0.unwrap();
        whose.handle().as_str().to_owned()
    })
}

type Rows = Vec<(Vec<u8>, Vec<u8>)>;

// All that the three stores keep under those handles, byte for byte, or all they keep.
fn rows(folder: &Folder, under: Option<&[String; 3]>) -> [Rows; 3] {
    let place = DataPlace::new(folder.path(), folder.path());

    [0, 1, 2].map(|at| {
        let store = Connection::open(place.store(["roadmap", "journal", "gym"][at])).unwrap();
        let mut kept = store.prepare("SELECT place, value FROM body ORDER BY place").unwrap();
        let kept = kept.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        let kept = kept.unwrap().collect::<Result<Rows, _>>().unwrap();
        let named = |row: &(Vec<u8>, Vec<u8>)| under.is_none_or(|under| holds(&row.0, &under[at]));
        kept.into_iter().filter(named).collect()
    })
}

fn holds(bytes: &[u8], words: &str) -> bool {
    bytes.windows(words.len()).any(|held| held == words.as_bytes())
}

// The files on the phone that hold any of the words.
pub fn files_with(folder: &Path, words: &[&str]) -> Vec<String> {
    let mut found = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_with(&path, words));
            continue;
        }

        let held = fs::read(&path).unwrap();
        if words.iter().any(|words| holds(&held, words)) {
            found.push(path.file_name().unwrap().to_str().unwrap().to_owned());
        }
    }
    found
}

// A phone on which Jane left a routine that no service has, and a store that did not open was set aside. John is signed in, with a page that the services have and a routine that none has. It answers with the handles of Jane's seats and of his.
fn johns_phone(folder: &Folder, services: &Services) -> [[String; 3]; 2] {
    let of_jane = Services::new();
    let mut phone = WholePhone::new(folder, &of_jane);
    phone.signs_in("Jane Doe");
    phone.writes_page("2026-01-01");
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Kept routine");
    let janes = handles(folder);
    phone.leaves("Jane Doe");
    let left = phone.answers_to_leave(SignOutAnswer::Keep);
    assert_eq!(left, Progress::Stands(Standstill::Rests));
    drop(phone);

    let mut phone = WholePhone::new(folder, services);
    phone.signs_in("John Doe");
    phone.writes_page("2026-01-02");
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Small routine");
    let johns = handles(folder);
    drop(phone);

    let aside = folder.path().join("set_aside/journal-1");
    fs::create_dir_all(&aside).unwrap();
    fs::write(aside.join("journal.db"), "Original entity").unwrap();
    let file = PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap();
    for [_, journal, gym] in [&janes, &johns] {
        file.decline_keep(journal).unwrap();
        file.keep_coach_setup_answered(gym).unwrap();
    }
    for words in [
        "John Doe",
        "john.doe@example.com",
        "2026-01-02",
        "Small routine",
        "Original entity",
        &johns[2],
    ] {
        assert_ne!(files_with(folder.path(), &[words]), [""; 0], "{words}");
    }
    [janes, johns]
}

fn kept_closing(folder: &Folder) -> KeptClosing {
    PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap().closing().unwrap()
}

// Nothing of John's is anywhere on the phone, and all of Jane's stands.
fn assert_that_john_is_gone(folder: &Folder, handles: &[[String; 3]; 2], after: &str) {
    let [janes, johns] = handles;
    let [_, of_journal, of_gym] = johns;
    let his = [
        "John Doe",
        "john.doe@example.com",
        "2026-01-02",
        "Small routine",
        "Original entity",
        of_journal,
        of_gym,
    ];
    assert_eq!(files_with(folder.path(), &his), [""; 0], "{after}");
    assert!(!folder.path().join("set_aside").exists(), "{after}");

    let file = PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap();
    assert_eq!(file.closing(), Ok(KeptClosing::Nothing), "{after}");
    assert_eq!(file.is_keep_declined(&janes[1]), Ok(true), "{after}");
    assert_eq!(file.is_coach_setup_answered(&janes[2]), Ok(true), "{after}");
}

// It dies after each step in turn: before its service is asked, with the answer on its way, between any two stores, before the files that were set aside go and after. The service says again that it closed the account until that is erased, and the next process may come later than that.
#[test]
fn a_deletion_that_dies_after_any_step_takes_the_account_whole_or_touches_nothing_of_it() {
    for is_erased in [false, true] {
        let mut deaths = 0;
        let mut half_way = 0;
        let mut ends = vec![];

        loop {
            let after = format!("after {deaths} steps, and it is erased: {is_erased}");
            let folder = Folder::new(&format!("closing_{is_erased}_{deaths}"));
            let services = Services::new();
            let handles = johns_phone(&folder, &services);
            let janes = rows(&folder, Some(&handles[0]));
            assert!(janes.iter().all(|kept| !kept.is_empty()));
            let all = rows(&folder, None);

            let mut credentials = vec![AccountId::new("John Doe").unwrap()];
            let process = |word: Word, steps: usize| Process {
                folder: &folder,
                services: &services,
                word,
                steps,
            };
            let first = process(Word::Deletes, deaths).run(&mut credentials);
            assert_eq!(rows(&folder, Some(&handles[0])), janes, "{after}");
            let is_known = first.closed_after.is_some();
            if !is_known {
                assert_eq!(rows(&folder, None), all, "{after}");
                assert!(folder.path().join("set_aside").exists(), "{after}");
            }

            // Nobody may ever open the app again, so a store that John has left holds nothing of his already.
            let seats = self::handles(&folder);
            let his = rows(&folder, Some(&handles[1]));
            let left: Vec<usize> = (0..3).filter(|at| seats[*at] != handles[1][*at]).collect();
            assert!(left.iter().all(|at| his[*at].is_empty()), "{after}");
            half_way += usize::from(first.rests.is_none() && !left.is_empty());

            if is_erased {
                services.accounts.erases_what_it_closed();
            }
            let second = process(Word::Resumes, 100).run(&mut credentials);
            let file = PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap();
            assert_eq!(rows(&folder, Some(&handles[0])), janes, "{after}");
            let is_closed = services.accounts.is_closed("John Doe");
            if is_known || (is_closed && !is_erased) {
                assert_eq!(second.rests, Some(Standstill::Rests), "{after}");
                assert_eq!(credentials, [], "{after}");
                assert_that_john_is_gone(&folder, &handles, &after);
                let until = EpochMillis::new(1_802_592_000_000);
                assert_eq!(file.closed_until(), Ok(Some(until)), "{after}");
                ends.push("gone");
            } else if is_closed {
                let unconfirmed = Standstill::NotClosed(NotClosed::Unconfirmed);
                assert_eq!(second.rests, Some(unconfirmed), "{after}");
                assert_eq!(rows(&folder, None), all, "{after}");
                assert_eq!(file.closed_until(), Ok(None), "{after}");
                ends.push("not confirmed");
            } else {
                assert_eq!(second.rests, Some(Standstill::Rests), "{after}");
                assert_eq!(rows(&folder, None), all, "{after}");
                assert_eq!(kept_closing(&folder), KeptClosing::Nothing, "{after}");
                assert_eq!(credentials.len(), 1, "{after}");
                ends.push("untouched");
            }

            if first.rests.is_some() {
                break;
            }
            deaths += 1;
        }

        ends.dedup();
        match is_erased {
            true => assert_eq!(ends, ["untouched", "not confirmed", "gone"]),
            false => assert_eq!(ends, ["untouched", "gone"]),
        }
        assert!(deaths > 14, "it died after {deaths} steps alone");
        assert!(
            half_way > 3,
            "a store had been left at {half_way} deaths alone"
        );
    }
}

// Another phone is set up from this one after each step in turn, and has no session of John's. Whatever the old one had come to, there too the account goes whole, or nothing of it is touched until somebody knows what came of the deletion.
#[test]
fn a_phone_copied_after_any_step_of_a_deletion_takes_the_account_whole_or_touches_nothing_of_it() {
    let mut deaths = 0;
    let mut ends = vec![];

    loop {
        let after = format!("after {deaths} steps");
        let folder = Folder::new(&format!("closing_copied_{deaths}"));
        let services = Services::new();
        let handles = johns_phone(&folder, &services);
        let first = Process {
            folder: &folder,
            services: &services,
            word: Word::Deletes,
            steps: deaths,
        };
        let first = first.run(&mut vec![AccountId::new("John Doe").unwrap()]);

        // The stores are named anew as they open there, before anything is told apart in them.
        let copy = folder.copied(&format!("closing_copied_{deaths}_new"));
        self::handles(&copy);
        let janes = rows(&copy, Some(&handles[0]));
        assert!(janes.iter().all(|kept| !kept.is_empty()), "{after}");
        let all = rows(&copy, None);
        let on_the_copy = Process {
            folder: &copy,
            services: &services,
            word: Word::Resumes,
            steps: 100,
        };
        let asked = kept_closing(&copy);
        let ended = on_the_copy.run(&mut vec![]);

        assert_eq!(rows(&copy, Some(&handles[0])), janes, "{after}");
        if services.accounts.is_closed("John Doe") {
            assert_eq!(ended.rests, Some(Standstill::Rests), "{after}");
            assert_that_john_is_gone(&copy, &handles, &after);
            ends.push("gone");
        } else if asked == KeptClosing::Nothing {
            assert_eq!(ended.rests, Some(Standstill::Rests), "{after}");
            assert_eq!(rows(&copy, None), all, "{after}");
            ends.push("not asked for");
        } else {
            let unconfirmed = Standstill::NotClosed(NotClosed::Unconfirmed);
            assert_eq!(ended.rests, Some(unconfirmed), "{after}");
            assert_eq!(rows(&copy, None), all, "{after}");
            assert_eq!(kept_closing(&copy), asked, "{after}");
            ends.push("not confirmed");
        }

        if first.rests.is_some() {
            break;
        }
        deaths += 1;
    }

    ends.dedup();
    assert_eq!(ends, ["not asked for", "not confirmed", "gone"]);
    assert!(deaths > 14, "it was copied after {deaths} steps alone");
}

// Whoever signs in brings the account back at its service. What stood here goes first, and only then anything comes from there: whenever the process dies, nothing that came is deleted, and the account opens whole.
#[test]
fn a_sign_in_to_the_same_account_before_all_is_deleted_loses_nothing_of_what_it_brings_back() {
    let mut deaths = 0;
    let mut goes_on = 0;

    loop {
        let folder = Folder::new(&format!("closing_and_back_{deaths}"));
        let services = Services::new();
        let handles = johns_phone(&folder, &services);
        let mut credentials = vec![AccountId::new("John Doe").unwrap()];
        let process = |word: Word, steps: usize| Process {
            folder: &folder,
            services: &services,
            word,
            steps,
        };
        // Its service closed the account, and nothing went from the phone yet.
        let mut steps = 1;
        while process(Word::Deletes, steps).run(&mut credentials).closed_after.is_none() {
            services.accounts.lets_in("John Doe");
            steps += 1;
        }
        assert_eq!(
            rows(&folder, Some(&handles[1])).map(|kept| kept.is_empty()),
            [false; 3]
        );

        let first = process(Word::SignsIn, deaths).run(&mut credentials);
        let second = process(Word::Resumes, 100).run(&mut credentials);
        assert_eq!(
            second.rests,
            Some(Standstill::Rests),
            "after {deaths} steps"
        );
        let file = PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap();
        assert_eq!(file.closing(), Ok(KeptClosing::Nothing));
        assert!(!services.accounts.is_closed("John Doe"));

        // Where the process died before any store was signed in, the phone let the credential go, and John signs in once more.
        let is_signed_in = !credentials.is_empty();
        goes_on += usize::from(is_signed_in);
        let mut phone = WholePhone::new(&folder, &services);
        phone.credentials = credentials;
        let rests = Progress::Stands(Standstill::Rests);
        if !is_signed_in {
            assert_eq!(phone.signs_in("John Doe"), rests, "after {deaths} steps");
        }
        phone.comes_to_the_front();
        let [days, routines, _] = phone.shown();
        assert_eq!(days, ["2026-01-02"], "after {deaths} steps");
        assert_eq!(routines, [""; 0], "after {deaths} steps");
        assert_eq!(phone.device.closed_until().0, None, "after {deaths} steps");

        assert_eq!(phone.resumes(), rests);
        assert_eq!(phone.shown()[0], ["2026-01-02"], "after {deaths} steps");
        assert_eq!(services.accounts.asked.borrow().last(), Some(&"delete"));
        if first.rests.is_some() {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 14, "it died after {deaths} steps alone");
    assert!(goes_on > 3, "it was signed in {goes_on} times alone");
}

// John left the journal once, with a page that no service has, and it was not joined again.
#[test]
fn what_the_account_left_here_earlier_goes_with_it_and_no_log_keeps_it() {
    let mut deaths = 0;

    loop {
        let after = format!("after {deaths} steps");
        let folder = Folder::new(&format!("closing_left_{deaths}"));
        let services = Services::new();
        let handles = johns_phone(&folder, &services);
        let place = DataPlace::new(folder.path(), folder.path());
        let journal = Journal::new(&place, Presence::new(true)).unwrap();
        let leaves = || AskedRequest::SignOut {
            choice: Some(SignOutChoice::Keep),
            cleanup: Some(CleanupToken::new("first")),
        };
        journal.store().change_account(leaves).unwrap();
        drop(journal);
        let janes = rows(&folder, Some(&handles[0]));

        let mut credentials = vec![AccountId::new("John Doe").unwrap()];
        let process = |word: Word, steps: usize| Process {
            folder: &folder,
            services: &services,
            word,
            steps,
        };
        let mut steps = 1;
        while process(Word::Deletes, steps).run(&mut credentials).closed_after.is_none() {
            services.accounts.lets_in("John Doe");
            steps += 1;
        }
        assert!(!rows(&folder, Some(&handles[1]))[1].is_empty());

        let first = process(Word::Resumes, deaths).run(&mut credentials);
        let second = process(Word::Resumes, 100).run(&mut credentials);
        assert_eq!(second.rests, Some(Standstill::Rests), "{after}");
        assert_that_john_is_gone(&folder, &handles, &after);
        assert_eq!(rows(&folder, Some(&handles[0])), janes, "{after}");
        if first.rests.is_some() {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 10, "it died after {deaths} steps alone");
}

// Three people left work in every store that no service has. John is one of them, and has left two of the stores once more since.
#[test]
fn a_long_deletion_takes_a_third_of_the_steps_at_which_a_change_is_said_to_go_round() {
    let folder = Folder::new("closing_after_many");
    let services = Services::new();
    let mut phone = WholePhone::new(&folder, &services);
    let [janes, jims, johns] = ["Jane Doe", "Jim Doe", "John Doe"].map(|account| {
        phone.is_let_in = true;
        phone.signs_in(account);
        let handles = self::handles(&folder);

        phone.is_let_in = false;
        phone.writes_page("2026-01-01");
        phone.makes_routine("Small routine");
        phone.plants_roadmap("# Small roadmap\n\n- Big task\n");
        if account != "John Doe" {
            phone.leaves(account);
            let left = phone.answers_to_leave(SignOutAnswer::Keep);
            assert_eq!(left, Progress::Stands(Standstill::Rests));
        }
        handles
    });
    drop(phone);

    let place = DataPlace::new(folder.path(), folder.path());
    let journal = Journal::new(&place, Presence::new(true)).unwrap();
    let gym = Gym::new(&place, Presence::new(true)).unwrap();
    let leaves = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: Some(CleanupToken::new("first")),
    };
    journal.store().change_account(leaves).unwrap();
    gym.store().change_account(leaves).unwrap();
    drop((journal, gym));

    let kept = [&janes, &jims, &johns].map(|handles| rows(&folder, Some(handles)));
    let is_empty = kept.each_ref().map(|kept| kept.each_ref().map(Vec::is_empty));
    assert_eq!(is_empty, [[false; 3]; 3]);

    let deletion = Process {
        folder: &folder,
        services: &services,
        word: Word::Deletes,
        steps: 100,
    };
    let began = std::time::Instant::now();
    let ended = deletion.run(&mut vec![AccountId::new("John Doe").unwrap()]);
    let told = format!(
        "MEASURED a deletion of {} steps beside two accounts: {:?}\n",
        ended.steps,
        began.elapsed()
    );
    std::io::Write::write_all(&mut std::io::stderr(), told.as_bytes()).unwrap();

    assert_eq!(ended.rests, Some(Standstill::Rests));
    let [of_jane, of_jim, _] = kept;
    assert_eq!(rows(&folder, Some(&janes)), of_jane);
    assert_eq!(rows(&folder, Some(&jims)), of_jim);
    assert_eq!(rows(&folder, Some(&johns)), [const { vec![] }; 3]);
    assert!(
        ended.steps * 3 <= AccountDesk::MOST_STEPS,
        "it took {} steps",
        ended.steps
    );
}
