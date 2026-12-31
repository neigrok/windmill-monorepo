use device_app::turn::{Answer, End, Lane};
use device_kit::acts::Held;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::Heard;
use device_roadmap::errors::Refusal;
use device_roadmap::landed::{Landed, Meeting};
use device_roadmap::open::OpenRoadmap;
use device_roadmap::step::draft::{Saving, StepDraft, Typed};
use device_roadmap::step::new_step::NewStep;
use device_roadmap::step::typed_step::TypedStep;
use product_roadmap::ids::StepId;
use product_roadmap::records::EdgeKey;
use rusqlite::Connection;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// On a phone without a connection, so the server hears of it once the app comes to the front.
fn writes(answer: &Answer<Refusal>) {
    assert_eq!(answer.end(), &End::Done(()));
}

fn deletes(phone: &mut WholePhone<'_>, label: &str) {
    let open = phone.first_roadmap();
    let deleted = phone.device.delete_steps(&open, vec![step(&open, label)]);
    writes(&deleted);

    phone.follow(deleted.turn().clone());
    let left = phone.device.hear(Lane::Roadmap, Heard::Behind);
    phone.follow(left);
}

fn step(open: &Held<OpenRoadmap>, label: &str) -> StepId {
    let mut rows = open.shown().rows().iter();
    rows.find(|row| row.label() == label).unwrap().step().clone()
}

fn told(landed: &[Landed]) -> Vec<String> {
    let told = landed.iter().map(|landed| match landed.meeting() {
        Meeting::Follows {
            removed,
            followed,
            made_at,
            ..
        } => {
            let whose = if made_at.is_some() {
                "made here"
            } else {
                "linked here"
            };
            format!(
                "{}, {whose}: {removed:?} went, it follows {followed:?}",
                landed.name()
            )
        }
        Meeting::CameBack => format!("{} is back", landed.name()),
    });
    told.collect()
}

fn clears(phone: &mut WholePhone<'_>, landed: &Landed) {
    let linked_from = match landed.meeting() {
        Meeting::Follows { linked_from, .. } => linked_from.clone(),
        Meeting::CameBack => Vec::new(),
    };
    let open = phone.first_roadmap();
    let cleared = phone.device.clear_landed(&open, landed.step().clone(), linked_from);
    writes(&cleared);
    phone.follow(cleared.turn().clone());
}

// John makes a step and a link on one phone while his other one deletes the step they come from. The first phone tells him what they follow now, each once, however the app ends in between.
#[test]
fn a_step_that_landed_after_the_one_before_it_was_deleted_is_told_once_with_what_it_follows() {
    let services = Services::new();
    let first_folder = Folder::new("landed_first");
    let second_folder = Folder::new("landed_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n  - Small task\n- Last task\n");
    second.comes_to_the_front();

    let open = second.first_roadmap();
    let small = step(&open, "Small task");
    let made = NewStep::new(StepId::new("new").unwrap()).with_requires(vec![small.clone()]);
    let made = TypedStep::new(made, "New task".to_owned(), String::new());
    assert!(matches!(
        second.device.create_step(&open, made).end(),
        End::Done(_)
    ));
    let link = EdgeKey::new(small, step(&open, "Last task"));
    writes(&second.device.link_steps(&open, link, true));
    deletes(&mut first, "Small task");
    assert_eq!(told(second.first_roadmap().shown().landed()), [""; 0]);

    second.comes_to_the_front();
    first.comes_to_the_front();
    let follows = [
        r#"Last task, linked here: ["Small task"] went, it follows ["Big task"]"#,
        r#"New task, made here: ["Small task"] went, it follows ["Big task"]"#,
    ];
    // They stand in the order of their steps' ids, and that of a planted step is drawn at random.
    let mut landed = second.first_roadmap().shown().landed().to_vec();
    landed.sort_by(|one, other| one.name().cmp(other.name()));
    assert_eq!(told(&landed), follows);
    assert_eq!(told(first.first_roadmap().shown().landed()), [""; 0]);

    clears(&mut second, &landed[1]);
    drop(second);
    let mut second = WholePhone::new(&second_folder, &services);
    let landed = second.first_roadmap().shown().landed().to_vec();
    assert_eq!(told(&landed), follows[..1]);
    clears(&mut second, &landed[0]);
    assert_eq!(told(second.first_roadmap().shown().landed()), [""; 0]);
}

// The words were typed as the step still stood. Its roadmap goes later, and with it all that the phone noted of its steps.
#[test]
fn a_step_that_a_change_brought_back_is_told_until_its_roadmap_is_gone() {
    let services = Services::new();
    let first_folder = Folder::new("came_back_first");
    let second_folder = Folder::new("came_back_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");
    second.comes_to_the_front();

    let open = second.first_roadmap();
    deletes(&mut first, "Small task");
    second.comes_to_the_front();
    let words = Typed::new("All about it.".to_owned(), String::new());
    let words = StepDraft::default().with_description(Some(words));
    let saved = second.device.save_step(
        &open,
        step(&open, "Small task"),
        Saving::new(words, StepDraft::default()),
    );
    writes(&saved);
    second.follow(saved.turn().clone());
    second.comes_to_the_front();
    first.comes_to_the_front();
    assert_eq!(
        told(second.first_roadmap().shown().landed()),
        ["Small task is back"]
    );
    assert_eq!(told(first.first_roadmap().shown().landed()), [""; 0]);

    let tree = open.shown().tree();
    let list = first.device.roadmaps().0.unwrap().into_parts().0;
    let deleted = first.device.delete_roadmap(&list, tree);
    writes(&deleted);
    first.follow(deleted.turn().clone());
    let left = first.device.hear(Lane::Roadmap, Heard::Behind);
    first.follow(left);
    second.comes_to_the_front();
    second.looks_around();
    drop(second);

    let place = DataPlace::new(second_folder.path(), second_folder.path());
    let store = Connection::open(place.store("roadmap")).unwrap();
    let noted = "SELECT count(*) FROM body WHERE instr(CAST(place AS TEXT), 'landing:') > 0";
    let noted: u32 = store.query_row(noted, [], |row| row.get(0)).unwrap();
    assert_eq!(noted, 0);
}
