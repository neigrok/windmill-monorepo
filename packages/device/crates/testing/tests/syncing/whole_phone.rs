use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::path::Path;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use device_account::account_call::AccountCall;
use device_account::account_desk::{FirstHello, Standstill};
use device_account::person::Person;
use device_app::account::Progress;
use device_app::device::{Device, DeviceStart};
use device_app::gym::TypedRoutine;
use device_app::journal::TypedPage;
use device_app::report::Report;
use device_app::turn::{End, Lane, Turn};
use device_gym::coach::records::chat::Chat;
use device_gym::gym::Gym;
use device_gym::history::past::PastWorkout;
use device_gym::picture::GymPicture;
use device_gym::routines::LastTrained;
use device_gym::workout::sets::{NewSet, SetValues};
use device_journal::journal::Journal;
use device_kit::acts::Held;
use device_kit::service_call::{CallMethod, ServiceAnswer};
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::{AskId, Heard, Order, Request, Socket, SocketId, Speaker};
use device_roadmap::acts::mark_step::StepMark;
use device_roadmap::open::{Asked, OpenRoadmap};
use device_roadmap::read_plan::ReadPlan;
use device_roadmap::roadmaps::Roadmaps;
use device_testing::service::{self, Service};
use product_gym::ids::MovementId;
use product_gym::plan::{PlanEntry, Targets};
use product_journal::day::Day;
use product_roadmap::ids::FolderId;
use product_roadmap::reads::graph::StepState;
use sync_core::id::AccountId;
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::clock::ClockReading;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::instance::presence::Presence;
use sync_replica::sender::server_answer::ServerAnswer;
use sync_replica_sqlite::asked::AskedRequest;

use crate::kept_readings::KeptReadings;
use crate::pages::Folder;

// The accounts' own service, as far as the deletion of an account asks it.
#[derive(Default)]
pub struct Accounts {
    closed: RefCell<BTreeSet<String>>,
    // The accounts whose last session has ended. A sign-in opens another, and brings a closed account back.
    ended: RefCell<BTreeSet<String>>,
    // Those whose thirty days are over. It says no more of one than of an account it never had.
    erased: RefCell<BTreeSet<String>>,
    // What it was asked, by its doors.
    pub asked: RefCell<Vec<&'static str>>,
}

impl Accounts {
    // What it answers to a call with the session that the phone has of the account, or with none.
    pub fn answer(
        &self,
        account: &AccountId,
        call: &AccountCall,
        has_session: bool,
    ) -> (u16, Vec<u8>) {
        let account = account.as_str();
        let is_ended = !has_session || self.ended.borrow().contains(account);
        let is_erased = self.erased.borrow().contains(account);
        let is_closing = self.closed.borrow().contains(account) && !is_erased;
        let closed = br#"{"closesMs":1802592000000,"closingOn":"2027-02-14T08:00:00Z"}"#;

        let call = call.request();
        let is_deletion = call.method() == CallMethod::Delete;
        self.asked.borrow_mut().push(if is_deletion { "delete" } else { "read" });
        // The session that closed the account ended with it, so a closing one is answered alike to whoever asks.
        if is_ended && !(is_deletion && is_closing) {
            return (401, br#"{"error":"unauthenticated"}"#.to_vec());
        }
        if !is_deletion {
            let me = r#"{"signInMethods":[{"kind":"email","email":"john@example.com"}]}"#;
            return (200, me.into());
        }

        let named = format!(r#"{{"account":"{account}"}}"#);
        assert_eq!(call.body(), Some(named.as_str()));
        self.closed.borrow_mut().insert(account.to_owned());
        self.ended.borrow_mut().insert(account.to_owned());
        (200, closed.to_vec())
    }

    pub fn is_closed(&self, account: &str) -> bool {
        self.closed.borrow().contains(account)
    }

    pub fn erases_what_it_closed(&self) {
        self.erased.borrow_mut().extend(self.closed.borrow().iter().cloned());
    }

    // The account signed out elsewhere, or everywhere.
    pub fn ends_session(&self, account: &str) {
        self.ended.borrow_mut().insert(account.to_owned());
    }

    pub fn lets_in(&self, account: &str) {
        self.closed.borrow_mut().remove(account);
        self.ended.borrow_mut().remove(account);
    }
}

// How far a call to the accounts' service comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Answers,
    Unreached,
    AnswerLost,
}

// The services one account's phones speak with.
pub struct Services {
    pub accounts: Accounts,
    journal: Rc<dyn Service>,
    gym: Rc<dyn Service>,
    roadmap: Rc<dyn Service>,
    // How much later it is with them than on the phones, whose clocks no test turns.
    ahead: Cell<Duration>,
}

impl Services {
    pub fn new() -> Services {
        Services {
            accounts: Accounts::default(),
            journal: Rc::from(service::journal()),
            gym: Rc::from(service::gym()),
            roadmap: Rc::from(service::roadmap()),
            ahead: Cell::default(),
        }
    }

    // Time that goes by for a phone which is not there yet: its clock is wrong by that much.
    pub fn go_on(&self, time: Duration) {
        self.ahead.set(self.ahead.get() + time);
    }

    fn now(&self, phone: &ClockReading) -> u64 {
        phone.wall() + u64::try_from(self.ahead.get().as_millis()).unwrap()
    }

    pub fn behind(&self, lane: Lane) -> &Rc<dyn Service> {
        match lane {
            Lane::Journal => &self.journal,
            Lane::Gym => &self.gym,
            Lane::Roadmap => &self.roadmap,
        }
    }

    // How many records of each type a service holds.
    pub fn counts(&self, lane: Lane) -> Vec<String> {
        let mut counts = BTreeMap::<String, usize>::new();
        for record in self.behind(lane).records() {
            let names = record.split(['"', '[']).next().unwrap();
            let type_name = names.split_whitespace().last().unwrap();
            *counts.entry(type_name.to_owned()).or_default() += 1;
        }
        counts.iter().map(|(name, count)| format!("{name} {count}")).collect()
    }

    // How many records all of them hold.
    fn held(&self) -> usize {
        let lanes = [Lane::Journal, Lane::Gym, Lane::Roadmap];
        lanes.iter().map(|lane| self.behind(*lane).records().len()).sum()
    }
}

// A whole device with whoever carries its orders out, over the phone's own clock.
pub struct WholePhone<'s> {
    pub device: Device,
    services: &'s Services,
    // The one no request reaches.
    pub down: Option<Lane>,
    // The one that takes what it is sent and answers late.
    pub slow: Option<Lane>,
    // The requests that somebody waits for.
    pub out: Vec<(Lane, AskId)>,
    // As whom each service was asked, in that order.
    pub speakers: Vec<(Lane, Speaker)>,
    late_answers: Vec<(Lane, Heard)>,
    // The accounts whose credential the phone keeps.
    pub credentials: Vec<AccountId>,
    // The lanes that wait for less than the look around, so for another try.
    pub waiting: Vec<Lane>,
    // The products whose showings outside the app it took down, in that order.
    pub cleared: Vec<String>,
    // Whether the services take the credential of the account.
    pub is_let_in: bool,
    // How far the next calls to the accounts' service come.
    pub reach: Reach,
    // The service that takes only a newer app.
    pub outgrown_by: Option<Lane>,
    // What a person saw of the roadmaps and of tonight's page as the stores took their steps, each picture once.
    pub seen: Vec<String>,
    // A look may write, and its turn is followed like any other: only a test about what is seen asks for it.
    is_watched: bool,
    // Its sockets by the numbers the services gave them, where the services tell it of changes as they are made.
    sockets: Option<BTreeMap<(&'static str, u64), u64>>,
    // What it goes on showing of the roadmaps, to be compared after every turn with what stands.
    pub kept: Option<KeptReadings>,
    reports: Vec<Report>,
}

// Whatever a test did not ask for went well.
impl Drop for WholePhone<'_> {
    fn drop(&mut self) {
        if !thread::panicking() {
            assert_eq!(self.reports, []);
        }
    }
}

impl<'s> WholePhone<'s> {
    // One whose stores hold their account already, and have asked nothing for it yet.
    pub fn signed_in(folder: &Folder, services: &'s Services) -> WholePhone<'s> {
        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        WholePhone::sign_in(Journal::new(&place, presence).unwrap().store());
        WholePhone::sign_in(Gym::new(&place, presence).unwrap().store());
        WholePhone::sign_in(Roadmaps::new(&place, presence).unwrap().store());

        WholePhone::new(folder, services)
    }

    pub fn new(folder: &Folder, services: &'s Services) -> WholePhone<'s> {
        let place = DataPlace::new(folder.path(), folder.path());
        let presence = Presence::new(true);
        let tables = Path::new("/usr/share/zoneinfo");
        let start = DeviceStart::new(presence, "first boot", "1.0.0", tables);
        WholePhone {
            device: Device::new(&place, &start),
            services,
            down: None,
            slow: None,
            out: vec![],
            speakers: vec![],
            late_answers: vec![],
            credentials: vec![],
            waiting: vec![],
            cleared: vec![],
            is_let_in: true,
            reach: Reach::Answers,
            outgrown_by: None,
            seen: vec![],
            is_watched: false,
            sockets: None,
            kept: None,
            reports: vec![],
        }
    }

    pub fn watched(mut self) -> WholePhone<'s> {
        self.is_watched = true;
        self
    }

    pub fn listening(mut self) -> WholePhone<'s> {
        self.sockets = Some(BTreeMap::new());
        self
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

    // Whoever has the account, as their own pages show them.
    pub fn person(account: AccountId) -> Person {
        let name = account.as_str().to_owned();
        let email = format!("{}@example.com", name.to_lowercase().replace(' ', "."));

        Person::new(account, &name, &email)
    }

    // Signs in, and does all of it that asks nothing of the person.
    pub fn signs_in(&mut self, account: &str) -> Progress {
        let account = AccountId::new(account).unwrap();
        self.services.accounts.lets_in(account.as_str());
        self.credentials.retain(|kept| *kept != account);
        self.credentials.push(account.clone());

        let person = WholePhone::person(account);
        let begun = self.device.begin_sign_in(person, &self.credentials);
        self.settle(begun)
    }

    pub fn resumes(&mut self) -> Progress {
        let resumed = self.device.resume_account(&self.credentials);
        self.settle(resumed)
    }

    pub fn answers(&mut self, choice: SignInChoice) -> Progress {
        let answered = self.device.answer_join_question(choice, &self.credentials);
        self.settle(answered)
    }

    pub fn turns_away(&mut self, account: &str) -> Progress {
        let account = AccountId::new(account).unwrap();
        let cancelled = self.device.cancel_sign_in(account, &self.credentials);
        self.settle(cancelled)
    }

    // Asks to leave, and waits for the services as long as a phone does.
    pub fn leaves(&mut self, account: &str) -> Progress {
        let account = AccountId::new(account).unwrap();
        let begun = self.device.begin_sign_out(account, &self.credentials);
        self.settle(begun)
    }

    pub fn answers_to_leave(&mut self, answer: SignOutAnswer) -> Progress {
        let answered = self.device.answer_sign_out(answer, &self.credentials);
        self.settle(answered)
    }

    // Deletes the account, and does all of it that asks nothing of the person.
    pub fn deletes(&mut self, account: &str) -> Progress {
        let account = AccountId::new(account).unwrap();
        let begun = self.device.begin_closing(account, &self.credentials);
        self.settle(begun)
    }

    fn settle(&mut self, (mut progress, mut turn): (Progress, Turn)) -> Progress {
        let mut has_waited = false;
        let mut taken = 0;
        loop {
            taken += 1;
            assert!(taken < 100, "it stands still for the same again and again");
            self.follow(turn);
            (progress, turn) = match progress {
                // A sign-in that no credential is left for ends there.
                Progress::Stands(Standstill::Greets(hellos))
                    if !self.credentials.contains(hellos[0].account()) =>
                {
                    let account = hellos[0].account().clone();
                    self.device.cancel_sign_in(account, &self.credentials)
                }
                Progress::Stands(Standstill::Greets(hellos)) => {
                    let account = hellos[0].account().clone();
                    let answers: Vec<_> = hellos.iter().map(|hello| self.greet(hello)).collect();
                    self.device.hear_first_hellos(&account, &answers, &self.credentials)
                }
                Progress::Stands(Standstill::Forgets(account)) => {
                    self.credentials.retain(|kept| *kept != account);
                    self.device.go_on_with_account(&self.credentials)
                }
                // Whatever a service here answers was heard above, so what is left waits for one that does not.
                Progress::Stands(Standstill::Sends) if has_waited => {
                    self.device.stop_sending(&self.credentials)
                }
                Progress::Stands(Standstill::Sends) => {
                    has_waited = true;
                    self.device.go_on_with_account(&self.credentials)
                }
                Progress::Stands(Standstill::Clears(product)) => {
                    self.cleared.push(product.as_str().to_owned());
                    self.device.clear_showings(Lane::serving(&product), &self.credentials)
                }
                Progress::Stands(Standstill::Calls { account, call }) => {
                    let has_session = self.credentials.contains(&account);
                    let answer = (self.reach != Reach::Unreached)
                        .then(|| self.services.accounts.answer(&account, &call, has_session));
                    let answer = answer.filter(|_| self.reach == Reach::Answers);
                    let answer = answer.as_ref().map(|(status, body)| (*status, body.as_slice()));
                    let (progress, turn, _) =
                        self.device.hear_closing(ServiceAnswer::new(answer), &self.credentials);
                    (progress, turn)
                }
                Progress::Stands(
                    Standstill::Rests
                    | Standstill::Asks(_)
                    | Standstill::AsksToLeave(_)
                    | Standstill::Waits(_)
                    | Standstill::Taken(_)
                    | Standstill::NotClosed(_),
                )
                | Progress::Shut(_)
                | Progress::Failed => return progress,
            };
        }
    }

    fn greet(&self, hello: &FirstHello) -> (Lane, Option<ServerAnswer>) {
        let lane = Lane::serving(hello.product());
        if self.down == Some(lane) {
            return (lane, None);
        }

        let sent_at = self.device.moment();
        let (status, body) =
            self.services.behind(lane).answer(&hello.request(), self.services.now(&sent_at));
        let answer = ServerAnswer::new(status, &body, sent_at, self.device.moment());
        (lane, Some(answer))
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
    pub fn follow(&mut self, turn: Turn) {
        let mut turns = VecDeque::from([turn]);
        let mut followed = 0;
        while let Some(turn) = turns.pop_front() {
            followed += 1;
            // Small answers bring all that the services hold in many turns, though never in more than one for each record. The records are counted only past the first thousand turns, since that asks every service.
            assert!(
                followed < 1_000 || followed < 1_000 + self.services.held(),
                "it never comes to rest"
            );
            self.reports.extend_from_slice(turn.reports());
            if let Some(kept) = &mut self.kept {
                let read = kept.compare(&self.device);
                if read != Turn::default() {
                    turns.push_back(read);
                }
            }
            for ordered in turn.orders() {
                let lane = ordered.lane();
                self.waiting.retain(|waiting| *waiting != lane);
                match ordered.order() {
                    Order::Send(request) => turns.push_back(self.send(lane, request)),
                    // One that waits longer has only its socket to look at.
                    Order::WakeAfter(after) if *after < Duration::from_secs(50) => {
                        self.waiting.push(lane);
                    }
                    Order::GiveUp(ask) => self.out.retain(|out| *out != (lane, *ask)),
                    Order::OpenLive(socket) => turns.extend(self.connect(lane, socket)),
                    Order::SendLive { socket, text } => turns.extend(self.say(lane, *socket, text)),
                    Order::WakeAfter(_) | Order::Rest | Order::CloseLive(_) => {}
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

    fn send(&mut self, lane: Lane, request: &Request) -> Turn {
        self.speakers.push((lane, request.speaker().clone()));
        if self.down == Some(lane) {
            return self.device.hear(lane, Heard::NoAnswer(request.ask()));
        }

        let sent_at = self.device.moment();
        let (status, body) = if !self.is_let_in {
            (401, br#"{"error":"unauthenticated"}"#.to_vec())
        } else if self.outgrown_by == Some(lane) {
            (426, br#"{"error":"upgrade-required"}"#.to_vec())
        } else {
            self.services.behind(lane).answer(request, self.services.now(&sent_at))
        };
        let came_at = self.device.moment();
        let (heard, turn) =
            self.device.receive(lane, request.ask(), status, body, sent_at, came_at);
        assert_eq!(turn, Turn::default());
        if self.slow == Some(lane) {
            self.out.push((lane, request.ask()));
            self.late_answers.push((lane, heard));
            return Turn::default();
        }
        self.device.hear(lane, heard)
    }

    // One that does not listen is told nothing: each of its stores waits for word of its own.
    fn connect(&mut self, lane: Lane, socket: &Socket) -> Option<Turn> {
        let sockets = self.sockets.as_mut()?;
        let service = self.services.behind(lane).live().unwrap();

        let server_now = self.services.now(&self.device.moment());
        let number = service.open(socket, server_now).unwrap();
        sockets.insert((lane.product(), socket.id().number()), number);
        Some(self.device.hear(lane, Heard::LiveOpened(socket.id())))
    }

    fn say(&mut self, lane: Lane, socket: SocketId, text: &str) -> Vec<Turn> {
        let sockets = self.sockets.as_ref().unwrap();
        let number = sockets[&(lane.product(), socket.number())];
        let service = self.services.behind(lane).live().unwrap();

        service.hear(number, text);
        let said = service.says(number).unwrap().into_iter();
        let said = said.map(|text| Heard::LiveMessage {
            socket,
            bytes: text.into_bytes(),
        });
        said.map(|heard| self.device.hear(lane, heard)).collect()
    }

    fn look(&mut self) -> Turn {
        let (roadmaps, turn) = self.device.roadmaps();
        let roadmaps = roadmaps.unwrap().into_parts().0;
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
    pub fn still_missing(&self) -> (Option<Awaits>, bool, bool) {
        let roadmaps = self.device.roadmaps().0.unwrap().into_parts().0;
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
        let roadmaps = self.device.roadmaps().0.unwrap().into_parts().0;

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

    pub fn late_answers_come(&mut self) {
        for (lane, heard) in mem::take(&mut self.late_answers) {
            let turn = self.device.hear(lane, heard);
            self.follow(turn);
        }
    }

    pub fn writes_page(&mut self, day: &str) {
        self.writes_over(day, "", "Big task");
    }

    pub fn writes_over(&mut self, day: &str, typed_over: &str, words: &str) {
        let room = self.device.journal_room().0.unwrap();
        let typed = TypedPage::new(Day::new(day).unwrap(), words, typed_over);
        let answer = self.device.save_page(&room, typed);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // Words to Coach that are typed and not sent.
    pub fn types_question(&mut self, words: &str) {
        let field = self.device.gym_question(Chat::New).0.unwrap();
        let answer = self.device.keep_gym_question(&field, words.to_owned(), None);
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

    // The first of the program.
    pub fn renames_routine(&mut self, name: &str) {
        let gym = self.gym();
        let routine = &gym.shown().program().routines().all()[0];
        let lines = routine.entries().to_vec();
        let typed = TypedRoutine::new(routine.id().clone(), name.to_owned(), lines);
        let answer = self.device.save_routine(&gym, typed.edited());
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // It is sent once its person leaves the app, who could undo it until then.
    pub fn deletes_routine(&mut self, name: &str) {
        let gym = self.gym();
        let routines = gym.shown().program().routines().all();
        let routine = routines.iter().find(|held| held.name().as_str() == name).unwrap();
        let answer = self.device.delete_routine(&gym, routine.id().clone());
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());

        let left = self.device.hear(Lane::Gym, Heard::Behind);
        self.follow(left);
    }

    // Without a line it is no routine.
    pub fn is_refused_a_routine(&mut self, gym: &Held<GymPicture>) {
        let id = self.device.mint_routine_id(gym).0.unwrap();
        let typed = TypedRoutine::new(id, "Empty day".to_owned(), vec![]);
        let answer = self.device.save_routine(gym, typed);
        assert!(matches!(answer.end(), End::Refused(_)));
        self.follow(answer.turn().clone());
    }

    // The routines as their list shows them, and whether each was ever trained.
    pub fn listed_routines(&self) -> Vec<(String, LastTrained)> {
        let gym = self.gym();
        let listed = gym.shown().listed_routines().into_iter();
        listed
            .map(|listed| {
                let name = listed.routine().name().as_str().to_owned();
                (name, listed.last_trained())
            })
            .collect()
    }

    pub fn starts_workout(&mut self, routine: &str) {
        let gym = self.gym();
        let routines = gym.shown().program().routines().all();
        let routine = routines.iter().find(|held| held.name().as_str() == routine).unwrap();
        let answer = self.device.start_workout(&gym, Some(routine.id().clone()));
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // The set that waits in the open workout, as the rack offers it.
    pub fn logs_set(&mut self) {
        let gym = self.gym();
        let open = gym.shown().workout().unwrap().unwrap();
        let set = NewSet::new(open.movements()[0].next_set());
        let answer = self.device.log_set(&gym, open.id().clone(), Ok(set));
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // One repetition more in the first set of the open workout.
    pub fn corrects_set(&mut self) {
        let gym = self.gym();
        let open = gym.shown().workout().unwrap().unwrap();
        let noted = &open.movements()[0].sets()[0];
        let reps = i64::from(noted.set().reps().count()) + 1;
        let left = SetValues::new(noted.set().load(), reps, noted.note());
        let id = noted.set().id().clone();
        let answer = self.device.correct_set(&gym, open.id().clone(), id, noted.into(), left);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // The first set of the open workout goes.
    pub fn deletes_set(&mut self) {
        let gym = self.gym();
        let open = gym.shown().workout().unwrap().unwrap();
        let id = open.movements()[0].sets()[0].set().id().clone();
        let answer = self.device.delete_set(&gym, open.id().clone(), id);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    // Whether each workout that is over is told to be on this phone alone, the newest first.
    pub fn unsent_workouts(&mut self) -> Vec<bool> {
        let gym = self.gym();
        let (history, turn) = self.device.history(&gym, "Europe/Berlin");
        self.follow(turn);

        history.unwrap().workouts().iter().map(PastWorkout::is_unsent).collect()
    }

    pub fn finishes_workout(&mut self) {
        let gym = self.gym();
        let workout = gym.shown().workout().unwrap().unwrap().id().clone();
        let answer = self.device.finish_workout(&gym, workout);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    pub fn plants_roadmap(&mut self, plan: &str) {
        self.plants_roadmap_in(None, plan);
    }

    pub fn plants_roadmap_in(&mut self, folder: Option<FolderId>, plan: &str) {
        let list = self.device.roadmaps().0.unwrap().into_parts().0;
        let End::Done(id) = self.device.mint_roadmap_id(&list).end().clone() else {
            panic!("no id was minted");
        };
        let answer = self.device.create_roadmap(&list, id, &ReadPlan::new(plan), "", folder);
        assert!(matches!(answer.end(), End::Done(_)));
        self.follow(answer.turn().clone());

        // Its steps are written before the next reading, which nobody asked to write anything.
        let read = self.device.roadmaps().1;
        self.follow(read);
    }

    // The first of the list, as a person opens it.
    pub fn first_roadmap(&self) -> Held<OpenRoadmap> {
        let tree = self.device.roadmaps().0.unwrap().into_parts().0.shown().listings()[0].tree();
        let asked = self.device.open_roadmap(tree).0.unwrap();
        let Asked::Open(open) = asked.into_parts().0 else {
            panic!("the roadmap is not read");
        };
        *open
    }

    pub fn renames_the_first_roadmap(&mut self, name: &str) {
        let open = self.first_roadmap();
        let answer = self.device.rename_roadmap(&open, name);
        assert_eq!(answer.end(), &End::Done(()));
        self.follow(answer.turn().clone());
    }

    pub fn marks_the_first_step(&mut self) {
        let open = self.first_roadmap();
        let mut rows = open.shown().rows().iter();
        let up_next = rows.find(|row| row.takes_mark() && row.state() == StepState::Available);
        let complete = StepMark::Complete {
            out_of_order: false,
        };
        let answer = self.device.mark_step(&open, up_next.unwrap().step().clone(), complete);
        assert!(matches!(answer.end(), End::Done(_)));
        self.follow(answer.turn().clone());
    }
}
