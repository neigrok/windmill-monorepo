use std::fs;

use device_account::account_desk::Standstill;
use device_account::shell::{Opening, Room};
use device_app::account::Progress;
use device_app::report::Cause;
use device_app::store_on_phone::{StoreOnPhone, Tried};
use device_app::turn::{Lane, LaneOrder, Turn};
use device_gym::coach::records::chat::Chat;
use device_kit::syncing::orders::Order;
use product_journal::day::Day;
use product_journal::page::Page;
use sync_core::id::AccountId;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::store::key::Table;
use sync_replica_sqlite::keyed_table::{Entry, EntryWrite, KeyedTable};

use crate::forgetting::tear;
use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// By each product: how many changes wait, how many were refused, and how many texts were typed.
fn asked(progress: Progress) -> Vec<(String, u64, u64, usize)> {
    let Progress::Stands(Standstill::AsksToLeave(question)) = progress else {
        panic!("it does not ask whether they leave: {progress:?}");
    };
    let unsent = question.unsent().iter().map(|unsent| {
        let product = unsent.product().as_str().to_owned();
        (product, unsent.changes(), unsent.refused(), unsent.drafts())
    });
    unsent.collect()
}

fn counted(product: &str, changes: u64, drafts: usize) -> (String, u64, u64, usize) {
    (product.to_owned(), changes, 0, drafts)
}

fn holds_page(phone: &WholePhone<'_>, day: &str) -> bool {
    let day = Day::new(day).unwrap();
    phone.device.journal_room().0.unwrap().shown().page(day) != Page::empty(day)
}

fn routine_count(phone: &WholePhone<'_>) -> usize {
    phone.device.gym_picture().0.unwrap().shown().program().routines().all().len()
}

#[test]
fn whoever_leaves_with_all_sent_leaves_nothing_the_next_person_sees_and_finds_it_again() {
    let services = Services::new();
    let folder = Folder::new("left_with_all_sent");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.writes_page("2026-01-01");
    phone.makes_routine("Big day");
    phone.plants_roadmap("# Big roadmap\n\n- Big task\n");
    let list = phone.device.roadmaps().0.unwrap().into_parts().0;
    let tree = list.shown().listings()[0].tree();
    phone.device.keep_last_roadmap(tree);
    phone.device.keep_roadmap_on_graph(tree, true);
    phone.device.keep_introduction_seen();
    phone.device.keep_last_room(Room::Journal);
    assert_eq!(phone.device.is_backed_up().0, Some(true));

    let nothing_waits = ["roadmap", "journal", "gym"].map(|product| counted(product, 0, 0));
    assert_eq!(asked(phone.leaves("John Doe")), nothing_waits);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);

    assert_eq!(phone.credentials, []);
    assert_eq!(phone.cleared, ["roadmap", "journal", "gym"]);
    assert!(!holds_page(&phone, "2026-01-01"));
    assert_eq!(routine_count(&phone), 0);
    let list = phone.device.roadmaps().0.unwrap().into_parts().0;
    assert_eq!(list.shown().listings().len(), 0);
    let table = KeyedTable::new(&folder.path().join("stores/phone/phone.db")).unwrap();
    assert_eq!(table.value(b"roadmap/last_open"), Ok(None));
    assert_eq!(table.value(b"roadmap/on_graph"), Ok(None));
    assert_eq!(phone.device.shell().0.opening(), Opening::WhereToStart);

    assert_eq!(phone.signs_in("Jane Doe"), rests);
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
}

#[test]
fn what_a_keep_leaves_is_seen_and_sent_by_nobody_until_its_person_returns() {
    let services = Services::new();
    let folder = Folder::new("kept");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Big day");
    phone.types_question("Big task?");
    assert_eq!(phone.device.is_backed_up().0, Some(false));

    let waiting = [
        counted("roadmap", 0, 0),
        counted("journal", 0, 0),
        counted("gym", 1, 1),
    ];
    assert_eq!(asked(phone.leaves("John Doe")), waiting);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);

    phone.down = None;
    assert_eq!(phone.signs_in("Jane Doe"), rests);
    phone.comes_to_the_front();
    assert_eq!(routine_count(&phone), 0);
    let field = phone.device.gym_question(Chat::New).0.unwrap();
    assert!(field.shown().typed().is_none());
    assert_eq!(services.counts(Lane::Gym), [""; 0]);

    asked(phone.leaves("Jane Doe"));
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);
    assert_eq!(phone.signs_in("John Doe"), rests);
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
    let field = phone.device.gym_question(Chat::New).0.unwrap();
    assert!(field.shown().typed().is_some());
}

#[test]
fn a_discard_is_asked_again_where_more_was_made_since_and_then_stands_in_no_file() {
    let services = Services::new();
    let folder = Folder::new("discarded");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Unsent routine");
    let waiting = |changes: u64| {
        [
            counted("roadmap", 0, 0),
            counted("journal", 0, 0),
            counted("gym", changes, 0),
        ]
    };
    assert_eq!(asked(phone.leaves("John Doe")), waiting(1));

    phone.makes_routine("Unsent second routine");
    assert_eq!(
        asked(phone.answers_to_leave(SignOutAnswer::Discard)),
        waiting(2)
    );
    assert_eq!(routine_count(&phone), 2);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Discard), rests);

    for file in ["gym.db", "gym.db-wal"] {
        let held = fs::read(folder.path().join("stores/gym").join(file)).unwrap();
        let words = b"Unsent".as_slice();
        assert!(
            !held.windows(words.len()).any(|held| held == words),
            "{file}"
        );
    }
    phone.down = None;
    assert_eq!(phone.signs_in("John Doe"), rests);
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), [""; 0]);
}

// Syncing is paused, and the account may be gone for good: the way out stays, with its count.
#[test]
fn whoever_the_services_let_in_no_more_can_leave_and_is_told_what_waits() {
    let services = Services::new();
    let folder = Folder::new("paused");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.is_let_in = false;
    phone.makes_routine("Big day");

    let taken = Progress::Stands(Standstill::Taken(AccountId::new("John Doe").unwrap()));
    assert_eq!(phone.signs_in("Jane Doe"), taken);
    let waiting = [
        counted("roadmap", 0, 0),
        counted("journal", 0, 0),
        counted("gym", 1, 0),
    ];
    assert_eq!(asked(phone.leaves("John Doe")), waiting);
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);
    assert_eq!(phone.credentials, []);

    phone.is_let_in = true;
    assert_eq!(phone.signs_in("Jane Doe"), rests);
    assert_eq!(routine_count(&phone), 0);
    phone.leaves("Jane Doe");
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);

    assert_eq!(phone.signs_in("John Doe"), rests);
    assert_eq!(routine_count(&phone), 1);
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
}

// One service is ahead of the app. The other two go on, and so does everything on the phone.
#[test]
fn an_app_too_old_for_one_service_is_told_so_and_loses_nothing() {
    let services = Services::new();
    let folder = Folder::new("outgrown");
    let mut phone = WholePhone::new(&folder, &services);
    assert_eq!(phone.device.needs_update(), (Some(false), Turn::default()));
    phone.signs_in("John Doe");
    assert_eq!(phone.device.needs_update(), (Some(false), Turn::default()));

    phone.outgrown_by = Some(Lane::Gym);
    phone.makes_routine("Big day");
    phone.writes_page("2026-01-01");
    assert_eq!(phone.device.needs_update(), (Some(true), Turn::default()));
    assert_eq!(routine_count(&phone), 1);
    assert_eq!(services.counts(Lane::Gym), [""; 0]);
    assert_eq!(services.counts(Lane::Journal), ["journalState 1", "page 1"]);

    phone.leaves("John Doe");
    phone.answers_to_leave(SignOutAnswer::Keep);
    assert_eq!(phone.device.needs_update(), (Some(false), Turn::default()));
}

// The service took the routine, and its answer comes when nobody waits for it: while the person is asked, or once they have left.
#[test]
fn an_answer_that_comes_after_the_count_changes_nothing_and_brings_nothing_back() {
    for answer in [SignOutAnswer::Keep, SignOutAnswer::Discard] {
        for comes_while_asked in [true, false] {
            let services = Services::new();
            let folder = Folder::new(&format!("late_{answer:?}_{comes_while_asked}"));
            let mut phone = WholePhone::new(&folder, &services);
            phone.signs_in("John Doe");
            phone.slow = Some(Lane::Gym);
            phone.makes_routine("Big day");
            assert_eq!(phone.out.len(), 1);
            assert_eq!(services.counts(Lane::Gym), ["routine 1"]);

            let waiting = [
                counted("roadmap", 0, 0),
                counted("journal", 0, 0),
                counted("gym", 1, 0),
            ];
            assert_eq!(asked(phone.leaves("John Doe")), waiting);
            phone.comes_to_the_front();
            assert_eq!(phone.out, []);

            if comes_while_asked {
                phone.late_answers_come();
            }
            let rests = Progress::Stands(Standstill::Rests);
            assert_eq!(phone.answers_to_leave(answer), rests);
            phone.late_answers_come();
            assert_eq!(phone.out, []);
            assert_eq!(routine_count(&phone), 0);

            phone.slow = None;
            assert_eq!(phone.signs_in("John Doe"), rests);
            phone.comes_to_the_front();
            assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
            assert_eq!(routine_count(&phone), 1);
        }
    }
}

// Its Undo ends with the question, so the delete goes out before the person is asked.
#[test]
fn a_delete_that_an_undo_still_held_is_sent_before_whoever_leaves_is_asked() {
    let services = Services::new();
    let folder = Folder::new("held_as_one_leaves");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.plants_roadmap("# Big roadmap\n\n- Big task\n");
    let seen_elsewhere = |name: &str| {
        let folder = Folder::new(name);
        let mut other = WholePhone::new(&folder, &services);
        other.signs_in("John Doe");
        other.comes_to_the_front();
        let list = other.device.roadmaps().0.unwrap().into_parts().0;
        list.shown().listings().len()
    };

    let list = phone.device.roadmaps().0.unwrap().into_parts().0;
    let tree = list.shown().listings()[0].tree();
    let deleted = phone.device.delete_roadmap(&list, tree);
    phone.follow(deleted.turn().clone());
    assert_eq!(seen_elsewhere("before_the_question"), 1);

    let nothing = ["roadmap", "journal", "gym"].map(|product| counted(product, 0, 0));
    assert_eq!(asked(phone.leaves("John Doe")), nothing);
    assert_eq!(seen_elsewhere("after_the_question"), 0);
}

// What was made since is due at once, and a store that set its timer by it would wake over and over.
#[test]
fn a_store_sleeps_for_as_long_as_the_question_stands() {
    let services = Services::new();
    let folder = Folder::new("sleeps_while_asked");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.leaves("John Doe");
    phone.makes_routine("Big day");

    let turn = phone.device.step(Lane::Gym);
    assert_eq!(turn.orders(), [LaneOrder::new(Lane::Gym, Order::Rest)]);
}

// A store lets go only of what its service gives again, so the count stands, and the answer is not asked for a second time.
#[test]
fn a_store_that_forgets_before_the_count_or_after_it_changes_nothing_of_the_question() {
    for forgets_after_count in [true, false] {
        for answer in [SignOutAnswer::Keep, SignOutAnswer::Discard] {
            let services = Services::new();
            let folder = Folder::new(&format!("forgot_{answer:?}_{forgets_after_count}"));
            let mut phone = WholePhone::new(&folder, &services);
            phone.signs_in("John Doe");
            phone.makes_routine("Big day");
            phone.comes_to_the_front();
            phone.down = Some(Lane::Gym);
            phone.makes_routine("Small day");

            if !forgets_after_count {
                tear(&folder, "gym", Table::ConfirmedRow);
            }
            let waiting = [
                counted("roadmap", 0, 0),
                counted("journal", 0, 0),
                counted("gym", 1, 0),
            ];
            assert_eq!(asked(phone.leaves("John Doe")), waiting);
            if forgets_after_count {
                tear(&folder, "gym", Table::ConfirmedRow);
            }
            let rests = Progress::Stands(Standstill::Rests);
            assert_eq!(phone.answers_to_leave(answer), rests);
            phone.take_reports();

            phone.down = None;
            assert_eq!(phone.signs_in("John Doe"), rests);
            phone.comes_to_the_front();
            let names = match answer {
                SignOutAnswer::Keep => vec!["Big day", "Small day"],
                SignOutAnswer::Discard => vec!["Big day"],
            };
            assert_eq!(phone.shown()[1], names);
            phone.take_reports();
        }
    }
}

#[test]
fn whoever_stays_after_all_stays_signed_in_and_goes_on_sending() {
    let services = Services::new();
    let folder = Folder::new("stayed");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Big day");
    asked(phone.leaves("John Doe"));
    phone.writes_page("2026-01-01");
    assert_eq!(services.counts(Lane::Journal), [""; 0]);

    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.resumes(), rests);
    assert_eq!(services.counts(Lane::Journal), ["journalState 1", "page 1"]);
    phone.down = None;
    phone.comes_to_the_front();

    assert_eq!(phone.credentials.len(), 1);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
}

#[test]
fn a_broken_store_is_named_and_once_it_is_set_aside_the_account_fills_a_new_one() {
    let services = Services::new();
    let folder = Folder::new("shut_as_one_leaves");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.makes_routine("Big day");
    drop(phone);
    fs::write(
        folder.path().join("stores/gym/gym.db"),
        "Original entity ".repeat(100),
    )
    .unwrap();
    let _ = fs::remove_file(folder.path().join("stores/gym/gym.db-wal"));

    let mut phone = WholePhone::new(&folder, &services);
    let john = AccountId::new("John Doe").unwrap();
    phone.credentials.push(john.clone());
    let (progress, turn) = phone.device.begin_sign_out(john.clone(), &[john]);

    assert_eq!(
        progress,
        Progress::Shut(vec![StoreOnPhone::Product(Lane::Gym)])
    );
    assert_eq!(turn.reports().len(), 1);

    let gym = StoreOnPhone::Product(Lane::Gym);
    assert_eq!(phone.device.try_store(gym).0, Tried::Damaged);
    assert_eq!(phone.device.set_store_aside(gym).0, Tried::Opens);
    assert!(folder.path().join("set_aside/gym-1/gym.db").exists());

    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(phone.resumes(), rests);
    phone.comes_to_the_front();
    assert_eq!(routine_count(&phone), 1);
}

#[test]
fn an_answer_that_cannot_be_read_is_told_once_and_nobody_leaves_by_it() {
    let services = Services::new();
    let folder = Folder::new("unread_answer");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.writes_page("2026-01-01");
    let table = KeyedTable::new(&folder.path().join("stores/phone/phone.db")).unwrap();
    let unread = Entry::new(b"account/answered_sign_out", b"{\"account\":\"John Doe\"}");
    table.write(&[EntryWrite::Put(unread)]).unwrap();

    let (progress, turn) = phone.device.resume_account(&phone.credentials);
    assert_eq!(progress, Progress::Stands(Standstill::Rests));
    let told = turn.reports().iter().map(|report| report.cause().clone());
    let unreadable = Cause::word("account.unreadable_answer");
    assert_eq!(told.collect::<Vec<Cause>>(), [unreadable]);

    assert_eq!(phone.resumes(), Progress::Stands(Standstill::Rests));
    assert!(holds_page(&phone, "2026-01-01"));
}
