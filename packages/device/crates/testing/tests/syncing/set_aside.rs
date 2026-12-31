use device_app::turn::{Answer, End, Lane};
use device_kit::acts::Held;
use device_kit::syncing::orders::Heard;
use device_roadmap::coach::records::chat_drafts::Chat;
use device_roadmap::errors::Refusal;
use device_roadmap::list::RoadmapList;
use device_roadmap::open::OpenRoadmap;
use device_roadmap::set_aside::changes::SetAside;
use device_roadmap::step::draft::{Saving, StepDraft, Typed};
use device_roadmap::step::new_step::NewStep;
use device_roadmap::step::typed_step::TypedStep;
use product_roadmap::ids::StepId;
use product_roadmap::records::Link;
use sync_replica::account_change::change::SignOutAnswer;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn did(phone: &mut WholePhone<'_>, answer: Answer<Refusal>) {
    assert_eq!(answer.end(), &End::Done(()));
    phone.follow(answer.turn().clone());
}

// A delete waits on the phone until its app is left.
fn deletes(phone: &mut WholePhone<'_>, answer: Answer<Refusal>) {
    did(phone, answer);
    let left = phone.device.hear(Lane::Roadmap, Heard::Behind);
    phone.follow(left);
}

fn step(open: &Held<OpenRoadmap>, label: &str) -> StepId {
    let mut rows = open.shown().rows().iter();
    rows.find(|row| row.label() == label).unwrap().step().clone()
}

fn note(words: &str) -> StepDraft {
    StepDraft::default().with_note(Some(Typed::new(words.to_owned(), String::new())))
}

fn form(id: &str, name: &str, description: &str, links: Vec<Link>) -> TypedStep {
    let step = NewStep::new(StepId::new(id).unwrap()).with_links(links);
    TypedStep::new(step, name.to_owned(), description.to_owned())
}

fn list(phone: &WholePhone<'_>) -> Held<RoadmapList> {
    phone.device.roadmaps().0.unwrap().into_parts().0
}

// Each change under its roadmap and why it stands there, with its title and its words.
fn told(set_aside: &SetAside) -> Vec<String> {
    let changes = set_aside.groups().iter().flat_map(|group| {
        let head = format!("{:?}, {:?}", group.roadmap(), group.reason());
        let changes = group.changes().iter();
        changes.map(move |change| {
            let words = change.words().replace("\n\n", " | ");
            format!("{head}: {} {:?}: {words}", change.title(), change.deed())
        })
    });
    changes.collect()
}

fn ids(set_aside: &SetAside) -> Vec<String> {
    let changes = set_aside.groups().iter().flat_map(|group| group.changes());
    changes.map(|change| change.id()).collect()
}

// John writes in a roadmap that he deleted on his other phone. His words stand in no roadmap any more. Each change is told once, by the name its step had, until he discards it, and what he discarded does not come back with the app.
#[test]
fn what_was_written_in_a_roadmap_deleted_elsewhere_is_kept_until_it_is_discarded() {
    let services = Services::new();
    let first_folder = Folder::new("set_aside_first");
    let second_folder = Folder::new("set_aside_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n- Last task\n");
    second.comes_to_the_front();

    second.down = Some(Lane::Roadmap);
    let open = second.first_roadmap();
    let renamed = second.device.rename_step(&open, step(&open, "Big task"), "Bigger task");
    did(&mut second, renamed);
    second.marks_the_first_step();
    let renamed = second.device.rename_step(&open, step(&open, "Small task"), "Smaller task");
    did(&mut second, renamed);
    let saving = Saving::new(note("Two at a time."), StepDraft::default());
    let noted = second.device.save_step(&open, step(&open, "Small task"), saving);
    did(&mut second, noted);
    let typed = second.device.keep_draft(&open, step(&open, "Last task"), note("Not saved."));
    did(&mut second, typed);
    // His phone reads the roadmap again after what he wrote, and the list only once he looks at it.
    assert!(second.device.open_roadmap(open.shown().tree()).0.is_some());

    let deleted = {
        let list = list(&first);
        first.device.delete_roadmap(&list, open.shown().tree())
    };
    deletes(&mut first, deleted);
    second.down = None;
    second.comes_to_the_front();

    let read = list(&second);
    let kept = read.shown().set_aside();
    let head = r#"Some("Original roadmap"), RoadmapDeleted"#;
    assert_eq!(
        told(kept),
        [
            format!("{head}: Bigger task StepEdited: Bigger task"),
            format!("{head}: Smaller task StepEdited: Smaller task"),
            format!("{head}: Smaller task NoteEdited: Two at a time."),
            format!("{head}: Last task StepEdited: Not saved."),
        ]
    );
    assert_eq!(list(&first).shown().set_aside().count(), 0);

    let some = [0, 1, 3].map(|place| ids(kept)[place].clone());
    let discarded = second.device.discard_set_aside(&read, &some);
    did(&mut second, discarded);
    let left = [format!("{head}: Smaller task NoteEdited: Two at a time.")];
    assert_eq!(told(list(&second).shown().set_aside()), left);

    // Nothing of the roadmap is known to an app that starts now, so the note goes by its own first line.
    let mut second = WholePhone::new(&second_folder, &services);
    let read = list(&second);
    let left = ["None, RoadmapDeleted: Two at a time. NoteEdited: Two at a time."];
    assert_eq!(told(read.shown().set_aside()), left);
    let all = ids(read.shown().set_aside());
    let discarded = second.device.discard_set_aside(&read, &all);
    did(&mut second, discarded);
    assert_eq!(list(&second).shown().set_aside(), &SetAside::default());
}

// The step alone was deleted. What was typed on its page and not saved is told, and what another step's page keeps is not.
#[test]
fn what_was_typed_on_a_step_deleted_elsewhere_is_kept_until_it_is_discarded() {
    let services = Services::new();
    let first_folder = Folder::new("lost_draft_first");
    let second_folder = Folder::new("lost_draft_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n- Last task\n");
    second.comes_to_the_front();

    let open = second.first_roadmap();
    for (label, words) in [("Big task", "Kept."), ("Small task", "Lost.")] {
        let typed = second.device.keep_draft(&open, step(&open, label), note(words));
        did(&mut second, typed);
    }
    assert_eq!(list(&second).shown().set_aside().count(), 0);

    let there = first.first_roadmap();
    let deleted = first.device.delete_steps(&there, vec![step(&there, "Small task")]);
    deletes(&mut first, deleted);
    second.comes_to_the_front();
    let typed =
        second.device.keep_draft(&open, step(&open, "Small task"), note("Lost, all of it."));
    did(&mut second, typed);
    let read = list(&second);
    let kept = r#"Some("Original roadmap"), StepDeleted: Small task StepEdited: Lost, all of it."#;
    assert_eq!(told(read.shown().set_aside()), [kept]);

    let all = ids(read.shown().set_aside());
    let discarded = second.device.discard_set_aside(&read, &all);
    did(&mut second, discarded);
    assert_eq!(list(&second).shown().set_aside().count(), 0);
    let open = second.first_roadmap();
    let page = open.shown().page(&step(&open, "Big task")).unwrap();
    assert_eq!(page.draft(), &note("Kept."));
}

// John deletes one step on each of his phones. What he has typed to Coach about them goes on where he can still send it.
#[test]
fn what_was_typed_to_coach_about_a_deleted_step_goes_on_in_the_chat_about_its_roadmap() {
    let services = Services::new();
    let first_folder = Folder::new("asked_about_first");
    let second_folder = Folder::new("asked_about_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n- Last task\n");
    second.comes_to_the_front();

    let open = second.first_roadmap();
    let chat = |label: Option<&str>| {
        Chat::new(
            Some(open.shown().tree()),
            label.map(|label| step(&open, label)),
        )
    };
    let field = |phone: &WholePhone<'_>, label: Option<&str>| {
        phone.device.roadmap_question(chat(label)).0.unwrap()
    };
    let typed = |phone: &WholePhone<'_>, label: Option<&str>| {
        let field = field(phone, label);
        field.shown().typed().map(|typed| typed.draft().text().to_owned())
    };
    let asks = [
        (None, "What is first?"),
        (Some("Big task"), "How big is it?"),
        (Some("Small task"), "How small is it?"),
        (Some("Last task"), "Is it the last?"),
    ];
    for (label, words) in asks {
        let field = field(&second, label);
        let kept = second.device.keep_roadmap_question(&field, words.to_owned(), None);
        did(&mut second, kept);
    }

    let there = first.first_roadmap();
    let deleted = first.device.delete_steps(&there, vec![step(&there, "Small task")]);
    deletes(&mut first, deleted);
    assert_eq!(typed(&second, None).as_deref(), Some("What is first?"));
    second.comes_to_the_front();
    let both = "What is first? How small is it?";
    assert_eq!(typed(&second, None).as_deref(), Some(both));
    assert_eq!(typed(&second, Some("Small task")), None);

    let deleted = second.device.delete_steps(&open, vec![step(&open, "Last task")]);
    did(&mut second, deleted);
    let all = "What is first? How small is it? Is it the last?";
    assert_eq!(typed(&second, None).as_deref(), Some(all));
    assert_eq!(typed(&second, None).as_deref(), Some(all));
    let about_a_step = typed(&second, Some("Big task"));
    assert_eq!(about_a_step.as_deref(), Some("How big is it?"));
}

// John has a step's page and the form of a new step open as his other phone deletes the roadmap. The last word of the page and all of the form come after that.
#[test]
fn what_is_still_being_typed_as_its_roadmap_goes_elsewhere_is_kept_until_it_is_discarded() {
    let services = Services::new();
    let first_folder = Folder::new("still_typing_first");
    let second_folder = Folder::new("still_typing_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");
    second.comes_to_the_front();
    let open = second.first_roadmap();
    let tree = open.shown().tree();
    list(&second);

    let deleted = first.device.delete_roadmap(&list(&first), tree);
    deletes(&mut first, deleted);
    second.comes_to_the_front();

    let typed = second.device.keep_draft(&open, step(&open, "Big task"), note("The last word."));
    did(&mut second, typed);
    let links = vec![
        Link::new(
            "https://example.com/one".to_owned(),
            "First page".to_owned(),
        ),
        Link::new("https://example.com/two".to_owned(), String::new()),
    ];
    let forms = [
        form("new-step", "New task", "All about it.", links),
        form("nameless", "", "Without a name.", vec![]),
        form("untouched", " ", "\n", vec![]),
    ];
    for form in forms {
        let typed = second.device.keep_new_step(&open, form);
        did(&mut second, typed);
    }

    let words =
        "New task | All about it. | First page | https://example.com/one | https://example.com/two";
    let head = r#"Some("Original roadmap"), RoadmapDeleted"#;
    // What was typed stands in the order of its steps' ids, and that of a planted step is drawn at random.
    let mut kept = told(list(&second).shown().set_aside());
    kept.sort();
    assert_eq!(
        kept,
        [
            format!("{head}: Big task StepEdited: The last word."),
            format!("{head}: New task NewStep: {words}"),
            format!("{head}: Without a name. NewStep: Without a name."),
        ]
    );

    let mut second = WholePhone::new(&second_folder, &services);
    let read = list(&second);
    let head = "None, RoadmapDeleted";
    let mut kept = told(read.shown().set_aside());
    kept.sort();
    assert_eq!(
        kept,
        [
            format!("{head}: New task NewStep: {words}"),
            format!("{head}: The last word. StepEdited: The last word."),
            format!("{head}: Without a name. NewStep: Without a name."),
        ]
    );
    let all = ids(read.shown().set_aside());
    let discarded = second.device.discard_set_aside(&read, &all);
    did(&mut second, discarded);
    assert_eq!(list(&second).shown().set_aside().count(), 0);
}

// The delete waits on the phone while the page and the form that it closes hand over their words.
#[test]
fn what_is_typed_in_a_roadmap_deleted_here_goes_with_it_however_late_it_comes() {
    let services = Services::new();
    let folder = Folder::new("deleted_here");
    let mut phone = WholePhone::signed_in(&folder, &services);
    phone.comes_to_the_front();
    phone.plants_roadmap("# Original roadmap\n\n- Big task\n");
    phone.comes_to_the_front();
    let open = phone.first_roadmap();
    let tree = open.shown().tree();

    let deleted = phone.device.delete_roadmap(&list(&phone), tree);
    did(&mut phone, deleted);
    let typed = phone.device.keep_draft(&open, step(&open, "Big task"), note("Too late."));
    did(&mut phone, typed);
    let typed = form("new-step", "New task", "", vec![]);
    let typed = phone.device.keep_new_step(&open, typed);
    did(&mut phone, typed);

    let left = phone.device.hear(Lane::Roadmap, Heard::Behind);
    phone.follow(left);
    phone.comes_to_the_front();
    assert_eq!(list(&phone).shown().set_aside().count(), 0);
}

// John's page and form are still there as Jane takes over the phone.
#[test]
fn what_one_person_typed_goes_to_nobody_once_they_have_left() {
    let services = Services::new();
    let folder = Folder::new("typed_by_another");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("John Doe");
    phone.plants_roadmap("# Original roadmap\n\n- Big task\n");
    phone.comes_to_the_front();
    let open = phone.first_roadmap();

    phone.leaves("John Doe");
    phone.answers_to_leave(SignOutAnswer::Keep);
    phone.signs_in("Jane Doe");
    phone.comes_to_the_front();

    let typed = phone.device.keep_draft(&open, step(&open, "Big task"), note("John's words."));
    assert_eq!(typed.end(), &End::NotWritten);
    let typed = form("new-step", "John's task", "", vec![]);
    let typed = phone.device.keep_new_step(&open, typed);
    assert_eq!(typed.end(), &End::NotWritten);
    assert_eq!(list(&phone).shown().set_aside().count(), 0);

    phone.leaves("Jane Doe");
    phone.answers_to_leave(SignOutAnswer::Keep);
    phone.signs_in("John Doe");
    phone.comes_to_the_front();
    assert_eq!(list(&phone).shown().set_aside().count(), 0);
}
