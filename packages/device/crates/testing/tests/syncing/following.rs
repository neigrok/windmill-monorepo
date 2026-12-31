use std::mem;
use std::sync::Arc;

use device_account::account_desk::Standstill;
use device_app::account::Progress;
use device_app::device::Device;
use device_app::turn::{End, Lane};
use device_kit::service_call::ServiceAnswer;
use device_kit::store::DataPlace;
use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::{Heard, Speaker};
use device_roadmap::coach::standing_reading::{Extent, StandingReading};
use device_roadmap::errors::Unreadable;
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::owners_progress::OwnersProgress;
use device_roadmap::reading::RoadmapReading;
use device_roadmap::roadmaps::Roadmaps;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::graph::StepState;
use product_roadmap::records::Visibility;
use sync_core::id::AccountId;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::pages::Folder;
use crate::reopened::fail_next_sync;
use crate::whole_phone::{Services, WholePhone};

// What a phone shows of a roadmap that somebody shares: its title, once it is here.
#[derive(Debug, PartialEq)]
enum Seen {
    Open(String),
    OnItsWay(Awaits),
    Missing,
}

impl Seen {
    fn new(asked: Asked) -> Seen {
        match asked {
            Asked::Open(open) => Seen::Open(open.shown().title().to_owned()),
            Asked::OnItsWay(awaits) => Seen::OnItsWay(awaits),
            Asked::Missing => Seen::Missing,
        }
    }
}

// Somebody who pasted the address of a roadmap on a phone of theirs.
struct Reader<'s> {
    phone: WholePhone<'s>,
    pasted: TreeId,
}

impl<'s> Reader<'s> {
    fn new(phone: WholePhone<'s>, link: &str) -> Reader<'s> {
        Reader {
            phone,
            pasted: Device::roadmap_address(link).unwrap().tree(),
        }
    }

    fn follows(&mut self) {
        let followed = self.phone.device.follow_roadmap(self.pasted);
        self.phone.follow(followed);
    }

    fn lets_go(&mut self) {
        let let_go = self.phone.device.let_go_of_roadmap(self.pasted);
        self.phone.follow(let_go);
    }

    fn sees(&self) -> Seen {
        let asked = self.phone.device.shared_roadmap(self.pasted, None).0;
        Seen::new(asked.unwrap().into_parts().0)
    }

    // As whom the roadmaps were asked for since this was last asked, one after the other.
    fn speakers(&mut self) -> Vec<Speaker> {
        let asked = mem::take(&mut self.phone.speakers).into_iter();
        let asked = asked.filter(|(lane, _)| *lane == Lane::Roadmap);

        let mut speakers: Vec<Speaker> = asked.map(|(_, speaker)| speaker).collect();
        speakers.dedup();
        speakers
    }
}

// What Coach is shown of the person's roadmaps, or of one that a call of its names.
#[derive(Clone)]
struct CoachReads(Extent);

impl ReadingFunction for CoachReads {
    type Answer = Result<Vec<String>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let mut reading = RoadmapReading::new(store).ok().unwrap();
        let standing = StandingReading::new(self.0).standing(&mut reading).ok().unwrap();

        let listed = standing.listings().into_iter();
        let listed = listed.map(|listed| listed.title().unwrap().to_owned()).collect();
        Ok(Ok(listed))
    }
}

struct Sharer<'s> {
    phone: WholePhone<'s>,
}

impl<'s> Sharer<'s> {
    // A person who shows one roadmap to everybody that has its link.
    fn new(folder: &Folder, services: &'s Services) -> Sharer<'s> {
        let mut phone = WholePhone::signed_in(folder, services);
        phone.comes_to_the_front();
        phone.plants_roadmap("# Original roadmap\n\n- Big task\n- Small task\n");

        let mut sharer = Sharer { phone };
        sharer.shows_it(Visibility::Public);
        sharer
    }

    fn shows_it(&mut self, visibility: Visibility) {
        let set = self.phone.device.set_visibility(&self.phone.first_roadmap(), visibility);
        assert_eq!(set.end(), &End::Done(()));
        self.phone.follow(set.turn().clone());
    }

    fn link(&self) -> String {
        let tree = self.phone.first_roadmap().shown().tree();
        format!("{}/t/{}", Device::APP_ORIGIN, tree.text())
    }

    // What the service tells a reader of how far they are.
    fn progress(&self) -> Arc<OwnersProgress> {
        let open = self.phone.first_roadmap();
        let done = open.shown().rows().iter().filter(|row| row.state() == StepState::Complete);
        let marks = done.map(|row| {
            let step = row.step().as_str();
            format!(r#"{{"node":"{step}","status":"complete","at":"1000:0:sharer"}}"#)
        });
        let marks: Vec<String> = marks.collect();

        let body = format!(r#"{{"marks":[{}],"subtrees":[]}}"#, marks.join(","));
        let answer = ServiceAnswer::new(Some((200, body.as_bytes())));
        Arc::new(OwnersProgress::heard(answer).unwrap())
    }
}

// In the order of the names, since a phone names its steps by chance.
fn standings(open: &OpenRoadmap) -> Vec<(&str, StepState)> {
    let rows = open.rows().iter();
    let mut standings: Vec<_> = rows.map(|row| (row.label(), row.state())).collect();
    standings.sort_unstable_by_key(|(label, _)| *label);
    standings
}

// The title of it that lies in the store of a phone that is not running.
fn left_in(folder: &Folder, tree: TreeId) -> Seen {
    let place = DataPlace::new(folder.path(), folder.path());
    let roadmaps = Roadmaps::new(&place, Presence::new(false)).unwrap();

    let asked = roadmaps.shared(tree, None, "1.0.0").unwrap().into_parts().0;
    Seen::new(asked.unwrap())
}

#[test]
fn a_shared_roadmap_is_read_while_it_is_open_here_whether_or_not_somebody_is_signed_in() {
    let services = Services::new();
    let sharers_folder = Folder::new("followed_sharer");
    let mut sharer = Sharer::new(&sharers_folder, &services);
    let link = sharer.link();

    let nobodys_folder = Folder::new("followed_by_nobody");
    let janes_folder = Folder::new("followed_by_jane");
    let nobodys = WholePhone::new(&nobodys_folder, &services);
    let mut janes = WholePhone::new(&janes_folder, &services);
    janes.signs_in("Jane Doe");

    for phone in [nobodys, janes] {
        let mut reader = Reader::new(phone, &link);
        reader.phone.comes_to_the_front();

        let unreached = reader.phone.device.hear(Lane::Roadmap, Heard::NetworkGone);
        reader.phone.follow(unreached);
        let asked = reader.phone.device.follow_roadmap(reader.pasted);
        assert_eq!(reader.sees(), Seen::OnItsWay(Awaits::Network));
        reader.phone.follow(asked);
        assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));

        sharer.phone.renames_the_first_roadmap("Big roadmap");
        reader.phone.comes_to_the_front();
        assert_eq!(reader.sees(), Seen::Open("Big roadmap".to_owned()));

        sharer.shows_it(Visibility::Private);
        reader.phone.comes_to_the_front();
        assert_eq!(reader.sees(), Seen::Missing);

        sharer.shows_it(Visibility::Public);
        sharer.phone.renames_the_first_roadmap("Original roadmap");
        reader.lets_go();
        reader.follows();
        assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));
    }
}

// Somebody pastes a link, signs in to copy the roadmap, and comes back to it: with nothing of their own on the phone, and with work that joins what the account holds.
#[test]
fn a_shared_roadmap_stays_open_while_its_reader_signs_in_and_is_asked_for_as_their_account_from_then_on()
 {
    let services = Services::new();
    let sharers_folder = Folder::new("signed_in_sharer");
    let mut sharer = Sharer::new(&sharers_folder, &services);
    let link = sharer.link();
    let first_folder = Folder::new("signed_in_first");
    let mut first = WholePhone::new(&first_folder, &services);
    first.signs_in("Jane Doe");
    first.plants_roadmap("# Small roadmap\n\n- Original task\n");

    let empty_folder = Folder::new("signed_in_empty");
    let working_folder = Folder::new("signed_in_working");
    let empty = WholePhone::new(&empty_folder, &services);
    let mut working = WholePhone::new(&working_folder, &services);
    working.plants_roadmap("# Next roadmap\n\n- Next task\n");

    for (phone, has_work) in [(empty, false), (working, true)] {
        let mut reader = Reader::new(phone, &link);
        reader.follows();
        assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));
        assert_eq!(reader.speakers(), [Speaker::Nobody]);

        let signed_in = reader.phone.signs_in("Jane Doe");
        let is_asked = matches!(signed_in, Progress::Stands(Standstill::Asks(_)));
        assert_eq!(is_asked, has_work);
        if is_asked {
            let joined = reader.phone.answers(SignInChoice::Add);
            assert_eq!(joined, Progress::Stands(Standstill::Rests));
        }
        assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));

        reader.speakers();
        sharer.phone.renames_the_first_roadmap("Big roadmap");
        reader.phone.comes_to_the_front();
        let jane = Speaker::Account(AccountId::new("Jane Doe").unwrap());
        assert_eq!(reader.sees(), Seen::Open("Big roadmap".to_owned()));
        assert_eq!(reader.speakers(), [jane]);

        reader.lets_go();
        reader.phone.comes_to_the_front();
        assert_eq!(reader.sees(), Seen::Missing);
        sharer.phone.renames_the_first_roadmap("Original roadmap");
    }
}

// The turn that takes the new title in fails as it commits, and the store is opened again. Nobody closed the roadmap meanwhile.
#[test]
#[ignore = "its disk fails: a test of `reopened` runs it, in a process of its own"]
fn a_reader_whose_disk_fails_while_a_shared_roadmap_is_open() {
    let services = Services::new();
    let sharers_folder = Folder::new("failing_sharer");
    let mut sharer = Sharer::new(&sharers_folder, &services);
    let folder = Folder::new("failing_reader");
    let mut reader = Reader::new(WholePhone::new(&folder, &services), &sharer.link());
    reader.follows();
    assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));

    sharer.phone.renames_the_first_roadmap("Small roadmap");
    reader.phone.take_reports();
    fail_next_sync(&folder, "roadmap");
    reader.phone.comes_to_the_front();
    assert_eq!(reader.phone.take_reports().len(), 1);

    sharer.phone.renames_the_first_roadmap("Big roadmap");
    reader.phone.comes_to_the_front();
    assert_eq!(reader.sees(), Seen::Open("Big roadmap".to_owned()));
    assert_eq!(reader.phone.take_reports(), []);
}

#[test]
fn a_reader_is_shown_how_far_the_owner_is_and_changes_nothing_there() {
    let services = Services::new();
    let sharers_folder = Folder::new("progress_sharer");
    let mut sharer = Sharer::new(&sharers_folder, &services);
    let folder = Folder::new("progress_reader");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("Jane Doe");

    let mut reader = Reader::new(phone, &sharer.link());
    reader.follows();
    sharer.phone.marks_the_first_step();

    let shown = |progress| {
        let asked = reader.phone.device.shared_roadmap(reader.pasted, progress).0;
        let Asked::Open(open) = asked.unwrap().into_parts().0 else {
            panic!("the roadmap is not here");
        };
        open
    };
    let untold = shown(None);
    let told = shown(Some(sharer.progress()));
    assert_eq!(
        standings(untold.shown()),
        [
            ("Big task", StepState::Locked),
            ("Original roadmap", StepState::Available),
            ("Small task", StepState::Locked)
        ]
    );
    assert_eq!(
        standings(told.shown()),
        [
            ("Big task", StepState::Available),
            ("Original roadmap", StepState::Complete),
            ("Small task", StepState::Available)
        ]
    );

    let renamed = reader.phone.device.rename_roadmap(&told, "Small roadmap");
    reader.phone.follow(renamed.turn().clone());
    sharer.phone.comes_to_the_front();
    assert_eq!(
        sharer.phone.first_roadmap().shown().title(),
        "Original roadmap"
    );
    assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));
}

#[test]
fn a_roadmap_somebody_else_shows_is_in_nothing_that_is_read_of_the_readers_own() {
    let services = Services::new();
    let sharers_folder = Folder::new("not_own_sharer");
    let sharer = Sharer::new(&sharers_folder, &services);
    let folder = Folder::new("not_own_reader");
    let mut phone = WholePhone::new(&folder, &services);
    phone.signs_in("Jane Doe");
    phone.plants_roadmap("# Small roadmap\n\n- Original task\n");

    let mut reader = Reader::new(phone, &sharer.link());
    reader.follows();
    assert_eq!(reader.sees(), Seen::Open("Original roadmap".to_owned()));

    let list = reader.phone.device.roadmaps().0.unwrap().into_parts().0;
    let titles = |listed: Vec<Option<&str>>| -> Vec<String> {
        listed.into_iter().map(|title| title.unwrap().to_owned()).collect()
    };
    let listed = list.shown().listings().iter().map(|listed| listed.title());
    let found = list.shown().search("Original").into_iter().map(|listed| listed.title());
    assert_eq!(titles(listed.collect()), ["Small roadmap"]);
    assert_eq!(titles(found.collect()), [""; 0]);

    // One that opens for nobody is exported by nobody either.
    let asked = reader.phone.device.open_roadmap(reader.pasted).0.unwrap().into_parts().0;
    assert!(matches!(asked, Asked::Missing));
    let open = reader.phone.first_roadmap();
    let openable = reader.phone.device.openable_roadmaps(&open).0.unwrap();
    let openable = openable.rows().iter().map(|row| row.title());
    assert_eq!(titles(openable.collect()), ["Small roadmap"]);

    let place = DataPlace::new(folder.path(), folder.path());
    let coachs = Roadmaps::new(&place, Presence::new(false)).unwrap();
    let read = |extent| coachs.store().read(CoachReads(extent)).unwrap().into_parts().0.unwrap();
    assert_eq!(read(Extent::Whole), ["Small roadmap"]);
    assert_eq!(read(Extent::Around(reader.pasted)), [""; 0]);
}

#[test]
fn whoever_is_signed_out_is_told_that_the_app_is_too_old_only_while_they_look_at_a_roadmap() {
    let services = Services::new();
    let sharers_folder = Folder::new("refused_sharer");
    let sharer = Sharer::new(&sharers_folder, &services);
    let folder = Folder::new("refused_reader");
    let mut reader = Reader::new(WholePhone::new(&folder, &services), &sharer.link());
    assert_eq!(reader.phone.device.needs_update().0, Some(false));

    reader.phone.outgrown_by = Some(Lane::Roadmap);
    reader.follows();

    assert_eq!(reader.sees(), Seen::OnItsWay(Awaits::Update));
    assert_eq!(reader.phone.device.needs_update().0, Some(true));

    reader.lets_go();
    assert_eq!(reader.phone.device.needs_update().0, Some(false));
}

// Nobody has it open there any more, so it goes as the store is stepped for the first time: here, and on the phone that this one was copied to.
#[test]
fn what_was_open_as_the_app_was_killed_is_dropped_as_it_starts_again_and_on_a_new_phone() {
    let services = Services::new();
    let sharers_folder = Folder::new("dropped_sharer");
    let sharer = Sharer::new(&sharers_folder, &services);
    let folder = Folder::new("dropped_reader");
    let mut reader = Reader::new(WholePhone::new(&folder, &services), &sharer.link());
    reader.follows();
    let tree = reader.pasted;
    drop(reader);

    let copied = folder.copied("dropped_new_phone");
    for folder in [&folder, &copied] {
        assert_eq!(
            left_in(folder, tree),
            Seen::Open("Original roadmap".to_owned())
        );

        let mut phone = WholePhone::new(folder, &services);
        phone.comes_to_the_front();
        drop(phone);
        assert_eq!(left_in(folder, tree), Seen::Missing);
    }
}
