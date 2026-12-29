use device_app::turn::Lane;
use device_kit::syncing::orders::Heard;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn trains(phone: &mut WholePhone<'_>) {
    phone.starts_workout("Big day");
    phone.logs_set();
    phone.finishes_workout();
}

#[test]
fn a_workout_is_told_to_be_on_this_phone_alone_while_its_service_cannot_be_reached() {
    let services = Services::new();
    let folder = Folder::new("unsent_workouts");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [false]);

    phone.down = Some(Lane::Gym);
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [true, false]);

    phone.down = None;
    phone.comes_to_the_front();
    assert_eq!(phone.unsent_workouts(), [false, false]);
}

// The account knows of both workouts, and not of all that was lifted in the second.
#[test]
fn a_workout_the_account_knows_is_here_alone_for_a_set_it_has_not_and_not_for_its_finish() {
    let services = Services::new();
    let folder = Folder::new("unsent_set");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.starts_workout("Big day");
    phone.logs_set();

    let gone = phone.device.hear(Lane::Gym, Heard::NetworkGone);
    phone.follow(gone);
    phone.down = Some(Lane::Gym);
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [false]);

    phone.down = None;
    let back = phone.device.hear(Lane::Gym, Heard::NetworkBack);
    phone.follow(back);
    phone.starts_workout("Big day");
    phone.logs_set();
    phone.down = Some(Lane::Gym);
    phone.logs_set();
    phone.finishes_workout();
    assert_eq!(phone.unsent_workouts(), [true, false]);
}

#[test]
fn a_workout_is_on_no_phone_alone_where_nobody_signed_in_and_on_this_one_where_the_session_ended() {
    let services = Services::new();
    let anonymous_folder = Folder::new("unsent_anonymous");
    let mut anonymous = WholePhone::new(&anonymous_folder, &services);
    let gone = anonymous.device.hear(Lane::Gym, Heard::NetworkGone);
    anonymous.follow(gone);
    anonymous.makes_routine("Big day");
    trains(&mut anonymous);
    assert_eq!(anonymous.unsent_workouts(), [false]);

    let folder = Folder::new("unsent_session");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.makes_routine("Big day");
    phone.is_let_in = false;
    trains(&mut phone);
    assert_eq!(phone.unsent_workouts(), [true]);
}
