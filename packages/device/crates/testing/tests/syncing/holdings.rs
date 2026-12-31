use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::turn::Lane;
use device_gym::holding::{GymHolding, HoldingKind};
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// How many pages, what the gym holds, and how many roadmaps.
fn counted(phone: &WholePhone<'_>) -> (usize, Option<GymHolding>, usize) {
    let holdings = phone.device.holdings().0;

    (holdings.pages(), holdings.gym(), holdings.roadmaps())
}

fn is_work_kept(phone: &WholePhone<'_>) -> bool {
    phone.device.holdings().0.is_work_kept()
}

#[test]
fn a_phone_nobody_is_signed_in_on_counts_what_each_room_holds() {
    let services = Services::new();
    let folder = Folder::new("counted");
    let mut phone = WholePhone::new(&folder, &services);
    assert_eq!(counted(&phone), (0, None, 0));

    phone.writes_page("2026-01-01");
    phone.writes_page("2026-01-02");
    phone.writes_over("2026-01-02", "Big task", "");
    phone.makes_routine("Big day");
    phone.makes_routine("Small day");
    phone.plants_roadmap("# Big roadmap\n\n- Big task\n- Small task\n");
    let routines = GymHolding::new(HoldingKind::Routines, 2);
    assert_eq!(counted(&phone), (1, Some(routines), 1));

    // One workout says more of a gym than all its routines.
    phone.starts_workout("Big day");
    let workouts = GymHolding::new(HoldingKind::Workouts, 1);
    assert_eq!(counted(&phone), (1, Some(workouts), 1));
    assert!(!is_work_kept(&phone));
}

#[test]
fn changes_that_an_account_left_are_told_of_until_it_is_back() {
    let services = Services::new();
    let folder = Folder::new("left_changes");
    let mut phone = WholePhone::new(&folder, &services);
    let rests = Progress::Stands(Standstill::Rests);

    // All of it was sent, so nothing waits here for anybody.
    phone.signs_in("John Doe");
    phone.makes_routine("Big day");
    phone.leaves("John Doe");
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);
    assert!(!is_work_kept(&phone));

    phone.signs_in("John Doe");
    phone.comes_to_the_front();
    phone.down = Some(Lane::Gym);
    phone.makes_routine("Small day");
    phone.leaves("John Doe");
    assert_eq!(phone.answers_to_leave(SignOutAnswer::Keep), rests);
    phone.down = None;
    assert!(is_work_kept(&phone));
    assert_eq!(counted(&phone), (0, None, 0));

    phone.signs_in("John Doe");
    phone.comes_to_the_front();
    assert_eq!(services.counts(Lane::Gym), ["routine 2"]);
    assert!(!is_work_kept(&phone));
}

// The two pages together are longer than a page may be, so the service takes the first alone.
#[test]
fn a_refused_page_that_an_account_left_is_told_of_too() {
    let services = Services::new();
    let first_folder = Folder::new("refused_first");
    let second_folder = Folder::new("refused_second");
    let mut first = WholePhone::new(&first_folder, &services);
    let mut second = WholePhone::new(&second_folder, &services);
    first.signs_in("John Doe");
    second.signs_in("John Doe");

    first.writes_over("2026-01-01", "", &"a".repeat(70_000));
    second.writes_over("2026-01-01", "", &"b".repeat(70_000));
    second.leaves("John Doe");
    let rests = Progress::Stands(Standstill::Rests);
    assert_eq!(second.answers_to_leave(SignOutAnswer::Keep), rests);

    assert!(is_work_kept(&second));
    assert!(!is_work_kept(&first));
}
