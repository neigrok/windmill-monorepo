use std::rc::Rc;

use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};

use sync_core::codes::ErrorCode;
use sync_core::id::{AccountId, ScopeRef};
use sync_replica::decisions::lifecycle::sign_out::SignOutChoice;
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

// Its Undo goes with it, so whoever shows the page reads it again.
#[test]
fn the_end_of_a_hold_is_told_though_nothing_is_sent() {
    let folder = Folder::new("hold_told");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.writes_held_page("2026-01-01");
    phone.run(8_999);
    assert_eq!(phone.changes(), 0);

    phone.run(1);
    assert_eq!(phone.changes(), 1);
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
    phone.writes_held_page("2026-01-02");
    assert_eq!(phone.waits(), Some(9_000));

    phone.run(9_000);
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
    phone.hear(Heard::NetworkGone);
    assert_eq!(phone.store().awaits("1.0.0").unwrap(), Awaits::SignIn);

    phone.hear(Heard::NetworkBack);
    let account = AccountId::new("John Doe").unwrap();
    let again = || AskedRequest::BeginSignIn(account.clone());
    phone.store().change_account(again).unwrap();
    phone.step();
    phone.run(1_000);
    assert_eq!(phone.store().awaits("1.0.0").unwrap(), Awaits::Answers);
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

    let awaits = ["1.0.0", "1.1.0"].map(|version| phone.store().awaits(version).unwrap());
    assert_eq!(awaits, [Awaits::Update, Awaits::Answers]);
    assert!(phone.store().is_held_back("1.0.0").unwrap());

    // Signed out they ask for nothing, so they need no newer app and nothing is held back.
    let sign_out = || AskedRequest::SignOut {
        choice: Some(SignOutChoice::Keep),
        cleanup: None,
    };
    phone.store().change_account(sign_out).unwrap();
    phone.step();
    phone.writes_page("2026-01-02");
    assert_eq!(phone.store().awaits("1.0.0").unwrap(), Awaits::Answers);
    assert!(!phone.store().is_held_back("1.0.0").unwrap());
}

// A room that is not all here says what it waits for, so it is read again when that is another thing than before, and not each time the phone repeats itself.
#[test]
fn whoever_shows_the_store_reads_it_again_when_the_rest_waits_for_something_else() {
    let folder = Folder::new("awaits");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);

    let told = |phone: &mut Phone, heard: Heard| {
        let before = phone.changes();
        phone.hear(heard);
        (
            phone.store().awaits("1.0.0").unwrap(),
            phone.changes() - before,
        )
    };
    assert_eq!(told(&mut phone, Heard::NetworkGone), (Awaits::Network, 1));
    assert_eq!(told(&mut phone, Heard::NetworkGone), (Awaits::Network, 0));
    assert_eq!(told(&mut phone, Heard::NetworkBack), (Awaits::Answers, 1));

    phone.line().lay_down_for_pulls(&[Fate::Refused(ErrorCode::Unauthenticated)]);
    phone.run(1_000);
    let before = phone.changes();
    phone.hear(Heard::NetworkBack);
    phone.run(1_000);
    let after = (
        phone.store().awaits("1.0.0").unwrap(),
        phone.changes() - before,
    );
    assert_eq!(after, (Awaits::SignIn, 1));
}

// The phone has a network in every one of these, so only what the service last did tells whether it is in reach.
#[test]
fn whoever_waits_for_the_rest_is_told_what_keeps_it() {
    let journal = ScopeRef::new("self/journal").unwrap();
    let awaited = |asked: &[Fate], pulled: &[Fate]| {
        let folder = Folder::new("awaits_scope");
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut phone = folder.phone(&service);
        phone.line().lay_down(asked);
        phone.line().lay_down_for_pulls(pulled);

        phone.signs_in("John Doe");
        phone.run(15_000);
        phone.store().awaits_scope(&journal, "1.0.0").unwrap()
    };
    let answered = [Fate::Answered];

    let out_of_reach = [Fate::Lost, Fate::AnswerLost, Fate::Silent, Fate::SignInPage];
    for fate in out_of_reach {
        assert_eq!(
            awaited(&[fate], &answered),
            Some(Awaits::Network),
            "{fate:?}"
        );
    }
    let went_away = awaited(&answered, &[Fate::BadGateway, Fate::Lost]);
    assert_eq!(went_away, Some(Awaits::Network));

    let busy = [
        Fate::Refused(ErrorCode::Unavailable),
        Fate::BadGateway,
        Fate::TooManyRequests,
    ];
    for fate in busy {
        assert_eq!(
            awaited(&[fate], &answered),
            Some(Awaits::Answers),
            "{fate:?}"
        );
        assert_eq!(
            awaited(&answered, &[fate]),
            Some(Awaits::Answers),
            "{fate:?}"
        );
    }

    let still_comes = awaited(&answered, &[Fate::Late(20_000)]);
    assert_eq!(still_comes, Some(Awaits::Answers));

    let is_over = awaited(&[Fate::Refused(ErrorCode::Unauthenticated)], &answered);
    let is_too_old = awaited(&[Fate::Refused(ErrorCode::UpgradeRequired)], &answered);
    assert_eq!(
        [is_over, is_too_old],
        [Some(Awaits::SignIn), Some(Awaits::Update)]
    );
    assert_eq!(awaited(&answered, &answered), None);
}

// What is on its way is with nobody yet and will be soon, so only what cannot go is said to be kept here.
#[test]
fn what_a_person_writes_is_held_back_only_while_something_keeps_it_from_the_service() {
    let folder = Folder::new("held_back");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    let is_held_back = |phone: &Phone| phone.store().is_held_back("1.0.0").unwrap();
    phone.writes_page("2026-01-01");
    phone.hear(Heard::NetworkGone);
    assert!(!is_held_back(&phone));

    phone.signs_in("John Doe");
    assert!(is_held_back(&phone));
    phone.hear(Heard::NetworkBack);
    phone.run(1_000);
    phone.hear(Heard::NetworkGone);
    assert!(!is_held_back(&phone));
    phone.hear(Heard::NetworkBack);
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Late(5_000)]);
    phone.writes_page("2026-01-02");
    phone.run(4_999);
    assert!(!is_held_back(&phone));
    phone.run(1_000);

    // However often it is tried, it is told once.
    phone.line().lay_down(&[Fate::Lost]);
    phone.writes_page("2026-01-03");
    let before = phone.changes();
    phone.run(60_000);
    assert!(is_held_back(&phone));
    assert_eq!(phone.changes() - before, 1);

    phone.line().lay_down(&[Fate::Refused(ErrorCode::Unavailable)]);
    phone.run(60_000);
    assert!(is_held_back(&phone));

    phone.line().lay_down(&[Fate::Answered]);
    phone.run(60_000);
    assert!(!is_held_back(&phone));
}

// Its receipt is then all that comes of a page, and what was kept here is kept no longer.
#[test]
fn a_receipt_that_comes_after_the_network_went_is_told() {
    let folder = Folder::new("receipt_after_the_network");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    let is_held_back = |phone: &Phone| phone.store().is_held_back("1.0.0").unwrap();
    phone.signs_in("John Doe");
    phone.run(1_000);

    phone.line().lay_down(&[Fate::Late(5_000)]);
    phone.writes_page("2026-01-01");
    phone.hear(Heard::NetworkGone);
    assert!(is_held_back(&phone));

    let before = phone.changes();
    phone.run(5_000);
    assert!(!is_held_back(&phone));
    assert_eq!(phone.changes() - before, 1);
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
