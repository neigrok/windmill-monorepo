use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::turn::Lane;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

#[test]
fn two_phones_send_all_three_products_and_a_service_that_is_down_holds_up_no_other() {
    let services = Services::new();
    let first_folder = Folder::new("first_phone");
    let second_folder = Folder::new("second_phone");
    let mut first = WholePhone::new(&first_folder, &services);
    let mut second = WholePhone::new(&second_folder, &services);

    for phone in [&mut first, &mut second] {
        let rests = Progress::Stands(Standstill::Rests);
        assert_eq!(phone.signs_in("John Doe"), rests);
    }

    first.down = Some(Lane::Gym);
    first.comes_to_the_front();
    first.makes_routine("Small day");
    first.writes_page("2026-01-01");
    first.plants_roadmap("# Big roadmap\n\n- Big task\n- Small task\n");
    second.comes_to_the_front();
    second.makes_routine("Big day");
    second.writes_page("2026-01-02");

    let pages = ["journalState 1", "page 2"];
    let steps = ["edge 2", "kind 3", "meta 1", "node 3", "tree 1"];
    assert_eq!(services.counts(Lane::Journal), pages);
    assert_eq!(services.counts(Lane::Roadmap), steps);
    assert_eq!(services.counts(Lane::Gym), ["routine 1"]);
    assert_eq!(first.waiting, [Lane::Gym]);
    assert_eq!(second.waiting, []);

    first.down = None;
    first.comes_to_the_front();
    assert_eq!(services.counts(Lane::Journal), pages);
    assert_eq!(services.counts(Lane::Roadmap), steps);
    assert_eq!(services.counts(Lane::Gym), ["routine 2"]);
    assert_eq!(first.waiting, []);
}
