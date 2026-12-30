use std::thread;
use std::time::Duration;

use device_app::turn::Lane;
use device_roadmap::activity::MomentKind;
use device_roadmap::acts::mark_step::StepMark;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn completes(phone: &mut WholePhone<'_>, name: &str) {
    let open = phone.first_roadmap();
    let row = open.shown().rows().iter().find(|row| row.label() == name).unwrap();
    let complete = StepMark::Complete {
        out_of_order: false,
    };

    let marked = phone.device.mark_step(&open, row.step().clone(), complete);
    phone.follow(marked.turn().clone());
    // The phones read the machine's clock, which may stand still between two writes.
    thread::sleep(Duration::from_millis(5));
}

fn moments(phone: &WholePhone<'_>) -> Vec<(MomentKind, String, u64)> {
    let activity = phone.first_roadmap().shown().activity(None);
    let moments = activity.moments().iter();

    moments
        .map(|moment| {
            let name = moment.row().label().to_owned();
            (moment.kind(), name, moment.at().millis())
        })
        .collect()
}

#[test]
fn both_phones_tell_the_same_of_what_happened_on_either_while_they_were_apart() {
    let services = Services::new();
    let first_folder = Folder::new("told_first");
    let second_folder = Folder::new("told_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");
    second.comes_to_the_front();
    assert_eq!(moments(&second), moments(&first));

    first.down = Some(Lane::Roadmap);
    second.down = Some(Lane::Roadmap);
    completes(&mut first, "Original roadmap");
    completes(&mut second, "Original roadmap");
    completes(&mut second, "Small task");
    completes(&mut first, "Big task");

    second.down = None;
    second.comes_to_the_front();
    first.down = None;
    first.comes_to_the_front();
    second.comes_to_the_front();

    let told = moments(&first);
    assert_eq!(moments(&second), told);
    let completed: Vec<&str> = told
        .iter()
        .filter(|(kind, ..)| *kind == MomentKind::Completed)
        .map(|(_, name, _)| name.as_str())
        .collect();
    assert_eq!(completed, ["Big task", "Small task", "Original roadmap"]);
    assert_eq!(told.len(), 6);
}
