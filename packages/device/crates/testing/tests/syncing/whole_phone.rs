use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::path::Path;
use std::rc::Rc;

use device_account::account_desk::{FirstHello, Standstill};
use device_app::account::Progress;
use device_app::device::{Device, DeviceStart};
use device_app::gym::TypedRoutine;
use device_app::journal::TypedPage;
use device_app::turn::{End, Lane, Turn};
use device_gym::coach::records::chat::Chat;
use device_kit::store::DataPlace;
use device_kit::syncing::orders::{AskId, Heard, Order, Request};
use device_roadmap::read_plan::ReadPlan;
use device_testing::service::{self, Service};
use product_gym::ids::MovementId;
use product_gym::plan::{PlanEntry, Targets};
use product_journal::day::Day;
use sync_core::id::{AccountId, ProductName};
use sync_replica::account_change::change::SignOutAnswer;
use sync_replica::decisions::lifecycle::sign_in::SignInChoice;
use sync_replica::instance::presence::Presence;
use sync_replica::sender::server_answer::ServerAnswer;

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
    late_answers: Vec<(Lane, AskId, ServerAnswer)>,
    // The accounts whose credential the phone keeps.
    pub credentials: Vec<AccountId>,
    // The lanes that wait for their timer.
    pub waiting: Vec<Lane>,
    // The products whose showings outside the app it took down, in that order.
    pub cleared: Vec<String>,
    // Whether the services take the credential of the account.
    pub is_let_in: bool,
}

impl<'s> WholePhone<'s> {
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
            late_answers: vec![],
            credentials: vec![],
            waiting: vec![],
            cleared: vec![],
            is_let_in: true,
        }
    }

    // Signs in, and does all of it that asks nothing of the person.
    pub fn signs_in(&mut self, account: &str) -> Progress {
        let account = AccountId::new(account).unwrap();
        self.credentials.push(account.clone());

        let begun = self.device.begin_sign_in(account, &self.credentials);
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

    fn settle(&mut self, (mut progress, mut turn): (Progress, Turn)) -> Progress {
        let mut has_waited = false;
        let mut taken = 0;
        loop {
            taken += 1;
            assert!(taken < 100, "it stands still for the same again and again");
            self.follow(turn);
            (progress, turn) = match progress {
                Progress::Stands(Standstill::Greets(hellos)) => {
                    let account = hellos[0].request().account().clone();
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
                    self.device.clear_showings(product, &self.credentials)
                }
                Progress::Stands(
                    Standstill::Rests
                    | Standstill::Asks(_)
                    | Standstill::AsksToLeave(_)
                    | Standstill::Waits(_)
                    | Standstill::Taken(_),
                )
                | Progress::Shut(_)
                | Progress::Failed => return progress,
            };
        }
    }

    fn greet(&self, hello: &FirstHello) -> (ProductName, Option<ServerAnswer>) {
        let lanes = [Lane::Journal, Lane::Gym, Lane::Roadmap];
        let lane = lanes.into_iter().find(|lane| lane.product() == hello.product().as_str());
        let lane = lane.unwrap();
        if self.down == Some(lane) {
            return (hello.product().clone(), None);
        }

        let sent_at = self.device.moment();
        let (status, body) = self.services.behind(lane).answer(hello.request(), sent_at.wall());
        let answer = ServerAnswer::new(status, &body, sent_at, self.device.moment());
        (hello.product().clone(), Some(answer))
    }

    pub fn comes_to_the_front(&mut self) {
        for lane in [Lane::Journal, Lane::Gym, Lane::Roadmap] {
            let turn = self.device.hear(lane, || Heard::InFront);
            self.follow(turn);
        }
    }

    // Does what a turn orders, and what that brings, until nothing is left to do at once.
    fn follow(&mut self, turn: Turn) {
        let mut turns = VecDeque::from([turn]);
        let mut followed = 0;
        while let Some(turn) = turns.pop_front() {
            followed += 1;
            assert!(followed < 1_000, "it never comes to rest");
            assert_eq!(turn.reports(), []);
            for ordered in turn.orders() {
                let lane = ordered.lane();
                self.waiting.retain(|waiting| *waiting != lane);
                match ordered.order() {
                    Order::Send(request) => turns.push_back(self.send(lane, request)),
                    Order::WakeAfter(_) => self.waiting.push(lane),
                    Order::GiveUp(ask) => self.out.retain(|out| *out != (lane, *ask)),
                    Order::Rest => {}
                }
            }
            for lane in turn.more() {
                turns.push_back(self.device.step(*lane));
            }
        }
    }

    fn send(&mut self, lane: Lane, request: &Request) -> Turn {
        if self.down == Some(lane) {
            return self.device.hear(lane, || Heard::NoAnswer(request.ask()));
        }

        let sent_at = self.device.moment();
        let (status, body) = match self.is_let_in {
            true => self.services.behind(lane).answer(request, sent_at.wall()),
            false => (401, br#"{"error":"unauthenticated"}"#.to_vec()),
        };
        let answer = ServerAnswer::new(status, &body, sent_at, self.device.moment());
        let ask = request.ask();
        if self.slow == Some(lane) {
            self.out.push((lane, ask));
            self.late_answers.push((lane, ask, answer));
            return Turn::default();
        }
        self.device.hear(lane, || Heard::Answered { ask, answer })
    }

    pub fn late_answers_come(&mut self) {
        for (lane, ask, answer) in mem::take(&mut self.late_answers) {
            let turn = self.device.hear(lane, || Heard::Answered { ask, answer });
            self.follow(turn);
        }
    }

    pub fn writes_page(&mut self, day: &str) {
        let room = self.device.journal_room().0.unwrap();
        let typed = TypedPage::new(Day::new(day).unwrap(), "Big task", "");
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
}
