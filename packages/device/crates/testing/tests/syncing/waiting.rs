use std::rc::Rc;

use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::service::{self, Service};

use sync_core::codes::ErrorCode;
use sync_core::id::AccountId;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::{Folder, Person};

#[test]
fn a_held_page_goes_when_its_hold_ends_and_at_once_where_the_app_is_left() {
    let folder = Folder::new("holds");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.writes_held_page("2026-01-01");
    assert_eq!(phone.waits(), Some(9_000));
    phone.run(8_999);
    assert_eq!(phone.requests(), ["/v1/sync/hello John Doe"]);
    phone.run(1);
    assert_eq!(
        phone.requests(),
        ["/v1/sync/hello John Doe", "/v1/sync/push John Doe 1"]
    );

    phone.run(1_000);
    phone.writes_held_page("2026-01-02");
    phone.hear(Heard::Behind);
    phone.run(1_000);
    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
            "/v1/sync/push John Doe 2",
        ]
    );
    assert_eq!(phone.waits(), None);
}

#[test]
fn a_hold_that_ends_while_a_push_is_out_ends_when_it_said() {
    let folder = Folder::new("hold_beside_a_push");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Late(20_000), Fate::Answered]);
    phone.writes_page("2026-01-01");
    assert_eq!(phone.waits(), Some(60_000));
    phone.writes_held_page("2026-01-02");
    assert_eq!(phone.waits(), Some(9_000));

    phone.run(9_000);
    assert_eq!(phone.waits(), Some(51_000));
    phone.run(12_000);
    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );
}

// Its connections ended with the freeze and nobody said so: the time that went by does.
#[test]
fn a_phone_that_was_frozen_with_a_push_out_sends_it_again_as_it_wakes() {
    let folder = Folder::new("frozen");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Silent, Fate::Answered]);
    phone.writes_page("2026-01-01");
    phone.hear(Heard::Behind);
    phone.freeze(3 * 60 * 60 * 1_000);
    phone.hear(Heard::InFront);
    phone.run(1_000);

    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
            "/v1/sync/push John Doe 1",
        ]
    );
    assert_eq!(phone.waits(), None);
}

// Nobody is asked again for an account whose session ended, however often there is something to send, until its person signs in again.
#[test]
fn a_session_that_ended_stops_every_request_and_a_new_one_sends_what_waited() {
    let folder = Folder::new("session_ended");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Refused(ErrorCode::Unauthenticated), Fate::Answered]);
    phone.writes_page("2026-01-01");
    phone.run(1_000);
    phone.writes_page("2026-01-02");
    phone.hear(Heard::NetworkBack);
    phone.run(60 * 60 * 1_000);
    assert_eq!(
        phone.requests(),
        ["/v1/sync/hello John Doe", "/v1/sync/push John Doe 1"]
    );
    assert_eq!(phone.waits(), None);

    let account = AccountId::new("John Doe").unwrap();
    let again = || AskedRequest::BeginSignIn(account.clone());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(1_000);
    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );
}

#[test]
fn a_build_the_service_refuses_asks_it_nothing_more() {
    let folder = Folder::new("build_refused");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.line().lay_down(&[Fate::Refused(ErrorCode::UpgradeRequired)]);
    phone.signs_in("John Doe");
    phone.run(1_000);
    phone.writes_page("2026-01-01");
    phone.hear(Heard::InFront);
    phone.run(60 * 60 * 1_000);

    assert_eq!(phone.requests(), ["/v1/sync/hello John Doe"]);
    assert_eq!(phone.waits(), None);
    assert_eq!(phone.days(), ["2026-01-01"]);
}

#[test]
fn a_network_that_is_back_and_an_app_that_is_opened_cut_the_wait_short() {
    let folder = Folder::new("network_back");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Lost]);
    phone.writes_page("2026-01-01");
    phone.run(60 * 60 * 1_000);
    for heard in [Heard::NetworkBack, Heard::InFront] {
        // A wait is drawn at random and may be none at all, so another request may be out by now.
        while phone.is_asking() {
            phone.run(100);
        }
        let made = phone.requests().len();
        phone.hear(heard);
        assert_eq!(phone.requests().len(), made + 1);
    }
    while phone.is_asking() {
        phone.run(100);
    }

    phone.line().lay_down(&[Fate::Answered]);
    phone.hear(Heard::NetworkBack);
    phone.run(100);
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}
