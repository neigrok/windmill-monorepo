use std::thread;
use std::time::Duration;

use device_app::turn::{End, Lane};
use device_roadmap::step::draft::Typed;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

#[test]
fn a_second_phone_sees_the_new_name_of_a_roadmap() {
    let services = Services::new();
    let first_folder = Folder::new("renamed_first");
    let second_folder = Folder::new("renamed_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n");
    second.comes_to_the_front();
    assert_eq!(second.first_roadmap().shown().title(), "Original roadmap");

    first.renames_the_first_roadmap(" Renamed roadmap ");
    second.comes_to_the_front();

    assert_eq!(second.shown()[2], ["Renamed roadmap"]);
    assert_eq!(second.first_roadmap().shown().title(), "Renamed roadmap");
}

// Of two names the one given last stays, whichever phone comes back first. What else was written of the roadmap meanwhile stays too.
#[test]
fn a_roadmap_renamed_on_both_phones_at_once_ends_under_one_name() {
    let services = Services::new();
    let first_folder = Folder::new("both_renamed_first");
    let second_folder = Folder::new("both_renamed_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n");
    second.comes_to_the_front();

    first.down = Some(Lane::Roadmap);
    second.down = Some(Lane::Roadmap);
    first.renames_the_first_roadmap("Earlier name");
    let guide = Typed::new("Be kind.".to_owned(), String::new());
    let written = first.device.write_guide(&first.first_roadmap(), guide);
    assert_eq!(written.end(), &End::Done(()));
    first.follow(written.turn().clone());

    // The phones read the machine's clock, which may stand still between two writes.
    thread::sleep(Duration::from_millis(5));
    second.renames_the_first_roadmap("Later name");
    assert_eq!(first.shown()[2], ["Earlier name"]);
    assert_eq!(second.shown()[2], ["Later name"]);

    second.down = None;
    second.comes_to_the_front();
    first.down = None;
    first.comes_to_the_front();
    second.comes_to_the_front();

    for phone in [&first, &second] {
        let open = phone.first_roadmap();
        assert_eq!(phone.shown()[2], ["Later name"]);
        assert_eq!(open.shown().title(), "Later name");
        assert_eq!(open.shown().details().unwrap().guide(), "Be kind.");
    }
}
