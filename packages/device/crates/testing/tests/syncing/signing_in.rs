use std::fs;

use device_account::account_desk::Standstill;
use device_account::questions::{CountedWork, JoinQuestion};
use device_account::welcome::Waiting;
use device_app::account::Progress;
use device_app::store_on_phone::StoreOnPhone;
use device_app::turn::Lane;
use device_gym::coach::records::chat::Chat;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn asked(progress: Progress) -> JoinQuestion {
    match progress {
        Progress::Stands(Standstill::Asks(question)) => question,
        other @ (Progress::Stands(_) | Progress::Shut(_) | Progress::Failed) => {
            panic!("it asks nothing: {other:?}")
        }
    }
}

// The product, how many of one type it makes, and how many texts were typed.
fn counted(work: &[CountedWork], type_name: &str) -> Vec<(String, Option<u64>, usize)> {
    let counted = work.iter().map(|work| {
        let records = work.records().get(type_name).copied();
        (work.product().as_str().to_owned(), records, work.drafts())
    });
    counted.collect()
}

fn text(name: &str) -> String {
    name.to_owned()
}

#[test]
fn a_person_with_a_new_account_is_asked_nothing_and_all_they_made_goes_to_it() {
    let services = Services::new();
    let folder = Folder::new("new_account");
    let mut phone = WholePhone::new(&folder, &services);
    phone.writes_page("2026-01-01");
    phone.makes_routine("Big day");
    phone.types_question("Big task?");

    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.signs_in("John Doe"), rests);

    assert!(services.counts(Lane::Journal).contains(&text("page 1")));
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
}

#[test]
fn work_the_account_knows_records_beside_is_asked_about_by_its_number_and_a_discard_takes_that_and_no_other()
 {
    let services = Services::new();
    let first_folder = Folder::new("asked_first");
    let mut first = WholePhone::new(&first_folder, &services);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(first.signs_in("John Doe"), rests);
    first.makes_routine("Big day");

    let folder = Folder::new("asked");
    let mut phone = WholePhone::new(&folder, &services);
    phone.makes_routine("Small day");
    phone.types_question("Small task?");
    phone.writes_page("2026-01-02");
    let question = asked(phone.signs_in("John Doe"));
    assert_eq!(
        counted(question.asked(), "routine"),
        [(text("gym"), Some(1), 1)]
    );
    assert_eq!(
        counted(question.joining(), "page"),
        [(text("journal"), Some(1), 0)]
    );

    // It was answered for one routine, and another stands there now.
    phone.makes_routine("Next day");
    let question = asked(phone.answers(SignInChoice::Discard));
    assert_eq!(
        counted(question.asked(), "routine"),
        [(text("gym"), Some(2), 1)]
    );
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);

    assert_eq!(phone.answers(SignInChoice::Discard), rests);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
    assert!(services.counts(Lane::Journal).contains(&text("page 1")));
    let field = phone.device.gym_question(Chat::New).0;
    assert!(field.unwrap().shown().typed().is_none());
}

// What the gym holds may be somebody's beside what the account has, and its service does not say.
#[test]
fn a_service_out_of_reach_holds_up_a_sign_in_only_where_its_store_holds_work() {
    let services = Services::new();
    let folder = Folder::new("out_of_reach");
    let mut phone = WholePhone::new(&folder, &services);
    phone.makes_routine("Big day");
    phone.down = Some(Lane::Gym);
    let waits = Progress::Stands(Standstill::Waits(Waiting::Service));
    assert_eq!(phone.signs_in("John Doe"), waits);
    phone.writes_page("2026-01-01");
    assert_eq!(phone.resumes(), waits);
    assert_eq!(services.counts(Lane::Journal), [""; 0]);

    let rests = Progress::Stands(Standstill::Rests);
    phone.down = None;
    assert_eq!(phone.resumes(), rests);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);

    let folder = Folder::new("nothing_there");
    let mut empty = WholePhone::new(&folder, &services);
    empty.down = Some(Lane::Gym);
    assert_eq!(empty.signs_in("John Doe"), rests);
}

#[test]
fn whoever_turns_away_keeps_what_they_made_and_the_phone_keeps_no_credential_of_theirs() {
    let services = Services::new();
    let folder = Folder::new("turned_away");
    let mut phone = WholePhone::new(&folder, &services);
    phone.makes_routine("Big day");
    phone.down = Some(Lane::Gym);
    phone.signs_in("John Doe");

    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.turns_away("John Doe"), rests);
    assert_eq!(phone.credentials, []);
    assert_eq!(phone.resumes(), rests);

    // Another account takes it up, and one that is signed in gives its place to nobody.
    phone.down = None;
    assert_eq!(phone.signs_in("Jane Doe"), rests);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
    let jane = AccountId::new("Jane Doe").unwrap();
    let taken = Progress::Stands(Standstill::Taken(jane.clone()));
    assert_eq!(phone.signs_in("John Doe"), taken);
    assert_eq!(phone.resumes(), rests);
    assert_eq!(phone.credentials, [jane]);
}

#[test]
fn a_store_that_does_not_open_is_named_and_no_store_changes_hands() {
    let services = Services::new();
    let folder = Folder::new("shut_gym");
    let mut before = WholePhone::new(&folder, &services);
    before.writes_page("2026-01-01");
    before.gym();
    drop(before);
    fs::write(
        folder.path().join("stores/gym/gym.db"),
        "Original entity ".repeat(100),
    )
    .unwrap();

    let phone = WholePhone::new(&folder, &services);
    let account = AccountId::new("John Doe").unwrap();
    let (progress, turn) = phone.device.begin_sign_in(account.clone(), &[account]);
    assert_eq!(
        progress,
        Progress::Shut(vec![StoreOnPhone::Product(Lane::Gym)])
    );
    assert_eq!(turn.reports().len(), 1);
    assert_eq!(turn.changed(), []);
}
