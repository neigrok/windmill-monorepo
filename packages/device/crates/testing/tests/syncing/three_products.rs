use device_app::turn::Lane;
use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::Heard;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

#[test]
fn two_phones_send_all_three_products_and_a_service_that_is_down_holds_up_no_other() {
    let services = Services::new();
    let first_folder = Folder::new("first_phone");
    let second_folder = Folder::new("second_phone");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);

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

    // Whoever looks at either phone sees what was made on both.
    second.comes_to_the_front();
    let made = [
        vec!["2026-01-01", "2026-01-02"],
        vec!["Big day", "Small day"],
        vec!["Big roadmap"],
    ];
    assert_eq!(first.shown(), made);
    assert_eq!(second.shown(), made);
    assert_eq!(
        [first.take_reports(), second.take_reports()],
        [vec![], vec![]]
    );
}

// A roadmap of many steps comes in many turns, and shows no count until its steps and its marks are both here. Until the journal was read whole, a page may still be on its way.
#[test]
fn a_room_that_is_still_filling_says_so_and_shows_no_count_of_half_a_roadmap() {
    // The marks of a small roadmap come after its steps, and those of a large one before its last steps.
    for tasks in [10, 100] {
        shows_no_half_count(tasks);
    }
}

fn shows_no_half_count(tasks: usize) {
    let services = Services::new();
    let first_folder = Folder::new(&format!("counts_first_{tasks}"));
    let second_folder = Folder::new(&format!("counts_second_{tasks}"));
    let mut first = WholePhone::signed_in(&first_folder, &services).watched();
    first.comes_to_the_front();
    let steps: Vec<String> = (1..=tasks).map(|step| format!("- Small task {step}")).collect();
    first.plants_roadmap(&format!("# Big roadmap\n\n{}\n", steps.join("\n")));
    first.marks_the_first_step();
    let counted = format!("1 of {} done, first open true", tasks + 1);
    assert_eq!(first.seen.last().unwrap(), &counted);

    let mut second = WholePhone::signed_in(&second_folder, &services).watched();
    second.comes_to_the_front();

    assert_eq!(
        second.seen,
        [
            "first open false",
            "first open true",
            "on its way, first open true",
            counted.as_str(),
        ]
    );
    assert_eq!(
        [first.take_reports(), second.take_reports()],
        [vec![], vec![]]
    );
}

// Only a room that was read whole may say that there is nothing in it. That of somebody who is not signed in is whole from the start.
#[test]
fn an_empty_room_is_told_from_one_whose_records_are_still_to_come() {
    let services = Services::new();
    let alone = Folder::new("empty_signed_out");
    let alone = WholePhone::new(&alone, &services);
    assert_eq!(alone.still_missing(), (None, true, true));

    let folder = Folder::new("empty_signed_in");
    let mut phone = WholePhone::signed_in(&folder, &services);
    assert_eq!(phone.still_missing(), (Some(Awaits::Answers), false, false));

    for lane in [Lane::Gym, Lane::Roadmap] {
        phone.down = Some(lane);
        let turn = phone.device.hear(lane, Heard::NetworkGone);
        phone.follow(turn);
    }
    assert_eq!(phone.still_missing(), (Some(Awaits::Network), false, false));

    phone.down = None;
    for lane in [Lane::Gym, Lane::Roadmap] {
        let turn = phone.device.hear(lane, Heard::NetworkBack);
        phone.follow(turn);
    }
    phone.comes_to_the_front();
    assert_eq!(phone.still_missing(), (None, true, true));
    assert_eq!(phone.shown(), [vec![], vec![], Vec::<String>::new()]);
    assert_eq!(phone.take_reports(), []);
}
