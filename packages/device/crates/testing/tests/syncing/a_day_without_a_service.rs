use std::rc::Rc;

use device_kit::syncing::orders::Heard;
use device_testing::line::Fate;
use device_testing::service::{self, Service};
use sync_core::codes::ErrorCode;

use crate::pages::{Folder, Person};

// The longest wait between two tries is five minutes, and each is drawn at random below it: two and a half minutes on average, so some 580 tries in a day in front, and as many again of what is pulled.
#[test]
fn a_service_that_is_down_for_a_day_wakes_a_phone_in_front_seldom_and_one_behind_never() {
    let folder = Folder::new("down_for_a_day");
    let service: Rc<dyn Service> = Rc::from(service::journal());
    let mut phone = folder.phone(&service);
    phone.signs_in("John Doe");
    phone.run(1_000);
    let a_day = 24 * 60 * 60 * 1_000;

    phone.line().lay_down(&[Fate::Refused(ErrorCode::Unavailable)]);
    phone.line().lay_down_for_pulls(&[Fate::Refused(ErrorCode::Unavailable)]);
    phone.writes_page("2026-01-01");
    phone.run(a_day);
    let in_front = phone.wakes();
    assert!(
        (900..1_500).contains(&in_front),
        "{in_front} wakes in a day"
    );

    phone.hear(Heard::Behind);
    phone.run(a_day);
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
