use std::rc::Rc;

use device_kit::syncing::orders::{AskId, Heard};
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, Person};

// John's push is on its way as he signs out and Jane signs in. His answer comes after, to a store that is hers.
#[test]
fn an_answer_to_an_account_that_left_writes_nothing_and_is_not_waited_for() {
    let folder = Folder::new("account_left");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Late(5_000), Fate::Answered]);
    phone.writes_page("2026-01-01");
    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    phone.store().change_account(sign_out).unwrap();
    phone.signs_in("Jane Doe");
    phone.writes_page("2026-01-02");
    phone.run(1_000);
    // The hello was the first, and the pull and the socket took the two between.
    assert_eq!(phone.given_up(), [AskId::new(4)]);

    let before = phone.whole();
    phone.run(10_000);
    assert_eq!(phone.whole(), before);
    assert_eq!(phone.days(), ["2026-01-02"]);
    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
            "/v1/sync/push Jane Doe 1",
        ]
    );
    assert_eq!(
        service.records(),
        [
            r#"acct:Jane Doe/journal page "2026-01-02""#,
            r#"acct:John Doe/journal page "2026-01-01""#,
        ]
    );
}

// The answer says that the session is over, and means the one before. It comes after John signed in again.
#[test]
fn an_answer_to_a_credential_that_was_replaced_does_not_stop_the_new_one() {
    let folder = Folder::new("credential_replaced");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    let ended = Fate::RefusedLate(ErrorCode::Unauthenticated, 5_000);
    phone.line().lay_down(&[ended, Fate::Answered]);
    phone.writes_page("2026-01-01");
    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(10_000);
    phone.writes_page("2026-01-02");
    phone.run(1_000);

    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );
}

// The same said of a pull, which stops the store as well.
#[test]
fn an_answer_to_a_pull_with_a_credential_that_was_replaced_does_not_stop_the_new_one() {
    let folder = Folder::new("credential_of_a_pull_replaced");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    let ended = Fate::RefusedLate(ErrorCode::Unauthenticated, 5_000);
    phone.line().lay_down_for_pulls(&[ended, Fate::Answered]);
    phone.signs_in("John Doe");
    phone.run(1_000);
    assert_eq!(phone.pulls().len(), 1);

    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(10_000);
    phone.writes_page("2026-01-01");
    phone.run(1_000);

    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}

// The answer is in and no step has taken it as John signs in again.
#[test]
fn an_answer_that_was_not_taken_yet_goes_with_the_credential_it_was_given_to() {
    let folder = Folder::new("answer_not_taken");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Silent, Fate::Answered]);
    phone.writes_page("2026-01-01");
    let body = br#"{"error":"unauthenticated"}"#;
    let answer = ServerAnswer::new(401, body, phone.moment(), phone.moment());
    let ask = AskId::new(3);
    phone.store().hear(Heard::Answered { ask, answer });
    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(10_000);

    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}

// Both requests are out at once: John's, which nobody waits for, and Jane's. What becomes of his is nothing to hers.
#[test]
fn the_end_of_a_request_that_was_given_up_is_not_taken_for_the_end_of_the_next() {
    for fate in [Fate::Late(5_000), Fate::Lost] {
        let folder = Folder::new("two_out");
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut phone = folder.phone(&service);
        phone.signs_in("John Doe");
        phone.run(1_000);

        phone.line().lay_down(&[fate, Fate::Late(10_000), Fate::Answered]);
        phone.line().lay_down_for_pulls(&[Fate::Silent]);
        phone.writes_page("2026-01-01");
        let sign_out = || AskedRequest::SignOut {
            choice: Some(SignOutChoice::Keep),
            cleanup: None,
        };
        phone.store().change_account(sign_out).unwrap();
        phone.signs_in("Jane Doe");
        phone.writes_page("2026-01-02");
        let before = phone.whole();
        phone.run(9_999);
        assert_eq!(phone.whole(), before, "{fate:?}");

        phone.run(1_000);
        assert_eq!(
            phone.requests(),
            [
                "/v1/sync/hello John Doe",
                "/v1/sync/push John Doe 1",
                "/v1/sync/push Jane Doe 1",
            ],
            "{fate:?}"
        );
    }
}

// Its pulls had failed for an hour, and the next one was minutes away.
#[test]
fn whoever_signs_in_again_is_read_for_at_once_whatever_the_store_had_to_wait_for() {
    let folder = Folder::new("read_at_once");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_pulls(&[Fate::BadGateway]);
    phone.signs_in("John Doe");
    phone.run(3_600_000);
    while phone.waits().unwrap() < 10_000 {
        phone.run(10_000);
    }

    let asked = phone.pulls().len();
    let again = || AskedRequest::BeginSignIn(AccountId::new("John Doe").unwrap());
    phone.store().change_account(again).unwrap();
    phone.step();

    assert_eq!(phone.pulls().len(), asked + 1);
}
