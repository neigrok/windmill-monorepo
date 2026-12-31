use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use device_ai::ids::CallId;
use device_coach::asked::ChatDraft;
use device_coach::changes::Changes;
use device_gym::coach::ability::GymAbility;
use device_gym::coach::records::act::{CoachAct, Decision};
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::open_turn::OpenTurn;
use device_gym::coach::records::record_refusal::RecordRefusal;
use device_gym::coach::records::run_call::{AskedCall, RanCall, RunCall};
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_gym::own_rows::GymRows;
use device_gym::proposals::board::ProposalCard;
use device_kit::acts::Outcome;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::{Heard, Question, Request};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, LiveService, Service};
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

// Records as another phone of the account made them.
#[derive(Clone)]
struct Filled(Draft);

impl CoachAct for Filled {
    type Made = ();

    const CHANGES: Changes = Changes::Product;

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        Ok(Decision::new((), self.0))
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

        let account = request.speaker().account().unwrap().as_str();
        let reset = format!(
            r#"{{"serverTime":{server_now},"epoch":"ep-1","as":"{account}","pages":[{{"scope":"self/gym","kind":"reset"}}]}}"#
        );
        (200, reset.into_bytes())
    }

    fn live(&self) -> Option<&dyn LiveService> {
        self.service.live()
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
        let store = ProductStore::new(
            &self.place(),
            "gym",
            registry,
            Presence::new(true),
            Arc::new(GymRows),
        );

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

    // How many days with a weight a call of the turn is told of.
    fn weigh_ins(&self, answer: &MessageId) -> usize {
        let gym = self.gym();
        let app = AppOrigin::new("https://example.test");
        let asked = AskedCall::new(
            CallId::new(&"A".repeat(22)).unwrap(),
            "call-1".to_owned(),
            GymAbility::ListBodyweight,
            Json::parse(br#"{"from":null,"to":null}"#).unwrap(),
        );

        match self.act(RunCall::new(answer.clone(), asked, gym.seeds(), &app)).unwrap() {
            RanCall::Answered(words) => words.as_str().matches("dateLocal").count(),
            RanCall::Refused(outcome) => panic!("{}", outcome.name()),
            RanCall::AsksService(link) => panic!("{link:?}"),
        }
    }

    // When each proposal was made, as its card says it.
    fn proposed_at(&self) -> Vec<Option<EpochMillis>> {
        let read = self.gym().proposals(EpochMillis::new(0)).unwrap();
        let board = read.into_parts().0.unwrap();

        board.shown().all().iter().map(ProposalCard::made_at).collect()
    }

    // How many conversations are here, and whether these are all of them.
    fn conversations(&self) -> (usize, bool) {
        let read = self.gym().conversations(EpochMillis::new(0)).unwrap();
        let list = read.into_parts().0.unwrap();

        (list.shown().count(), list.shown().is_whole())
    }
}

// The account's gym as another phone left it, of more records than one step takes.
fn fill(service: &Rc<dyn Service>, test: &str, records: Vec<RecordWrite>) {
    let count = records.len();
    let folder = Folder::new(test);
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    room.act(Filled(records.into_iter().fold(Draft::new(), Draft::with)));

    let mut phone = room.phone(service);
    phone.step();
    phone.run(10_000);
    assert_eq!(service.records().len(), count);
}

#[test]
fn an_empty_gym_tells_once_that_all_of_it_is_here() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    let folder = Folder::new("gym_empty");
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    let mut phone = room.phone(&service);
    assert_eq!(room.conversations(), (0, false));

    phone.step();
    phone.run(10_000);
    assert_eq!((phone.pulls().len(), phone.changes()), (1, 1));
    assert_eq!(room.conversations(), (0, true));

    phone.hear(Heard::Behind);
    phone.hear(Heard::InFront);
    phone.run(10_000);
    assert_eq!((phone.pulls().len(), phone.changes()), (2, 1));
}

#[test]
fn a_question_waits_until_the_last_of_a_long_gym_has_come() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    let talks = (0..100).map(|number| {
        let talk = RecordWrite::create("thread", RecordId::named(&format!("big-talk-{number}")));
        talk.with_value("title", Json::String("Big talk".into()))
    });
    fill(&service, "gym_elsewhere", talks.collect());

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
        if !phone.step_once() {
            phone.receive_next();
        }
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
    let days = (0..100).map(|number| {
        let day = format!("2025-{:02}-{:02}", number / 28 + 1, number % 28 + 1);
        RecordWrite::put("weighin", RecordId::named(&day), true)
            .with_value("kg", Json::parse(b"80").unwrap())
            .with_value("recordedAt", Json::parse(b"1000").unwrap())
    });
    fill(&service, "gym_elsewhere_anew", days.collect());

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

    // One pull is told to begin anew, and the next one does.
    let asked = phone.pulls().len();
    anew.is_due.set(true);
    phone.hear(Heard::NetworkBack);
    while phone.pulls().len() < asked + 2 {
        phone.receive_next();
        phone.step();
    }
    assert_eq!(
        phone.pulls()[asked..],
        ["John Doe self/gym+", "John Doe self/gym"]
    );
    phone.receive_next();
    assert!(phone.step_once(), "all of it came at once");
    assert_eq!(room.weigh_ins(opened.ids().answer()), 100);
    assert_eq!(room.conversations(), (1, true));

    phone.step();
    phone.run(10_000);
    assert_eq!(room.weigh_ins(opened.ids().answer()), 100);
    assert_eq!(room.conversations(), (1, true));
}

#[test]
fn a_proposal_says_when_it_was_made_once_the_account_has_taken_it() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    let json = |text: &str| Json::parse(text.as_bytes()).unwrap();
    let routine_id = RecordId::named("big-routine");
    let routine = RecordWrite::create("routine", routine_id.clone())
        .with_value("name", json(r#""Big day""#))
        .with_value("entries", json(r#"[{"exerciseId":"back-squat"}]"#));
    let removal = RecordWrite::create("proposal", RecordId::named("big-proposal"))
        .with_value("routineId", json(r#""big-routine""#))
        .with_value("intent", json(r#""remove""#))
        .with_value("proposedName", json(r#""Big day""#))
        .with_value("summary", json(r#""Fewer days""#))
        .with_value(
            "changes",
            json(r#"[{"kind":"removed","exerciseId":"back-squat","before":{}}]"#),
        )
        .with_value("door", json(r#""ask""#))
        .with_value("connection", json(r#""""#))
        .with_value("agent", json(r#""""#));

    let folder = Folder::new("gym_proposed");
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    room.act(Filled(Draft::new().with(routine)));
    let guarded = Draft::new().guarding("routine", &routine_id, &["entries", "name"]);
    room.act(Filled(guarded.with(removal)));
    assert_eq!(room.proposed_at(), [None]);

    // The phone was away for an hour, and the proposal goes after its routine.
    let mut phone = room.phone(&service);
    phone.freeze(3_600_000);
    phone.step();
    phone.run(10_000);
    assert_eq!(
        room.proposed_at(),
        [Some(EpochMillis::new(1_800_003_600_100))]
    );
}
