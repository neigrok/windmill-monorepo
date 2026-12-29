use std::rc::Rc;
use std::time::Instant;

use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, Person};

// The days of a journal that another phone of the account wrote, more of them than one answer and one turn take.
pub fn written_elsewhere(service: &Rc<dyn Service>) -> Vec<String> {
    let days = (1..=6).flat_map(|month| (1..=28).map(move |day| (month, day)));
    let days: Vec<String> = days.map(|(month, day)| format!("2025-{month:02}-{day:02}")).collect();

    let folder = Folder::new(&format!("written_elsewhere_{:p}", Rc::as_ptr(service)));
    let mut phone = folder.phone(service);
    for day in &days {
        phone.writes_page(day);
    }
    phone.signs_in("John Doe");
    phone.run(10_000);
    days
}

#[test]
fn what_one_phone_of_an_account_writes_stands_on_the_other_as_it_looks() {
    let first_folder = Folder::new("first_looks");
    let second_folder = Folder::new("second_looks");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut first = first_folder.phone(&service);
    let mut second = second_folder.phone(&service);

    first.signs_in("John Doe");
    first.writes_page("2026-01-01");
    first.run(1_000);
    second.signs_in("John Doe");
    second.run(1_000);
    assert_eq!(second.days(), ["2026-01-01"]);

    // Without its socket it looks around as it comes back.
    first.hear(Heard::NetworkGone);
    second.writes_page("2026-01-02");
    second.run(1_000);
    first.run(1_000);
    assert_eq!(first.days(), ["2026-01-01"]);
    first.hear(Heard::NetworkBack);
    first.run(1_000);
    assert_eq!(first.days(), ["2026-01-01", "2026-01-02"]);

    // Beside its socket it looks around every five minutes. Where nothing came nobody is told to read again.
    let told = first.changes();
    first.run(300_000);
    assert_eq!(first.changes(), told);
    assert_eq!(
        first.pulls(),
        [
            "John Doe self/journal",
            "John Doe self/journal+",
            "John Doe self/journal+",
            "John Doe self/journal+",
        ]
    );
}

// Its rows come a few in a turn, each turn is told of, and a page that is written meanwhile goes before the rest of them.
#[test]
fn a_long_first_reading_fills_the_room_and_a_page_written_meanwhile_does_not_wait_for_its_end() {
    let folder = Folder::new("first_reading");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut days = written_elsewhere(&service);
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    while phone.pulls().is_empty() {
        phone.receive_next();
        phone.step();
    }

    phone.receive_next();
    let told = phone.changes();
    while phone.days().is_empty() {
        assert!(phone.step_once());
    }
    assert_eq!(phone.days().len(), 64);
    assert_eq!(phone.changes(), told + 1);

    phone.saves_page("2026-01-01");
    phone.step_once();
    days.push(String::from("2026-01-01"));
    assert_eq!(
        phone.requests(),
        ["/v1/sync/hello John Doe", "/v1/sync/push John Doe 1"]
    );
    assert_eq!(phone.days().len(), 65);

    phone.step();
    phone.run(5_000);
    assert_eq!(phone.days(), days);
    assert_eq!(service.records().len(), days.len());
}

#[test]
fn a_pull_and_a_push_are_out_at_once_and_neither_waits_for_the_other() {
    let first_folder = Folder::new("both_out");
    let second_folder = Folder::new("both_out_elsewhere");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = first_folder.phone(&service);
    let mut other = second_folder.phone(&service);
    phone.signs_in("John Doe");
    other.signs_in("John Doe");
    phone.run(1_000);
    other.run(1_000);

    phone.line().lay_down_for_pulls(&[Fate::Late(50_000), Fate::Answered]);
    phone.hear(Heard::NetworkBack);
    phone.writes_page("2026-01-01");
    phone.run(100);
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );

    phone.run(60_000);
    phone.line().lay_down(&[Fate::Late(50_000), Fate::Answered]);
    phone.writes_page("2026-01-02");
    other.writes_page("2026-01-03");
    phone.hear(Heard::NetworkBack);
    phone.run(1_000);
    assert_eq!(phone.days(), ["2026-01-01", "2026-01-02", "2026-01-03"]);
}

#[test]
fn a_pull_that_the_line_or_the_service_fails_is_asked_again() {
    let fates = [
        Fate::Lost,
        Fate::Silent,
        Fate::Late(90_000),
        Fate::Refused(ErrorCode::Unavailable),
        Fate::BadGateway,
        Fate::SignInPage,
    ];

    for (place, fate) in fates.into_iter().enumerate() {
        let first_folder = Folder::new(&format!("pull_fate_{place}"));
        let second_folder = Folder::new(&format!("pull_fate_elsewhere_{place}"));
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut other = second_folder.phone(&service);
        other.writes_page("2026-01-01");
        other.signs_in("John Doe");
        other.run(1_000);

        let mut phone = first_folder.phone(&service);
        phone.line().lay_down_for_pulls(&[fate, fate, Fate::Answered]);
        phone.signs_in("John Doe");
        phone.run(150_000);

        assert_eq!(phone.days(), ["2026-01-01"], "{fate:?}");
        assert_eq!(phone.pulls(), ["John Doe self/journal"; 3], "{fate:?}");
        assert_eq!(phone.take_failures(), [], "{fate:?}");
    }
}

// Nobody is there to look, and what was left is asked for at once as somebody comes back.
#[test]
fn a_phone_behind_pulls_nothing_and_one_that_comes_back_pulls_at_once() {
    let first_folder = Folder::new("behind");
    let second_folder = Folder::new("behind_elsewhere");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = first_folder.phone(&service);
    let mut other = second_folder.phone(&service);
    phone.signs_in("John Doe");
    other.signs_in("John Doe");
    phone.run(1_000);

    phone.hear(Heard::Behind);
    other.writes_page("2026-01-01");
    other.run(1_000);
    phone.run(24 * 60 * 60 * 1_000);
    assert_eq!(phone.waits(), None);
    assert_eq!(phone.wakes(), 0);
    assert_eq!(phone.days(), [""; 0]);

    phone.hear(Heard::InFront);
    phone.run(100);
    assert_eq!(phone.days(), ["2026-01-01"]);
}

// It is told while its pull is out: once before any of the answer came, and once with some of its rows taken in.
#[test]
fn an_answer_to_a_pull_of_an_account_that_left_shows_the_next_one_nothing() {
    for is_begun in [false, true] {
        let folder = Folder::new(&format!("pull_of_another_{is_begun}"));
        let service: Rc<dyn Service> = Rc::from(service::journal());
        written_elsewhere(&service);
        let mut phone = folder.phone(&service);
        phone.signs_in("John Doe");
        while phone.pulls().is_empty() {
            phone.receive_next();
            phone.step();
        }
        if is_begun {
            phone.receive_next();
            while phone.days().is_empty() {
                assert!(phone.step_once());
            }
        }

        let sign_out = || AskedRequest::SignOut {
            choice: Some(SignOutChoice::Keep),
            cleanup: None,
        };
        phone.store().change_account(sign_out).unwrap();
        phone.signs_in("Jane Doe");
        phone.run(400_000);

        assert_eq!(phone.days(), [""; 0], "{is_begun}");
        assert!(!phone.whole().contains("2025-"), "{is_begun}");
        assert_eq!(
            phone.pulls(),
            [
                "John Doe self/journal",
                "Jane Doe self/journal",
                "Jane Doe self/journal+",
            ],
            "{is_begun}"
        );
    }
}

#[test]
fn a_session_that_ended_is_not_pulled_for_until_its_person_signs_in_again() {
    let folder = Folder::new("pull_session_ended");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    let ended = Fate::Refused(ErrorCode::Unauthenticated);
    phone.line().lay_down_for_pulls(&[ended, Fate::Answered]);
    phone.signs_in("John Doe");
    phone.run(1_000);
    phone.writes_page("2026-01-01");
    phone.hear(Heard::NetworkBack);
    phone.run(60 * 60 * 1_000);
    assert_eq!(phone.pulls().len(), 1);
    assert_eq!(phone.requests(), ["/v1/sync/hello John Doe"]);
    assert_eq!(phone.waits(), None);

    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(1_000);
    assert_eq!(phone.pulls().len(), 3);
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}

// What the phone had is read anew from the service as it stands now, and what is written next reaches it.
#[test]
fn a_service_that_was_restored_is_read_anew_with_nothing_waiting_to_be_sent() {
    let folder = Folder::new("restored");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.writes_page("2026-01-01");
    phone.signs_in("John Doe");
    phone.run(1_000);
    phone.run(300_000);
    phone.run(300_000);

    let restored: Rc<dyn Service> = Rc::from(service::journal_in("ep-2"));
    phone.line().reach(&restored);
    phone.run(300_000);
    assert_eq!(phone.days(), [""; 0]);
    assert_eq!(phone.requests().len(), 2);

    phone.writes_page("2026-01-02");
    phone.run(1_000);
    assert_eq!(phone.days(), ["2026-01-02"]);
    assert_eq!(
        restored.records(),
        [r#"acct:John Doe/journal page "2026-01-02""#]
    );
}

// What a screen read is of the replica before, and an act on it would be refused as another person's.
#[test]
fn a_replica_that_was_replaced_is_told_of_where_no_page_changed() {
    let folder = Folder::new("replaced");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);
    phone.run(300_000);
    let before = phone.changes();

    let restored: Rc<dyn Service> = Rc::from(service::journal_in("ep-2"));
    phone.line().reach(&restored);
    phone.run(300_000);

    assert_eq!(phone.changes(), before + 1);
}

// An answer is read beside the store's own steps, so John may leave between the two. The rows in it are his, and Jane's pull is out as it is said to the store. An answer to him would also end her session, and her page would not go.
#[test]
fn an_answer_that_was_read_before_its_account_left_is_not_taken_for_the_next_ones() {
    let folder = Folder::new("read_before");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    written_elsewhere(&service);
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_pulls(&[Fate::Silent]);
    phone.signs_in("John Doe");
    phone.run(1_000);

    let pull = phone.line().sent().last().unwrap().clone();
    let sent_at = phone.moment();
    let (status, body) = service.answer(&pull, sent_at.wall());
    let heard = phone.store().receive(pull.ask(), status, body, sent_at, phone.moment());
    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    phone.store().change_account(sign_out).unwrap();
    phone.signs_in("Jane Doe");
    phone.run(1_000);
    phone.hear(heard);

    assert_eq!(
        phone.pulls(),
        ["John Doe self/journal", "Jane Doe self/journal"]
    );
    assert_eq!(phone.days(), [""; 0]);
    assert!(!phone.whole().contains("2025-"));

    phone.writes_page("2026-01-01");
    phone.run(1_000);
    assert_eq!(
        service.records()[0],
        r#"acct:Jane Doe/journal page "2026-01-01""#
    );
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_push_and_a_pull_of_two_years_of_pages_take_is_told() {
    let days = (2023..2025).flat_map(|year| {
        (1..=12).flat_map(move |month| (1..=28).map(move |day| (year, month, day)))
    });
    let days: Vec<String> =
        days.map(|(year, month, day)| format!("{year}-{month:02}-{day:02}")).collect();
    let service: Rc<dyn Service> = Rc::from(service::journal());

    let pushing_folder = Folder::new("measured_pushing");
    let mut pushing = pushing_folder.phone(&service);
    for day in &days {
        pushing.writes_page(day);
    }
    pushing.signs_in("John Doe");
    let started = Instant::now();
    pushing.run(60_000);
    println!("{} pages pushed in {:?}", days.len(), started.elapsed());
    assert_eq!(service.records().len(), days.len());

    for round in 0..20 {
        let pulling_folder = Folder::new(&format!("measured_pulling_{round}"));
        let mut pulling = pulling_folder.phone(&service);
        pulling.signs_in("John Doe");
        let started = Instant::now();
        pulling.run(60_000);
        println!("and pulled in {:?}", started.elapsed());
        assert_eq!(pulling.days().len(), days.len());
    }
}
