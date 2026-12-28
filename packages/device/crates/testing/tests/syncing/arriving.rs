use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use device_ai::ids::CallId;
use device_coach::asked::ChatDraft;
use device_gym::coach::ability::GymAbility;
use device_gym::coach::records::act::{CoachAct, Decision};
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::open_turn::OpenTurn;
use device_gym::coach::records::record_refusal::RecordRefusal;
use device_gym::coach::records::run_call::{AskedCall, RanCall, RunCall};
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::{Heard, Question, Request};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use product_gym::addresses::AppOrigin;
use product_gym::ids::MessageId;
use product_gym::time::EpochMillis;
use sync_core::id::{AccountId, RecordId};
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::function::{WritePlan, WritingDesk};

use crate::pages::{Folder, Person};

// So many conversations and movements, as another phone of the account made them.
struct Filled(usize);

impl CoachAct for Filled {
    type Made = ();

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let text = |text: &str| Json::String(text.into());
        let made = (0..self.0).fold(Draft::new(), |draft, number| {
            let id = RecordId::named(&format!("big-record-{number}"));
            let thread = RecordWrite::create("thread", id.clone());
            let movement = RecordWrite::create("exercise", id)
                .with_value("name", text(&format!("Big movement {number}")))
                .with_value("pattern", text("squat"))
                .with_value("equipment", text("barbell"))
                .with_value("stepKg", Json::parse(b"2.5").unwrap());

            draft.with(thread.with_value("title", text("Big talk"))).with(movement)
        });

        Ok(Decision::new((), made))
    }
}

// The gym's service, which can be made to answer a pull that everything has to be read anew.
struct ReadAnew {
    service: Box<dyn Service>,
    is_due: Cell<bool>,
}

impl ReadAnew {
    fn new() -> ReadAnew {
        ReadAnew {
            service: service::gym(),
            is_due: Cell::new(false),
        }
    }
}

impl Service for ReadAnew {
    fn answer(&self, request: &Request, server_now: u64) -> (u16, Vec<u8>) {
        let is_pull = matches!(request.question(), Question::Pull(_));
        if !is_pull || !self.is_due.take() {
            return self.service.answer(request, server_now);
        }

        let account = request.account().as_str();
        let reset = format!(
            r#"{{"serverTime":{server_now},"epoch":"ep-1","as":"{account}","pages":[{{"scope":"self/gym","kind":"reset"}}]}}"#
        );
        (200, reset.into_bytes())
    }

    fn records(&self) -> Vec<String> {
        self.service.records()
    }
}

// Coach's room over the files that a phone keeps in step with the service.
struct CoachRoom(PathBuf);

impl CoachRoom {
    fn new(folder: &Path) -> CoachRoom {
        CoachRoom(folder.to_owned())
    }

    fn place(&self) -> DataPlace {
        DataPlace::new(&self.0, &self.0)
    }

    fn gym(&self) -> Gym {
        Gym::new(&self.place(), Presence::new(true)).unwrap()
    }

    fn phone(&self, service: &Rc<dyn Service>) -> Phone {
        let registry = include_str!("../../../../../api-contract/gym/sync/gym.registry.json");
        let store = ProductStore::new(&self.place(), "gym", registry, Presence::new(true));

        Phone::new(store.unwrap(), Line::new(service.clone()))
    }

    fn sign_in(&self) {
        let sign_in = || AskedRequest::SignIn {
            account: AccountId::new("John Doe").unwrap(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };

        self.gym().store().change_account(sign_in).unwrap();
    }

    fn act<A: CoachAct>(&self, act: A) -> A::Made
    where
        A::Made: Clone,
    {
        let gym = self.gym();
        let at = ClockReading::new(1_800_000_000_000, 0, "first boot");
        let binding = gym.notes().unwrap().into_parts().0.unwrap().binding().cloned();

        match gym.coach_act(WritePlan::new(binding, at), act).unwrap().outcome() {
            Outcome::Done(made) => made,
            Outcome::Refused(never) => match never {},
            Outcome::NotTaken(_) | Outcome::Unreadable(_) => panic!("it was not made"),
        }
    }

    fn asks(&self, text: &str) {
        let typed = ChatDraft::new(text.to_owned(), None);

        self.act(KeepChatDraft::new(Chat::New, typed, None));
    }

    // How many of the account's movements a call of the turn is told of.
    fn movements(&self, answer: &MessageId) -> usize {
        let gym = self.gym();
        let app = AppOrigin::new("https://example.test");
        let asked = AskedCall::new(
            CallId::new(&"A".repeat(22)).unwrap(),
            "call-1".to_owned(),
            GymAbility::ListExercises,
            Json::parse(b"{}").unwrap(),
        );

        match self.act(RunCall::new(answer.clone(), asked, gym.seeds(), &app)).unwrap() {
            RanCall::Answered(words) => words.as_str().matches("Big movement").count(),
            RanCall::Refused(outcome) => panic!("{}", outcome.name()),
        }
    }

    // How many conversations are here, and whether these are all of them.
    fn conversations(&self) -> (usize, bool) {
        let read = self.gym().conversations(EpochMillis::new(0)).unwrap();
        let list = read.into_parts().0.unwrap();

        (list.shown().count(), list.shown().is_whole())
    }
}

// The account's gym, of a hundred conversations and a hundred movements.
fn fill(service: &Rc<dyn Service>, test: &str) {
    let folder = Folder::new(test);
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    room.act(Filled(100));

    let mut phone = room.phone(service);
    phone.step();
    phone.run(10_000);
    assert_eq!(service.records().len(), 200);
}

#[test]
fn a_question_waits_until_the_last_of_a_long_gym_has_come() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    fill(&service, "gym_elsewhere");
    let folder = Folder::new("gym_arriving");
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    room.asks("Big task?");
    assert_eq!(room.conversations(), (0, false));

    let mut phone = room.phone(&service);
    phone.step();
    while phone.pulls().is_empty() {
        phone.receive_next();
        phone.step();
    }
    phone.receive_next();
    while room.conversations().0 == 0 {
        assert!(phone.step_once());
    }
    let (count, is_whole) = room.conversations();
    assert!(count < 100 && !is_whole, "{count} came at once");
    let refused = room.act(OpenTurn::new(Chat::New));
    assert_eq!(refused.err(), Some(RecordRefusal::LogArriving));

    phone.step();
    phone.run(10_000);
    assert_eq!(room.conversations(), (100, true));
    let opened = room.act(OpenTurn::new(Chat::New)).unwrap();
    assert_eq!(opened.asked().text(), "Big task?");
}

#[test]
fn a_call_reads_the_whole_gym_while_a_pull_that_begins_anew_is_halfway() {
    let anew = Rc::new(ReadAnew::new());
    let service: Rc<dyn Service> = anew.clone();
    fill(&service, "gym_elsewhere_anew");
    let folder = Folder::new("gym_read_anew");
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    room.asks("Big task?");
    let mut phone = room.phone(&service);
    phone.step();
    phone.run(10_000);

    let opened = room.act(OpenTurn::new(Chat::New)).unwrap();
    phone.step();
    phone.run(10_000);
    assert_eq!(phone.pulls().last().unwrap(), "John Doe self/gym+");

    anew.is_due.set(true);
    phone.hear(Heard::NetworkBack);
    while phone.pulls().last().unwrap() != "John Doe self/gym" {
        phone.receive_next();
        phone.step();
    }
    phone.receive_next();
    assert!(phone.step_once(), "all of it came at once");
    assert_eq!(room.movements(opened.ids().answer()), 100);
    assert_eq!(room.conversations(), (101, true));

    phone.step();
    phone.run(10_000);
    assert_eq!(room.movements(opened.ids().answer()), 100);
    assert_eq!(room.conversations(), (101, true));
}
