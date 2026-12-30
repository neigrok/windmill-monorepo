use std::rc::Rc;

use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;

use crate::pages::{Folder, Person};

// A socket is tried every quarter of a minute on average, as the law has it, and each that fails has the store pull at once and wait anew: some 1,900 wakes in three hours in front.
#[test]
fn a_service_that_is_down_for_hours_wakes_a_phone_in_front_seldom_and_one_behind_never() {
    let folder = Folder::new("down_for_hours");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);
    let three_hours = 3 * 60 * 60 * 1_000;

    phone.line().lay_down(&[Fate::Refused(ErrorCode::Unavailable)]);
    phone.line().lay_down_for_pulls(&[Fate::Refused(ErrorCode::Unavailable)]);
    phone.writes_page("2026-01-01");
    phone.run(three_hours);
    let in_front = phone.wakes();
    assert!(
        (1_600..2_200).contains(&in_front),
        "{in_front} wakes in three hours"
    );

    phone.hear(Heard::Behind);
    phone.run(three_hours);
    assert_eq!(phone.wakes() - in_front, 0);

    phone.line().lay_down(&[Fate::Answered]);
    phone.line().lay_down_for_pulls(&[Fate::Answered]);
    phone.hear(Heard::InFront);
    phone.run(1_000);
    assert_eq!(
        service.records(),
        [r#"acct:John Doe/journal page "2026-01-01""#]
    );
}
