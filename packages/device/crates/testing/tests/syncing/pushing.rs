use std::rc::Rc;

use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;

use crate::pages::{Folder, Person};

#[test]
fn what_was_written_signed_out_goes_once_after_a_hello_as_the_account_that_signs_in() {
    let folder = Folder::new("signs_in");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.writes_page("2026-01-01");
    phone.hear(Heard::InFront);
    phone.run(60_000);
    assert_eq!(phone.requests(), [""; 0]);
    assert_eq!(phone.waits(), None);

    phone.signs_in("John Doe");
    phone.run(1_000);
    phone.writes_page("2026-01-02");
    phone.run(1_000);

    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
            "/v1/sync/push John Doe 2",
        ]
    );
    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );
    // It asks the socket whether it is still there.
    let looks_again = phone.waits().unwrap();
    assert!((23_000..=25_000).contains(&looks_again), "{looks_again}");
}

// Whatever the line does to a request, its entries go again under the numbers they had, and the service holds each page once.
#[test]
fn a_push_that_the_line_or_the_service_fails_goes_again_as_it_was() {
    let fates = [
        Fate::Lost,
        Fate::AnswerLost,
        Fate::Silent,
        Fate::Late(90_000),
        Fate::Refused(ErrorCode::Unavailable),
        Fate::BadGateway,
        Fate::SignInPage,
    ];

    for (place, fate) in fates.into_iter().enumerate() {
        let folder = Folder::new(&format!("fate_{place}"));
        let service: Rc<dyn Service> = Rc::from(service::journal());
        let mut phone = folder.phone(&service);
        phone.signs_in("John Doe");
        phone.run(1_000);

        phone.line().lay_down(&[fate, Fate::Answered]);
        phone.writes_page("2026-01-01");
        phone.run(600_000);

        assert_eq!(
            phone.requests(),
            [
                "/v1/sync/hello John Doe",
                "/v1/sync/push John Doe 1",
                "/v1/sync/push John Doe 1",
            ],
            "{fate:?}"
        );
        assert_eq!(
            service.records(),
            [r#"acct:John Doe/journal page "2026-01-01""#],
            "{fate:?}"
        );
        assert_eq!(phone.take_failures(), [], "{fate:?}");
    }
}

#[test]
fn a_hello_that_fails_is_said_again_and_nothing_goes_before_it_is_answered() {
    let folder = Folder::new("hello_fails");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);

    phone.line().lay_down(&[
        Fate::Lost,
        Fate::SignInPage,
        Fate::Refused(ErrorCode::Unavailable),
        Fate::Answered,
    ]);
    phone.writes_page("2026-01-01");
    phone.signs_in("John Doe");
    phone.run(60_000);

    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/hello John Doe",
            "/v1/sync/hello John Doe",
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
        ]
    );
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}

// Whoever shows the store reads it again after a step that changed it: one that numbers a page, and one that takes what the service said of it.
#[test]
fn a_page_whose_phone_shares_its_id_with_another_goes_again_under_a_new_one() {
    let folder = Folder::new("forked");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.line().lay_down_for_pulls(&[Fate::Silent]);
    phone.signs_in("John Doe");
    phone.run(1_000);
    assert_eq!(phone.changes(), 0);

    phone.writes_page("2026-01-01");
    phone.run(1_000);
    phone.hear(Heard::InFront);
    phone.run(1_000);
    assert_eq!(phone.changes(), 2);

    phone.line().lay_down(&[Fate::Refused(ErrorCode::ReplicaForked), Fate::Answered]);
    phone.writes_page("2026-01-02");
    phone.run(1_000);
    assert_eq!(phone.changes(), 6);
    assert_eq!(
        phone.requests(),
        [
            "/v1/sync/hello John Doe",
            "/v1/sync/push John Doe 1",
            "/v1/sync/push John Doe 2",
            "/v1/sync/push John Doe 1",
        ]
    );
    assert_eq!(
        service.records(),
        [
            r#"acct:John Doe/journal page "2026-01-01""#,
            r#"acct:John Doe/journal page "2026-01-02""#,
        ]
    );
}
