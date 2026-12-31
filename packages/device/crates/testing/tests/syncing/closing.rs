use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;

use device_account::account_desk::Standstill;
use device_account::closing::{KeptClosing, NotClosed};
use device_account::phone_file::PhoneFile;
use device_account::phone_stores::SignedIn;
use device_app::account::Progress;
use device_app::report::{CallName, Cause, Report};
use device_app::turn::Lane;
use device_kit::day::EpochMillis;
use device_kit::store::DataPlace;
use rusqlite::Connection;
use sync_core::id::AccountId;
use sync_replica::account_change::answered_sign_out::AnsweredSignOut;
use sync_replica::account_change::change::SignOutAnswer;

use crate::closing_kills::files_with;
use crate::pages::Folder;
use crate::whole_phone::{Reach, Services, WholePhone};

fn john() -> AccountId {
    AccountId::new("John Doe").unwrap()
}

fn rests() -> Progress {
    Progress::Stands(Standstill::Rests)
}

fn not_closed(why: NotClosed) -> Progress {
    Progress::Stands(Standstill::NotClosed(why))
}

fn phone_file(folder: &Folder) -> PhoneFile {
    PhoneFile::new(&DataPlace::new(folder.path(), folder.path())).unwrap()
}

// John is signed in, with a page that the journal's service has.
fn johns_phone<'s>(folder: &Folder, services: &'s Services) -> WholePhone<'s> {
    let mut phone = WholePhone::new(folder, services);
    phone.signs_in("John Doe");
    phone.writes_page("2026-01-02");
    phone
}

#[test]
fn a_deleted_account_leaves_nothing_a_person_sees_and_says_until_when_it_comes_back() {
    let services = Services::new();
    let folder = Folder::new("deleted");
    let mut phone = johns_phone(&folder, &services);
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Small day");
    assert_eq!(phone.device.closed_until().0, None);

    assert_eq!(phone.deletes("John Doe"), rests());
    assert_eq!(*services.accounts.asked.borrow(), ["delete"]);
    assert_eq!(phone.credentials, []);
    assert_eq!(phone.cleared, ["roadmap", "journal", "gym"]);
    assert_eq!(phone.shown(), [vec![], vec![], Vec::<String>::new()]);
    let until = EpochMillis::new(1_802_592_000_000);
    assert_eq!(phone.device.closed_until().0, Some(until));

    // Android ends a process without a word, so the logs are as empty while it runs as they are after it.
    let his = ["John Doe", "2026-01-02", "Small day"];
    assert_eq!(files_with(folder.path(), &his), [""; 0]);

    // It is told in the next process too, until its person has read it.
    drop(phone);
    let mut phone = WholePhone::new(&folder, &services);
    assert_eq!(phone.resumes(), rests());
    assert_eq!(phone.device.closed_until().0, Some(until));
    phone.device.forget_closed_until();
    assert_eq!(phone.device.closed_until().0, None);

    // The sign-in that brings it back brings what the services have, and not what never left the phone.
    assert_eq!(phone.signs_in("John Doe"), rests());
    phone.comes_to_the_front();
    assert_eq!(
        phone.shown(),
        [vec!["2026-01-02".to_owned()], vec![], vec![]]
    );
}

// By each product how many of its changes are on this phone alone, and whether a store was set aside here.
fn goes_with_the_account(phone: &WholePhone<'_>) -> (Vec<(String, u64)>, bool) {
    let question = phone.device.deletion_question().0.unwrap();
    let unsent = question.unsent().iter();
    let unsent = unsent.map(|unsent| (unsent.product().as_str().to_owned(), unsent.changes()));

    (unsent.collect(), question.has_set_aside())
}

#[test]
fn what_goes_with_the_account_is_counted_while_the_services_go_on_taking_it() {
    let services = Services::new();
    let folder = Folder::new("deletion_question");
    let mut phone = johns_phone(&folder, &services);
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Small day");
    let counted = |gym: u64| {
        let counts = [("roadmap", 0), ("journal", 0), ("gym", gym)];
        counts.map(|(product, changes)| (product.to_owned(), changes)).to_vec()
    };
    assert_eq!(goes_with_the_account(&phone), (counted(1), false));

    phone.down = None;
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
    assert_eq!(goes_with_the_account(&phone), (counted(0), false));

    // The settings that were set aside hold nobody's work, and a room's file may.
    fs::create_dir_all(folder.path().join("set_aside/phone-1")).unwrap();
    assert!(!goes_with_the_account(&phone).1);
    fs::create_dir_all(folder.path().join("set_aside/journal-1")).unwrap();
    assert_eq!(goes_with_the_account(&phone), (counted(0), true));
}

// The page of who signs in next does not say that an account was deleted: it may be the one that is back.
#[test]
fn a_sign_in_ends_the_word_of_the_deleted_account() {
    for account in ["John Doe", "Jane Doe"] {
        let services = Services::new();
        let folder = Folder::new(&format!("told_until_{account}"));
        let mut phone = johns_phone(&folder, &services);
        phone.deletes("John Doe");
        assert!(phone.device.closed_until().0.is_some());

        assert_eq!(phone.signs_in(account), rests());
        assert_eq!(phone.device.closed_until().0, None);
    }

    // The process died as the credential was saved, before any store heard of the account.
    let services = Services::new();
    let folder = Folder::new("told_until_a_stray_one");
    let mut phone = johns_phone(&folder, &services);
    phone.deletes("John Doe");
    phone.credentials.push(john());
    assert_eq!(phone.resumes(), rests());
    assert_eq!(phone.credentials, []);
    assert_eq!(phone.device.closed_until().0, None);
}

// No store asks anything for an account that may be closed. What its person writes meanwhile stays on the phone: it goes out once the account shows itself, and goes with the rest once it is told to be closed.
#[test]
fn a_deletion_that_no_answer_came_to_touches_nothing_until_the_service_says_what_came_of_it() {
    for reach in [Reach::Unreached, Reach::AnswerLost] {
        let services = Services::new();
        let folder = Folder::new(&format!("no_answer_{reach:?}"));
        let mut phone = johns_phone(&folder, &services);
        phone.reach = reach;
        assert_eq!(phone.deletes("John Doe"), not_closed(NotClosed::NoAnswer));

        phone.makes_routine("Small day");
        phone.comes_to_the_front();
        assert_eq!(services.counts(Lane::Gym), [""; 0]);
        assert_eq!(phone.shown()[0], ["2026-01-02"]);
        assert_eq!(phone.credentials.len(), 1);
        assert_eq!(phone.cleared, [""; 0]);

        // Nobody confirmed a second deletion, so the account is looked for.
        phone.reach = Reach::Answers;
        services.accounts.asked.borrow_mut().clear();
        assert_eq!(phone.resumes(), rests());
        match reach {
            Reach::Unreached => {
                assert_eq!(*services.accounts.asked.borrow(), ["read"]);
                assert!(!services.accounts.is_closed("John Doe"));
                phone.comes_to_the_front();
                assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
            }
            // The close ended the session, so the account shows itself no more, and the deletion is told again with its day.
            Reach::AnswerLost | Reach::Answers => {
                assert_eq!(*services.accounts.asked.borrow(), ["read", "delete"]);
                assert_eq!(phone.credentials, []);
                assert_eq!(phone.shown(), [vec![], vec![], Vec::<String>::new()]);
                let until = EpochMillis::new(1_802_592_000_000);
                assert_eq!(phone.device.closed_until().0, Some(until));
            }
        }
    }
}

#[test]
fn a_deletion_that_is_tried_again_is_heard_like_the_first() {
    let services = Services::new();
    let folder = Folder::new("tried_again");
    let mut phone = johns_phone(&folder, &services);
    phone.reach = Reach::Unreached;
    phone.deletes("John Doe");

    phone.reach = Reach::Answers;
    assert_eq!(phone.deletes("John Doe"), rests());
    assert_eq!(*services.accounts.asked.borrow(), ["delete"]);
    assert_eq!(phone.shown()[0], [""; 0]);
    assert!(phone.device.closed_until().0.is_some());
}

// The deletion never arrived, and the account was signed out elsewhere meanwhile, so the phone cannot say what came of it. Both ways on are the person's own: they sign in, which shows the account, or they sign out.
#[test]
fn whoever_signs_in_or_out_is_done_with_a_deletion_that_nobody_confirmed() {
    for signs_in in [true, false] {
        let services = Services::new();
        let folder = Folder::new(&format!("unconfirmed_{signs_in}"));
        let mut phone = johns_phone(&folder, &services);
        phone.reach = Reach::Unreached;
        phone.deletes("John Doe");
        assert_eq!(
            phone.device.signed_in().0,
            Some(SignedIn::Account(WholePhone::person(john())))
        );
        phone.reach = Reach::Answers;
        services.accounts.ends_session("John Doe");
        for _ in 0..2 {
            assert_eq!(phone.resumes(), not_closed(NotClosed::Unconfirmed));
            assert_eq!(
                phone.device.signed_in().0,
                Some(SignedIn::Paused(WholePhone::person(john())))
            );
        }

        if signs_in {
            assert_eq!(phone.signs_in("John Doe"), rests());
            assert_eq!(
                phone.device.signed_in().0,
                Some(SignedIn::Account(WholePhone::person(john())))
            );
            assert!(!services.accounts.is_closed("John Doe"));
            phone.makes_routine("Small day");
            assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
            assert_eq!(phone.shown()[0], ["2026-01-02"]);
        } else {
            phone.is_let_in = false;
            phone.leaves("John Doe");
            assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests());
            assert_eq!(phone.credentials, []);
            assert_eq!(phone.shown()[0], [""; 0]);
        }
        assert_eq!(phone_file(&folder).closing(), Ok(KeptClosing::Nothing));

        services.accounts.asked.borrow_mut().clear();
        assert_eq!(phone.resumes(), rests());
        assert_eq!(*services.accounts.asked.borrow(), [""; 0]);
    }
}

// A session that ended before anybody asked says no more than one that the deletion ended.
#[test]
fn an_ended_session_deletes_nothing_and_confirms_nothing() {
    let services = Services::new();
    let folder = Folder::new("ended_elsewhere");
    let mut phone = johns_phone(&folder, &services);
    services.accounts.ends_session("John Doe");

    assert_eq!(
        phone.deletes("John Doe"),
        not_closed(NotClosed::Unconfirmed)
    );
    assert!(!services.accounts.is_closed("John Doe"));
    assert_eq!(phone.shown()[0], ["2026-01-02"]);

    // Without a credential there is nothing to ask with.
    phone.credentials.clear();
    services.accounts.asked.borrow_mut().clear();
    assert_eq!(
        phone.deletes("John Doe"),
        not_closed(NotClosed::Unconfirmed)
    );
    assert_eq!(*services.accounts.asked.borrow(), [""; 0]);
    assert_eq!(
        phone.device.signed_in().0,
        Some(SignedIn::Paused(WholePhone::person(john())))
    );
    assert_eq!(phone.shown()[0], ["2026-01-02"]);
}

// A note of John's deletion is of nobody where Jane is signed in, or no one is: no service is asked of him or of her, and nothing here is touched.
#[test]
fn a_deletion_of_an_account_that_is_not_signed_in_now_is_let_go_of() {
    for is_jane_there in [true, false] {
        let services = Services::new();
        let folder = Folder::new(&format!("asked_of_another_{is_jane_there}"));
        let mut phone = WholePhone::new(&folder, &services);
        phone.resumes();
        if is_jane_there {
            phone.signs_in("Jane Doe");
        }
        phone.writes_page("2026-01-01");
        phone_file(&folder).keep_asked_closing(&john()).unwrap();

        assert_eq!(phone.resumes(), rests());
        assert_eq!(phone_file(&folder).closing(), Ok(KeptClosing::Nothing));
        assert_eq!(phone.deletes("John Doe"), rests());
        assert_eq!(*services.accounts.asked.borrow(), [""; 0]);
        assert_eq!(phone.shown()[0], ["2026-01-01"]);
        assert_eq!(phone.credentials.len(), usize::from(is_jane_there));
    }

    // Jane deletes hers, whatever was asked for John.
    let services = Services::new();
    let folder = Folder::new("asked_of_two");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("Jane Doe");
    phone_file(&folder).keep_asked_closing(&john()).unwrap();
    assert_eq!(phone.deletes("Jane Doe"), rests());
    assert!(services.accounts.is_closed("Jane Doe"));
    assert!(!services.accounts.is_closed("John Doe"));
}

// The service said that the account is closed, and the disk did not take it. This process remembers it and asks nobody again, and nothing goes before it is written.
#[test]
fn a_closed_account_that_the_disk_did_not_take_is_kept_at_the_next_try() {
    let services = Services::new();
    let folder = Folder::new("disk_is_full");
    let mut phone = johns_phone(&folder, &services);
    let disk = Connection::open(folder.path().join("stores/phone/phone.db")).unwrap();
    let is_full = "CREATE TRIGGER full BEFORE UPDATE ON entry
        WHEN CAST(NEW.value AS TEXT) LIKE '%closed%' BEGIN SELECT RAISE(ABORT, 'full'); END";
    disk.execute_batch(is_full).unwrap();

    assert_eq!(phone.deletes("John Doe"), Progress::Failed);
    assert_eq!(phone.take_reports().len(), 1);
    assert_eq!(phone.shown()[0], ["2026-01-02"]);
    assert_eq!(phone.resumes(), Progress::Failed);
    assert_eq!(phone.deletes("John Doe"), Progress::Failed);
    assert_eq!(phone.take_reports().len(), 2);
    assert_eq!(phone.shown()[0], ["2026-01-02"]);
    assert!(phone.device.closed_until().0.is_some());

    disk.execute_batch("DROP TRIGGER full").unwrap();
    assert_eq!(phone.resumes(), rests());
    assert_eq!(*services.accounts.asked.borrow(), ["delete"]);
    assert_eq!(phone.shown()[0], [""; 0]);
}

// The folder of what was set aside does not let go of its file at first, and the deletion stands until it does.
#[test]
fn a_deletion_is_over_only_once_what_was_set_aside_is_gone() {
    let services = Services::new();
    let folder = Folder::new("held_aside");
    let mut phone = johns_phone(&folder, &services);
    let aside = folder.path().join("set_aside/journal-1");
    fs::create_dir_all(&aside).unwrap();
    fs::write(aside.join("journal.db"), "Original entity").unwrap();
    let lets_go = |mode: u32| fs::set_permissions(&aside, Permissions::from_mode(mode)).unwrap();

    lets_go(0o500);
    assert_eq!(phone.deletes("John Doe"), Progress::Failed);
    assert_eq!(phone.take_reports().len(), 1);
    assert_eq!(
        phone_file(&folder).closing(),
        Ok(KeptClosing::Closed(john()))
    );

    lets_go(0o700);
    assert_eq!(phone.resumes(), rests());
    assert_eq!(phone_file(&folder).closing(), Ok(KeptClosing::Nothing));
    assert_eq!(files_with(folder.path(), &["Original entity"]), [""; 0]);
}

// Nobody goes by what cannot be read: it is told once, and John stays signed in with all of his.
#[test]
fn a_deletion_that_cannot_be_read_deletes_nothing() {
    let services = Services::new();
    let folder = Folder::new("unreadable_closing");
    let mut phone = johns_phone(&folder, &services);
    phone_file(&folder).keep_closed(&john(), EpochMillis::new(0)).unwrap();
    let file = Connection::open(folder.path().join("stores/phone/phone.db")).unwrap();
    let torn = "UPDATE entry SET value = CAST('Dear diary' AS BLOB)
        WHERE key = CAST('account/closing' AS BLOB)";
    assert_eq!(file.execute(torn, []).unwrap(), 1);

    assert_eq!(phone.resumes(), rests());
    let causes: Vec<Cause> =
        phone.take_reports().iter().map(|report| report.cause().clone()).collect();
    assert_eq!(causes, [Cause::word("account.unreadable_closing")]);
    assert_eq!(phone.resumes(), rests());
    assert_eq!(phone.shown()[0], ["2026-01-02"]);
    assert_eq!(phone.credentials.len(), 1);
}

// Wherever the phone's file lets go of one of two notes it has the other again, so a sign-out and a deletion that are both over follow one another. Nothing says that either is done.
#[test]
fn a_change_whose_steps_lead_to_one_another_stops_and_is_told_and_the_next_start_ends_it() {
    let services = Services::new();
    let folder = Folder::new("goes_round");
    let mut phone = WholePhone::new(&folder, &services);
    phone.writes_page("2026-01-01");
    assert_eq!(phone.resumes(), rests());

    let answered = AnsweredSignOut::new(john(), SignOutAnswer::Keep, vec![]);
    phone_file(&folder).keep_answered_sign_out(&answered).unwrap();
    phone_file(&folder).keep_closed(&john(), EpochMillis::new(0)).unwrap();
    let file = Connection::open(folder.path().join("stores/phone/phone.db")).unwrap();
    let turns_round = "CREATE TABLE note AS SELECT key, value FROM entry
            WHERE CAST(key AS TEXT) IN ('account/answered_sign_out', 'account/closing');
        CREATE TRIGGER turns_round AFTER DELETE ON entry WHEN OLD.key IN (SELECT key FROM note)
            BEGIN INSERT OR IGNORE INTO entry SELECT key, value FROM note WHERE key <> OLD.key; END;";
    file.execute_batch(turns_round).unwrap();

    let began = std::time::Instant::now();
    assert_eq!(phone.resumes(), Progress::Failed);
    let told = format!("MEASURED a circle of 100 steps: {:?}\n", began.elapsed());
    std::io::Write::write_all(&mut std::io::stderr(), told.as_bytes()).unwrap();
    let change = CallName::new("account.sign_out");
    let round = Report::new(change, Cause::word("account.goes_round.done"));
    assert_eq!(phone.take_reports(), [round]);
    assert_eq!(phone.shown()[0], ["2026-01-01"]);

    file.execute_batch("DROP TRIGGER turns_round").unwrap();
    assert_eq!(phone.resumes(), rests());
    assert_eq!(phone.take_reports(), []);
    assert_eq!(phone_file(&folder).closing(), Ok(KeptClosing::Nothing));
    assert_eq!(phone.shown()[0], ["2026-01-01"]);
}

// What was made here while nobody was signed in is nobody's until it joins an account, and no deletion takes it.
#[test]
fn work_that_never_joined_the_account_stays_as_it_goes() {
    let services = Services::new();
    let folder = Folder::new("signed_out_work");
    let mut phone = johns_phone(&folder, &services);
    phone.leaves("John Doe");
    phone.answers_to_leave(SignOutAnswer::Keep);
    phone.writes_page("2026-01-03");

    let aside = folder.path().join("set_aside/gym-1");
    fs::create_dir_all(&aside).unwrap();
    assert_eq!(phone.deletes("John Doe"), rests());
    assert_eq!(*services.accounts.asked.borrow(), [""; 0]);
    assert_eq!(phone.shown()[0], ["2026-01-03"]);
    assert!(aside.exists());
}
