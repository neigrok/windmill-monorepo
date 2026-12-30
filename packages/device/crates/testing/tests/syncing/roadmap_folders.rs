use std::collections::BTreeSet;
use std::thread;
use std::time::Duration;

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::turn::{Answer, End, Lane};
use device_kit::acts::Held;
use device_kit::syncing::orders::Heard;
use device_roadmap::errors::Refusal;
use device_roadmap::list::RoadmapList;
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::step::draft::Typed;
use product_roadmap::ids::{FolderId, TreeId};
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// Whoever puts their roadmaps in folders, with a phone of theirs.
struct Owner<'s> {
    phone: WholePhone<'s>,
}

impl<'s> Owner<'s> {
    fn signed_in(folder: &Folder, services: &'s Services) -> Owner<'s> {
        Owner {
            phone: WholePhone::signed_in(folder, services),
        }
    }

    // Everything done goes out at once, or waits for the network.
    fn goes_offline(&mut self) {
        self.phone.down = Some(Lane::Roadmap);
    }

    fn comes_back(&mut self) {
        self.phone.down = None;
        self.phone.comes_to_the_front();
    }

    fn list(&self) -> Held<RoadmapList> {
        self.phone.device.roadmaps().0.unwrap().into_parts().0
    }

    fn plant(&mut self, title: &str) {
        self.phone.plants_roadmap(&format!("# {title}\n\n- Big task\n"));
    }

    fn plant_in(&mut self, folder: FolderId, title: &str) {
        self.phone.plants_roadmap_in(Some(folder), &format!("# {title}\n\n- Big task\n"));
    }

    fn roadmap(&self, title: &str) -> TreeId {
        let list = self.list();
        let listed = list.shown().listings().iter();
        listed.clone().find(|listed| listed.title() == Some(title)).unwrap().tree()
    }

    fn folder(&self, name: &str) -> FolderId {
        let list = self.list();
        let folders = list.shown().folders().iter();
        folders.clone().find(|folder| folder.name() == name).unwrap().id()
    }

    fn done<M>(&mut self, answer: Answer<Refusal, M>) {
        assert!(matches!(answer.end(), End::Done(_)));
        self.phone.follow(answer.turn().clone());
        // The phones read the machine's clock, which may stand still between two writes.
        thread::sleep(Duration::from_millis(5));
    }

    fn make(&mut self, name: &str, roadmap: Option<TreeId>) {
        let made = self.phone.device.create_folder(&self.list(), name, roadmap);
        self.done(made);
    }

    fn file(&mut self, title: &str, folder: Option<FolderId>) {
        let filed = self.phone.device.file_roadmap(&self.list(), self.roadmap(title), folder);
        self.done(filed);
    }

    fn rename(&mut self, folder: FolderId, name: &str) {
        let renamed = self.phone.device.rename_folder(&self.list(), folder, name);
        self.done(renamed);
    }

    // Over what stands there as the person begins to write.
    fn guide(&mut self, folder: FolderId, guide: &str) {
        let list = self.list();
        let mut listed = list.shown().folders().iter();
        let over = listed.find(|listed| listed.id() == folder).unwrap().guide().to_owned();
        let typed = Typed::new(guide.to_owned(), over);

        let written = self.phone.device.write_folder_guide(&list, folder, typed);
        self.done(written);
    }

    fn delete(&mut self, folder: FolderId, roadmaps: BTreeSet<TreeId>) {
        let deleted = self.phone.device.delete_folder(&self.list(), folder, roadmaps);
        self.done(deleted);
    }

    fn settle(&mut self) {
        let settled = self.phone.device.settle_folders(&self.list());
        self.done(settled);
    }

    // What an Undo would hold is let go as the app is left.
    fn leave(&mut self) {
        let left = self.phone.device.hear(Lane::Roadmap, Heard::Behind);
        self.phone.follow(left);
    }

    // Each folder with its guide and its roadmaps, and then those in none.
    fn shown(&self) -> Vec<String> {
        let list = self.list();
        let filed = |folder: Option<FolderId>| {
            let listed = list.shown().listings().iter();
            let filed = listed.filter(|listed| listed.folder() == folder);
            let titles: BTreeSet<&str> = filed.map(|listed| listed.title().unwrap()).collect();
            titles.into_iter().collect::<Vec<_>>()
        };

        let folders = list.shown().folders().iter().map(|folder| {
            let roadmaps = filed(Some(folder.id()));
            assert_eq!(roadmaps.len(), folder.roadmaps().len());
            format!(
                "{} [{}]: {}",
                folder.name(),
                folder.guide(),
                roadmaps.join(", ")
            )
        });
        folders.chain([filed(None).join(", ")]).collect()
    }
}

#[test]
fn a_second_phone_sees_each_folder_with_its_name_its_guide_and_what_stands_in_it() {
    let services = Services::new();
    let first_folder = Folder::new("filed_first");
    let second_folder = Folder::new("filed_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();

    first.plant("Big roadmap");
    first.plant("Small roadmap");
    first.plant("Loose roadmap");
    let big = first.roadmap("Big roadmap");
    first.make(" Work ", Some(big));
    first.make("Reading", None);
    let work = first.folder("Work");
    let reading = first.folder("Reading");
    first.guide(work, "Weekdays only.");
    first.file("Small roadmap", Some(work));
    first.file("Loose roadmap", Some(reading));
    first.file("Loose roadmap", None);
    first.rename(reading, "Books");
    second.phone.comes_to_the_front();

    let expected = [
        "Books []: ",
        "Work [Weekdays only.]: Big roadmap, Small roadmap",
        "Loose roadmap",
    ];
    assert_eq!(first.shown(), expected);
    assert_eq!(second.shown(), expected);

    let taken = second.phone.device.create_folder(&second.list(), "WORK", None);
    let refused = Refusal::TakenFolderName {
        holder_name: String::from("Work"),
    };
    assert_eq!(taken.end(), &End::Refused(refused));
}

// Of two folders one roadmap was put into the later stays, and a name and a guide written of one folder at once both do.
#[test]
fn what_two_phones_did_with_their_folders_at_once_ends_the_same_on_both() {
    let services = Services::new();
    let first_folder = Folder::new("both_filed_first");
    let second_folder = Folder::new("both_filed_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();

    first.plant("Big roadmap");
    first.make("Work", None);
    first.make("Reading", None);
    let work = first.folder("Work");
    let reading = first.folder("Reading");
    second.phone.comes_to_the_front();

    first.goes_offline();
    second.goes_offline();
    first.file("Big roadmap", Some(work));
    first.rename(work, "Job");
    second.file("Big roadmap", Some(reading));
    second.guide(work, "Weekdays only.");

    second.comes_back();
    first.comes_back();
    second.phone.comes_to_the_front();

    let expected = ["Job [Weekdays only.]: ", "Reading []: Big roadmap", ""];
    assert_eq!(first.shown(), expected);
    assert_eq!(second.shown(), expected);
}

// The roadmap itself is open on both phones, and no list.
#[test]
fn a_roadmap_moved_from_its_own_details_is_moved_on_the_other_phone_too() {
    let services = Services::new();
    let first_folder = Folder::new("moved_first");
    let second_folder = Folder::new("moved_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();

    first.plant("Big roadmap");
    first.make("Work", None);
    let big = first.roadmap("Big roadmap");
    let work = first.folder("Work");
    second.phone.comes_to_the_front();

    let open = |owner: &Owner<'_>| {
        let asked = owner.phone.device.open_roadmap(big).0.unwrap();
        let (asked, watch) = asked.into_parts();
        let Asked::Open(open) = asked else {
            panic!("it is all here");
        };
        (*open, watch)
    };
    let folder = |open: &Held<OpenRoadmap>| open.shown().details().unwrap().folder();
    let (seen, watch) = open(&second);
    assert_eq!(folder(&seen), None);

    let moved = first.phone.device.file_roadmap(&open(&first).0, big, Some(work));
    first.done(moved);
    second.phone.comes_to_the_front();

    assert!(second.phone.device.is_roadmap_outdated(&watch).0);
    for owner in [&first, &second] {
        assert_eq!(folder(&open(owner).0), Some(work));
        assert_eq!(owner.shown(), ["Work []: Big roadmap", ""]);
    }
}

// The page of a folder is open here while the folder is renamed, or deleted, on the other phone.
#[test]
fn a_roadmap_made_in_a_folder_is_in_it_on_both_phones_and_in_none_where_the_folder_was_deleted_meanwhile()
 {
    let services = Services::new();
    let first_folder = Folder::new("made_in_first");
    let second_folder = Folder::new("made_in_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();

    first.make("Work", None);
    first.make("Reading", None);
    let work = first.folder("Work");
    let reading = first.folder("Reading");
    second.phone.comes_to_the_front();

    first.goes_offline();
    second.goes_offline();
    first.plant_in(work, "Big roadmap");
    first.plant_in(reading, "Small roadmap");
    second.rename(work, "Job");
    second.delete(reading, BTreeSet::new());
    second.leave();

    first.comes_back();
    second.comes_back();
    first.phone.comes_to_the_front();

    let expected = ["Job []: Big roadmap", "Small roadmap"];
    assert_eq!(first.shown(), expected);
    assert_eq!(second.shown(), expected);
}

// Two phones settle before either hears of the other.
#[test]
fn folders_made_on_two_phones_under_one_name_read_as_one_and_become_one() {
    let services = Services::new();
    let first_folder = Folder::new("twins_first");
    let second_folder = Folder::new("twins_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);

    first.goes_offline();
    second.goes_offline();
    first.plant("Big roadmap");
    let big = first.roadmap("Big roadmap");
    first.make("Work", Some(big));
    second.plant("Small roadmap");
    let small = second.roadmap("Small roadmap");
    second.make("work", Some(small));
    let younger = second.folder("work");
    second.guide(younger, "Weekdays only.");

    first.comes_back();
    second.comes_back();
    first.phone.comes_to_the_front();
    let read_as_one = ["Work []: Big roadmap, Small roadmap", ""];
    assert_eq!(first.shown(), read_as_one);
    assert_eq!(second.shown(), read_as_one);

    first.goes_offline();
    second.goes_offline();
    let become_one = ["Work [Weekdays only.]: Big roadmap, Small roadmap", ""];
    for owner in [&mut first, &mut second] {
        owner.settle();
        assert_eq!(owner.shown(), become_one);
        owner.leave();
    }

    first.comes_back();
    second.comes_back();
    first.phone.comes_to_the_front();
    for owner in [&first, &second] {
        assert_eq!(owner.shown(), become_one);
        assert_ne!(owner.folder("Work"), younger);

        // Nothing is left to settle, and nothing is written.
        assert!(!owner.list().shown().has_twins_to_settle());
        let again = owner.phone.device.settle_folders(&owner.list());
        assert_eq!(again.end(), &End::Done(()));
        assert!(again.turn().more().is_empty());
    }
}

#[test]
fn a_folder_made_signed_out_joins_the_one_of_its_name_in_the_account() {
    let services = Services::new();
    let first_folder = Folder::new("joined_first");
    let mut first = Owner::signed_in(&first_folder, &services);
    first.phone.comes_to_the_front();
    first.plant("Big roadmap");
    let big = first.roadmap("Big roadmap");
    first.make("Work", Some(big));
    let work = first.folder("Work");
    first.guide(work, "Weekdays only.");

    let second_folder = Folder::new("joined_second");
    let mut second = Owner {
        phone: WholePhone::new(&second_folder, &services),
    };
    second.plant("Small roadmap");
    let small = second.roadmap("Small roadmap");
    second.make("Work", Some(small));
    assert!(matches!(
        second.phone.signs_in("John Doe"),
        Progress::Stands(Standstill::Asks(_))
    ));
    second.phone.answers(SignInChoice::Add);

    second.settle();
    second.leave();
    first.phone.comes_to_the_front();

    let expected = ["Work [Weekdays only.]: Big roadmap, Small roadmap", ""];
    assert_eq!(second.shown(), expected);
    assert_eq!(first.shown(), expected);
}

// The question named one roadmap, and the other phone puts a second in while it stands.
#[test]
fn a_deleted_folder_takes_the_roadmaps_that_were_asked_about_and_leaves_the_others_in_none() {
    let services = Services::new();
    let first_folder = Folder::new("ended_first");
    let second_folder = Folder::new("ended_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();

    for title in [
        "Big roadmap",
        "Late roadmap",
        "Moved roadmap",
        "Small roadmap",
    ] {
        first.plant(title);
    }
    let big = first.roadmap("Big roadmap");
    let moved = first.roadmap("Moved roadmap");
    let small = first.roadmap("Small roadmap");
    first.make("Work", Some(big));
    first.make("Reading", Some(small));
    let work = first.folder("Work");
    first.file("Moved roadmap", Some(work));
    let reading = first.folder("Reading");
    first.guide(reading, "One chapter a day.");
    let losses = |folder| first.phone.device.folder_losses(&first.list(), folder).0.unwrap();
    let asked: BTreeSet<TreeId> = losses(work).roadmaps().iter().copied().collect();
    assert_eq!(asked, BTreeSet::from([big, moved]));

    second.phone.comes_to_the_front();
    second.file("Late roadmap", Some(work));
    second.file("Moved roadmap", None);
    first.phone.comes_to_the_front();

    first.delete(work, asked);
    first.delete(reading, BTreeSet::new());
    let left = ["Late roadmap, Moved roadmap, Small roadmap"];
    assert_eq!(first.shown(), left);

    let taken_out = first.phone.device.file_roadmap(&first.list(), big, None);
    assert_eq!(taken_out.end(), &End::Refused(Refusal::GoneRoadmap(big)));

    // They wait on the phone, as a roadmap's delete does.
    second.phone.comes_to_the_front();
    let before = [
        "Reading [One chapter a day.]: Small roadmap",
        "Work []: Big roadmap, Late roadmap",
        "Moved roadmap",
    ];
    assert_eq!(second.shown(), before);

    first.leave();
    second.phone.comes_to_the_front();
    assert_eq!(second.shown(), left);

    // Asked once more, it is gone already.
    second.delete(work, BTreeSet::from([big]));
    let gone = second.phone.device.file_roadmap(&second.list(), small, Some(work));
    assert_eq!(gone.end(), &End::Refused(Refusal::GoneFolder(work)));
}

// The first phone's page is open while the second one writes, and then while it deletes the folder.
#[test]
fn a_folders_guide_written_on_both_phones_keeps_both_and_ends_with_the_folder() {
    let services = Services::new();
    let first_folder = Folder::new("guided_first");
    let second_folder = Folder::new("guided_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();
    first.make("Work", None);
    let work = first.folder("Work");
    second.phone.comes_to_the_front();

    let has_guide = |owner: &Owner<'_>| {
        let losses = owner.phone.device.folder_losses(&owner.list(), work).0;
        losses.unwrap().has_guide()
    };
    assert!(!has_guide(&second));
    second.guide(work, "Weekdays only.");
    assert!(has_guide(&second));

    first.phone.comes_to_the_front();
    let typed = Typed::new("Mornings first.".to_owned(), String::new());
    let written = first.phone.device.write_folder_guide(&first.list(), work, typed);
    first.done(written);
    second.phone.comes_to_the_front();
    let both = ["Work [Weekdays only.\n\nMornings first.]: ", ""];
    assert_eq!(first.shown(), both);
    assert_eq!(second.shown(), both);

    second.delete(work, BTreeSet::new());
    second.leave();
    first.phone.comes_to_the_front();
    let typed = Typed::new("Evenings too.".to_owned(), String::new());
    let late = first.phone.device.write_folder_guide(&first.list(), work, typed);
    assert_eq!(late.end(), &End::Refused(Refusal::GoneFolder(work)));
    assert_eq!(first.shown(), [""]);
}

// The list comes in several answers, and the roadmap in the younger folder with the last of them.
#[test]
fn folders_of_one_name_are_left_alone_until_the_whole_list_is_here() {
    let services = Services::new();
    let first_folder = Folder::new("whole_first");
    let second_folder = Folder::new("whole_second");
    let mut first = Owner::signed_in(&first_folder, &services);
    let mut second = Owner::signed_in(&second_folder, &services);

    second.goes_offline();
    first.phone.comes_to_the_front();
    first.make("Work", None);
    second.make("Work", None);
    let younger = second.folder("Work");
    second.comes_back();
    for number in 1..=8 {
        second.make(&format!("Folder {number}"), None);
        let folder = second.folder(&format!("Folder {number}"));
        second.guide(folder, &"Big guide ".repeat(400));
    }
    second.plant("Big roadmap");
    second.file("Big roadmap", Some(younger));

    let third_folder = Folder::new("whole_third");
    let mut third = Owner::signed_in(&third_folder, &services);
    third.phone.slow = Some(Lane::Roadmap);
    third.phone.comes_to_the_front();
    let mut parts = 0;
    while third.list().shown().awaits().is_some() {
        assert!(!third.list().shown().has_twins_to_settle());
        third.settle();
        parts += 1;
        third.phone.late_answers_come();
    }
    assert!(parts > 2, "{parts} parts");

    third.phone.slow = None;
    third.phone.late_answers_come();
    assert!(third.list().shown().has_twins_to_settle());
    third.settle();
    let list = third.list();
    let work = list.shown().folders().iter().find(|folder| folder.name() == "Work").unwrap();
    assert_ne!(work.id(), younger);
    assert_eq!(work.roadmaps().len(), 1);
}
