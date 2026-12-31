use device_app::turn::{Answer, End, Lane};
use device_kit::acts::Held;
use device_kit::syncing::orders::Heard;
use device_roadmap::errors::Refusal;
use device_roadmap::open::OpenRoadmap;
use device_roadmap::set_aside::changes::Reason;
use device_roadmap::step::typed_step::TypedStep;
use product_roadmap::ids::StepId;
use product_roadmap::records::{Hue, Link};

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn done<M: Clone>(phone: &mut WholePhone<'_>, answer: Answer<Refusal, M>) -> M {
    let End::Done(made) = answer.end().clone() else {
        panic!("it was not done");
    };
    phone.follow(answer.turn().clone());

    made
}

// A delete waits on the phone until its app is left.
fn deletes(phone: &mut WholePhone<'_>, answer: Answer<Refusal>) {
    done(phone, answer);
    let left = phone.device.hear(Lane::Roadmap, Heard::Behind);
    phone.follow(left);
}

fn step(open: &Held<OpenRoadmap>, label: &str) -> StepId {
    let mut rows = open.shown().rows().iter();
    rows.find(|row| row.label() == label).unwrap().step().clone()
}

fn begins(phone: &mut WholePhone<'_>, name: &str, after: Option<&str>) -> TypedStep {
    let open = phone.first_roadmap();
    let after = after.map(|after| step(&open, after));
    let begun = phone.device.begin_step(&open, name, after);

    done(phone, begun)
}

fn keeps(phone: &mut WholePhone<'_>, typed: &TypedStep) {
    let open = phone.first_roadmap();
    let kept = phone.device.keep_new_step(&open, typed.clone());

    done(phone, kept);
}

// John leaves a step half made and his app is closed. By the time he begins one again his other phone has deleted a step that it was to come before.
#[test]
fn a_step_left_half_made_comes_back_until_it_is_made_or_its_roadmap_is_gone() {
    let services = Services::new();
    let first_folder = Folder::new("half_made_first");
    let second_folder = Folder::new("half_made_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap(
        "# Original roadmap\n\n- Big task\n- Small task\n- Last task\n- Next task\n",
    );
    second.comes_to_the_front();

    let open = second.first_roadmap();
    let begun = begins(&mut second, "New task", Some("Big task"));
    let link = Link::new(
        "https://example.com/one".to_owned(),
        "First page".to_owned(),
    );
    let places = begun
        .step()
        .clone()
        .with_hue(Hue::Plum)
        .with_opens(vec![step(&open, "Last task"), step(&open, "Next task")])
        .with_links(vec![link]);
    let typed = |places| {
        let typed = TypedStep::new(places, "New task".to_owned(), "All about it.".to_owned());
        typed.with_line("example.com/two".to_owned())
    };
    assert_eq!(begun.name(), "New task");
    keeps(&mut second, &typed(places.clone()));

    let there = first.first_roadmap();
    let deleted = first.device.delete_steps(&there, vec![step(&open, "Last task")]);
    deletes(&mut first, deleted);
    let mut second = WholePhone::new(&second_folder, &services);
    second.comes_to_the_front();
    let resumed = begins(&mut second, "Another task", Some("Small task"));
    let places = places
        .with_requires(vec![step(&open, "Big task"), step(&open, "Small task")])
        .with_opens(vec![step(&open, "Next task")]);
    assert_eq!(resumed, typed(places));
    let list = second.device.roadmaps().0.unwrap().into_parts().0;
    assert_eq!(list.shown().set_aside().count(), 0);

    // The last word that was typed reaches the phone once the step is made.
    let created = second.device.create_step(&second.first_roadmap(), resumed.clone());
    done(&mut second, created);
    keeps(&mut second, &resumed);
    let next = begins(&mut second, "", None);
    assert_ne!(next.step().id(), resumed.step().id());
    assert_eq!((next.name(), next.description(), next.line()), ("", "", ""));

    let half = TypedStep::new(next.step().clone(), "Half a task".to_owned(), String::new());
    keeps(&mut second, &half);
    first.comes_to_the_front();
    let list = first.device.roadmaps().0.unwrap().into_parts().0;
    let deleted = first.device.delete_roadmap(&list, open.shown().tree());
    deletes(&mut first, deleted);
    second.comes_to_the_front();
    let list = second.device.roadmaps().0.unwrap().into_parts().0;
    let lost = list.shown().set_aside().groups().iter().flat_map(|group| {
        let changes = group.changes().iter();
        changes.map(move |change| (group.reason(), change.title()))
    });
    assert_eq!(
        lost.collect::<Vec<_>>(),
        [(Reason::RoadmapDeleted, "Half a task")]
    );
}
