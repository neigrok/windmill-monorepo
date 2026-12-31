use std::time::Instant;

use device_app::turn::{End, Lane};
use device_kit::acts::Held;
use device_kit::syncing::orders::Heard;
use device_roadmap::acts::mark_step::StepMark;
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::step::new_step::NewStep;
use device_roadmap::step::typed_step::TypedStep;
use product_roadmap::account::OpeningStatus;
use product_roadmap::ids::StepId;
use product_roadmap::records::{Hue, Link};

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn opened(phone: &WholePhone, title: &str) -> Held<OpenRoadmap> {
    let list = phone.device.roadmaps().0.unwrap().into_parts().0;
    let listed = list.shown().listings().iter().find(|listing| listing.title() == Some(title));
    let tree = listed.unwrap().tree();
    let asked = phone.device.open_roadmap(tree).0.unwrap();
    let Asked::Open(open) = asked.into_parts().0 else {
        panic!("{title} is not read");
    };

    *open
}

fn step_named(open: &Held<OpenRoadmap>, name: &str) -> StepId {
    open.shown().rows().iter().find(|row| row.label() == name).unwrap().step().clone()
}

// Between "Big task" and "Small task" of the original roadmap.
fn makes_a_step_between(phone: &mut WholePhone, name: &str, opening: Option<&str>) {
    let open = opened(phone, "Original roadmap");
    let End::Done(begun) = phone.device.begin_step(&open, "", None).end().clone() else {
        panic!("no step was begun");
    };
    let link = Link::new("https://example.com/rope".to_owned(), "Rope".to_owned());
    let step = NewStep::new(begun.step().id().clone())
        .with_hue(Hue::Plum)
        .with_requires(vec![step_named(&open, "Big task")])
        .with_opens(vec![step_named(&open, "Small task")])
        .with_roadmap(opening.map(|title| opened(phone, title).shown().tree()))
        .with_links(vec![link]);

    let typed = TypedStep::new(step, name.to_owned(), String::new());
    let answer = phone.device.create_step(&open, typed);
    assert!(matches!(answer.end(), End::Done(_)));
    phone.follow(answer.turn().clone());

    // What it opens is written before the next reading.
    let read = phone.device.roadmaps().1;
    phone.follow(read);
}

// What the page of a step says of its places.
fn places(phone: &WholePhone, name: &str) -> (Vec<String>, Vec<String>, Option<OpeningStatus>) {
    let open = opened(phone, "Original roadmap");
    let page = open.shown().page(&step_named(&open, name)).unwrap();
    let requires = page.requires().iter().map(|row| row.label().to_owned()).collect();
    let opens = page.opens().iter().map(|row| row.label().to_owned()).collect();

    (
        requires,
        opens,
        page.row().opens().map(|opened| opened.status()),
    )
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_second_phone_sees_a_new_step_in_all_its_places() {
    let services = Services::new();
    let first_folder = Folder::new("placed_first");
    let second_folder = Folder::new("placed_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Other roadmap\n\n- Other task\n");
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");

    makes_a_step_between(&mut first, "New task", Some("Other roadmap"));
    second.comes_to_the_front();

    let between = (
        names(&["Big task"]),
        names(&["Small task"]),
        Some(OpeningStatus::Loaded),
    );
    assert_eq!(places(&second, "New task"), between);

    let open = opened(&second, "Original roadmap");
    let page = open.shown().page(&step_named(&open, "New task")).unwrap();
    let links: Vec<&str> = page.links().iter().map(Link::label).collect();
    assert_eq!(page.row().hue(), Hue::Plum);
    assert_eq!(links, ["Rope"]);
}

// Each phone makes its own step in the same place, and one of them deletes the roadmap that the other's step opens.
#[test]
fn steps_made_in_one_place_on_both_phones_both_stand_there() {
    let services = Services::new();
    let first_folder = Folder::new("both_placed_first");
    let second_folder = Folder::new("both_placed_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Other roadmap\n\n- Other task\n");
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");
    second.comes_to_the_front();

    first.down = Some(Lane::Roadmap);
    second.down = Some(Lane::Roadmap);
    makes_a_step_between(&mut first, "First task", Some("Other roadmap"));
    makes_a_step_between(&mut second, "Second task", None);

    let list = second.device.roadmaps().0.unwrap().into_parts().0;
    let other = opened(&second, "Other roadmap").shown().tree();
    let deleted = second.device.delete_roadmap(&list, other);
    assert_eq!(deleted.end(), &End::Done(()));
    second.follow(deleted.turn().clone());

    // A delete waits on the phone until its app is left.
    second.down = None;
    let left = second.device.hear(Lane::Roadmap, Heard::Behind);
    second.follow(left);
    second.comes_to_the_front();
    first.down = None;
    first.comes_to_the_front();
    second.comes_to_the_front();

    // The service ends the steps that open a deleted roadmap, but not one that reaches it later.
    for phone in [&first, &second] {
        let between = |opened| (names(&["Big task"]), names(&["Small task"]), opened);
        assert_eq!(
            places(phone, "First task"),
            between(Some(OpeningStatus::Unknown))
        );
        assert_eq!(places(phone, "Second task"), between(None));

        let mut before = places(phone, "Small task").0;
        before.sort();
        assert_eq!(before, ["First task", "Original roadmap", "Second task"]);
    }
}

#[test]
#[ignore = "it measures, and only a release build tells anything"]
fn the_time_a_signed_in_phone_takes_to_read_its_roadmaps_is_told() {
    let services = Services::new();
    let folder = Folder::new("measured_signed_in");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();

    let planted = |title: &str, steps: usize| {
        let steps: String = (0..steps).map(|step| format!("- Task {step}\n")).collect();
        format!("# {title}\n\n{steps}")
    };
    phone.plants_roadmap(&planted("Large roadmap", 5000));
    for place in 1..20 {
        phone.plants_roadmap(&planted(&format!("Roadmap {place}"), 250));
    }

    // Half of the rounds before the roadmaps are put in ten folders, and half after.
    for round in 0..10 {
        if round == 5 {
            let list = phone.device.roadmaps().0.unwrap().into_parts().0;
            for (place, pair) in list.shown().listings().chunks(2).enumerate() {
                let name = format!("Folder {place}");
                let made = phone.device.create_folder(&list, &name, Some(pair[0].tree()));
                let End::Done(folder) = *made.end() else {
                    panic!("no folder was made");
                };
                phone.follow(made.turn().clone());

                let filed = phone.device.file_roadmap(&list, pair[1].tree(), Some(folder));
                phone.follow(filed.turn().clone());
            }
        }

        let started = Instant::now();
        let list = phone.device.roadmaps().0.unwrap().into_parts().0;
        println!("the list {:?}", started.elapsed());
        assert_eq!(list.shown().listings().len(), 20);

        for title in ["Large roadmap", "Roadmap 1"] {
            let open = opened(&phone, title);
            let step = open.shown().rows()[round].step().clone();
            let mark = StepMark::Complete {
                out_of_order: false,
            };
            let marked = phone.device.mark_step(&open, step, mark);

            let started = Instant::now();
            phone.device.open_roadmap(open.shown().tree());
            println!("{title} after a mark {:?}", started.elapsed());
            phone.follow(marked.turn().clone());
        }
    }
}
