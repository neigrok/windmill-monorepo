use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use device_app::device::{Device, DeviceStart};
use device_app::gym::TypedRoutine;
use device_app::journal::TypedPage;
use device_app::report::Report;
use device_app::turn::{End, Lane, Turn};
use device_gym::gym::Gym;
use device_gym::picture::GymPicture;
use device_journal::journal::Journal;
use device_kit::acts::Held;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::{Heard, Order, Request};
use device_roadmap::acts::mark_step::StepMark;
use device_roadmap::open::Asked;
use device_roadmap::read_plan::ReadPlan;
use device_roadmap::roadmaps::Roadmaps;
use device_testing::service::{self, Service};
use product_gym::ids::MovementId;
use product_gym::plan::{PlanEntry, Targets};
use product_journal::day::Day;
use sync_core::id::AccountId;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;

use crate::pages::Folder;

// The three services one account's phones speak with.
pub struct Services {
    journal: Rc<dyn Service>,
    gym: Rc<dyn Service>,
    roadmap: Rc<dyn Service>,
}

impl Services {
    pub fn new() -> Services {
        Services {
            journal: Rc::from(service::journal()),
            gym: Rc::from(service::gym()),
            roadmap: Rc::from(service::roadmap()),
        }
    }

    fn behind(&self, lane: Lane) -> &Rc<dyn Service> {
        match lane {
            Lane::Journal => &self.journal,
            Lane::Gym => &self.gym,
            Lane::Roadmap => &self.roadmap,
        }
    }

    // How many records of each type a service holds.
    fn counts(&self, lane: Lane) -> Vec<String> {
        let mut counts = BTreeMap::<String, usize>::new();
        for record in self.behind(lane).records() {
            let names = record.split(['"', '[']).next().unwrap();
            let type_name = names.split_whitespace().last().unwrap();
            *counts.entry(type_name.to_owned()).or_default() += 1;
        }
        counts.iter().map(|(name, count)| format!("{name} {count}")).collect()
    }
}

// A whole device with whoever carries its orders out, over the phone's own clock.
pub struct WholePhone<'s> {
    device: Device,
    services: &'s Services,
    // The one no request reaches.
    down: Option<Lane>,
    // The lanes that wait for less than the look around, so for another try.
    waiting: Vec<Lane>,
    // What a person saw of the roadmaps and of tonight's page as the stores took their steps, each picture once.
    seen: Vec<String>,
    // A look may write, and its turn is followed like any other: only a test about what is seen asks for it.
    is_watched: bool,
    reports: Vec<Report>,
}

impl<'s> WholePhone<'s> {
    pub fn new(folder: &Folder, services: &'s Services) -> WholePhone<'s> {
        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        WholePhone::sign_in(Journal::new(&place, presence).unwrap().store());
        WholePhone::sign_in(Gym::new(&place, presence).unwrap().store());
        WholePhone::sign_in(Roadmaps::new(&place, presence).unwrap().store());

        WholePhone::signed_out(folder, services)
    }

    fn signed_out(folder: &Folder, services: &'s Services) -> WholePhone<'s> {
        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        let tables = Path::new("/usr/share/zoneinfo");
        let start = DeviceStart::new(presence, "first boot", "1.0.0", tables);
        WholePhone {
            device: Device::new(&place, &start),
            services,
            down: None,
            waiting: vec![],
            seen: vec![],
            is_watched: false,
            reports: vec![],
        }
    }

    fn watched(self) -> WholePhone<'s> {
        WholePhone {
            is_watched: true,
            ..self
        }
    }

    // As a person will do it, over all three stores at once.
    fn sign_in(store: &ProductStore) {
        let sign_in = || AskedRequest::SignIn {
            account: AccountId::new("John Doe").unwrap(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };
        store.change_account(sign_in).unwrap();
    }

    pub fn comes_to_the_front(&mut self) {
        for lane in [Lane::Journal, Lane::Gym, Lane::Roadmap] {
            let turn = self.device.hear(lane, Heard::InFront);
            self.follow(turn);
        }
    }

    // Each room is looked at, and what that brings is done.
    pub fn looks_around(&mut self) {
        let journal = self.device.journal_room().1;
        self.follow(journal);
        let gym = self.device.gym_picture().1;
        self.follow(gym);
        let roadmap = self.device.roadmaps().1;
        self.follow(roadmap);
    }

    // What went wrong, as we hear of it.
    pub fn take_reports(&mut self) -> Vec<Report> {
        mem::take(&mut self.reports)
    }

    // Does what a turn orders, and what that brings, until nothing is left to do at once.
    fn follow(&mut self, turn: Turn) {
        let mut turns = VecDeque::from([turn]);
        let mut followed = 0;
        while let Some(turn) = turns.pop_front() {
            followed += 1;
            assert!(followed < 1_000, "it never comes to rest");
            self.reports.extend_from_slice(turn.reports());
            for ordered in turn.orders() {
                let lane = ordered.lane();
                self.waiting.retain(|waiting| *waiting != lane);
                match ordered.order() {
                    Order::Send(request) => turns.push_back(self.send(lane, request)),
                    // One that waits longer has only its socket to look at.
                    Order::WakeAfter(after) if *after < Duration::from_secs(50) => {
                        self.waiting.push(lane);
                    }
                    Order::WakeAfter(_)
                    | Order::GiveUp(_)
                    | Order::Rest
                    // Nobody opens its sockets: each store waits for word of its own.
                    | Order::OpenLive(_)
                    | Order::SendLive { .. }
                    | Order::CloseLive(_) => {}
                }
            }
            for lane in turn.more() {
                turns.push_back(self.device.step(*lane));
                if self.is_watched {
                    turns.push_back(self.look());
                }
            }
        }
    }

    fn send(&self, lane: Lane, request: &Request) -> Turn {
        if self.down == Some(lane) {
            return self.device.hear(lane, Heard::NoAnswer(request.ask()));
        }

        let sent_at = self.device.moment();
        let (status, body) = self.services.behind(lane).answer(request, sent_at.wall());
        let came_at = self.device.moment();
        let (heard, turn) =
            self.device.receive(lane, request.ask(), status, body, sent_at, came_at);
        assert_eq!(turn, Turn::default());
        self.device.hear(lane, heard)
    }

    fn look(&mut self) -> Turn {
        let (roadmaps, turn) = self.device.roadmaps();
        let roadmaps = roadmaps.unwrap();
        let listings = roadmaps.shown().listings().iter();
        let listed: Vec<String> = listings
            .map(|listed| match listed.counts() {
                Some(counts) => format!("{} of {} done", counts.done(), counts.total()),
                None if listed.is_on_its_way() => String::from("on its way"),
                None => String::from("no counts"),
            })
            .collect();

        let journal = self.device.journal_room().0.unwrap();
        let tonight = journal.shown().tonight(Day::new("2026-02-01").unwrap());
        let first_open = format!("first open {}", tonight.is_first_open());
        let seen = listed.into_iter().chain([first_open]).collect::<Vec<_>>().join(", ");
        if self.seen.last() != Some(&seen) {
            self.seen.push(seen);
        }
        turn
    }

    // What the rest of the list of roadmaps waits for, and whether the gym and its log are all here.
    fn still_missing(&self) -> (Option<Awaits>, bool, bool) {
        let roadmaps = self.device.roadmaps().0.unwrap();
        let gym = self.device.gym_picture().0.unwrap();
        let history = self.device.history(&gym, "Europe/Berlin").0.unwrap();

        (
            roadmaps.shown().awaits(),
            gym.shown().is_whole(),
            history.is_whole(),
        )
    }

    pub fn gym(&self) -> Held<GymPicture> {
        self.device.gym_picture().0.unwrap()
    }

    // What a person sees in each of the three rooms.
    pub fn shown(&self) -> [Vec<String>; 3] {
        let journal = self.device.journal_room().0.unwrap();
        let gym = self.device.gym_picture().0.unwrap();
        let roadmaps = self.device.roadmaps().0.unwrap();

        let pages = journal.shown().earlier(Day::new("2026-02-01").unwrap());
        let days = pages.window(0, pages.count()).iter().map(|page| page.day().text());
        let routines = gym.shown().program().routines().all().iter();
        // Each phone placed its own first, so nothing but their ids orders the two.
        let names: BTreeSet<String> =
            routines.map(|routine| routine.name().as_str().to_owned()).collect();
        let listings = roadmaps.shown().listings().iter();
        let titles = listings.map(|listed| listed.title().unwrap().to_owned());
        [
            days.collect(),
            names.into_iter().collect(),
            titles.collect(),
        ]
    }

    pub fn writes_page(&mut self, day: &str) {
        let room = self.device.journal_room().0.unwrap();
        let typed = TypedPage::new(Day::new(day).unwrap(), "Big task", "");
        let answer = self.device.save_page(&room, typed);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    pub fn makes_routine(&mut self, name: &str) {
        let gym = self.device.gym_picture().0.unwrap();
        let id = self.device.mint_routine_id(&gym).0.unwrap();
        let squat = MovementId::new("back-squat").unwrap();
        let line = PlanEntry::new(squat, Targets::default());
        let typed = TypedRoutine::new(id, name.to_owned(), vec![line]);
        let answer = self.device.save_routine(&gym, typed);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // Routines put in an order by whoever looked at the gym before one of them came.
    pub fn is_refused_an_order(&mut self, gym: &Held<GymPicture>) {
        let unknown = self.device.mint_routine_id(gym).0.unwrap();
        let answer = self.device.reorder_routines(gym, vec![unknown]);
        assert!(matches!(answer.end(), End::Refused(_)));
        self.follow(answer.turn().clone());
    }

    pub fn plants_roadmap(&mut self, plan: &str) {
        let list = self.device.roadmaps().0.unwrap();
        let End::Done(id) = self.device.mint_roadmap_id(&list).end().clone() else {
            panic!("no id was minted");
        };
        let answer = self.device.create_roadmap(&list, id, &ReadPlan::new(plan), "");
        assert!(matches!(answer.end(), End::Done(_)));
        self.follow(answer.turn().clone());

        // Its steps are written before the next reading, which nobody asked to write anything.
        let read = self.device.roadmaps().1;
        self.follow(read);
    }

    fn marks_the_first_step(&mut self) {
        let tree = self.device.roadmaps().0.unwrap().shown().listings()[0].tree();
        let Some(Asked::Open(open)) = self.device.open_roadmap(tree).0 else {
            panic!("the roadmap is not read");
        };
        let row = open.shown().rows().iter().find(|row| row.takes_mark()).unwrap();
        let complete = StepMark::Complete {
            out_of_order: false,
        };
        let answer = self.device.mark_step(&open, row.step().clone(), complete);
        assert!(matches!(answer.end(), End::Done(_)));
        self.follow(answer.turn().clone());
    }
}

#[test]
fn two_phones_send_all_three_products_and_a_service_that_is_down_holds_up_no_other() {
    let services = Services::new();
    let first_folder = Folder::new("first_phone");
    let second_folder = Folder::new("second_phone");
    let mut first = WholePhone::new(&first_folder, &services);
    let mut second = WholePhone::new(&second_folder, &services);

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
    let mut first = WholePhone::new(&first_folder, &services).watched();
    first.comes_to_the_front();
    let steps: Vec<String> = (1..=tasks).map(|step| format!("- Small task {step}")).collect();
    first.plants_roadmap(&format!("# Big roadmap\n\n{}\n", steps.join("\n")));
    first.marks_the_first_step();
    let counted = format!("1 of {} done, first open true", tasks + 1);
    assert_eq!(first.seen.last().unwrap(), &counted);

    let mut second = WholePhone::new(&second_folder, &services).watched();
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
    let alone = WholePhone::signed_out(&alone, &services);
    assert_eq!(alone.still_missing(), (None, true, true));

    let folder = Folder::new("empty_signed_in");
    let mut phone = WholePhone::new(&folder, &services);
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
