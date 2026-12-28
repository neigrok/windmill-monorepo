use std::path::{Path, PathBuf};
use std::rc::Rc;

use device_coach::asked::ChatDraft;
use device_gym::coach::records::act::{CoachAct, Decision};
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::open_turn::OpenTurn;
use device_gym::coach::records::record_refusal::RecordRefusal;
use device_gym::errors::ReadError;
use device_gym::gym::Gym;
use device_kit::acts::Outcome;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::store::{DataPlace, ProductStore};
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::{self, Service};
use product_gym::time::EpochMillis;
use sync_core::id::{AccountId, RecordId};
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::function::{WritePlan, WritingDesk};

use crate::pages::{Folder, Person};

// Conversations as another phone of the account began them.
struct Begun(usize);

impl CoachAct for Begun {
    type Made = ();

    fn decide(self, _: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ReadError> {
        let threads = (0..self.0).map(|number| {
            let thread =
                RecordWrite::create("thread", RecordId::named(&format!("big-talk-{number}")));
            thread.with_value("title", Json::String("Big talk".into()))
        });

        Ok(Decision::new((), threads.fold(Draft::new(), Draft::with)))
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

    // How many conversations are here, and whether these are all of them.
    fn conversations(&self) -> (usize, bool) {
        let read = self.gym().conversations(EpochMillis::new(0)).unwrap();
        let list = read.into_parts().0.unwrap();

        (list.shown().count(), list.shown().is_whole())
    }
}

#[test]
fn a_question_waits_until_the_last_of_a_long_gym_has_come() {
    let service: Rc<dyn Service> = Rc::from(service::gym());
    let elsewhere = Folder::new("gym_elsewhere");
    let elsewhere = CoachRoom::new(elsewhere.path());
    elsewhere.sign_in();
    elsewhere.act(Begun(100));
    let mut other = elsewhere.phone(&service);
    other.step();
    other.run(10_000);
    assert_eq!(service.records().len(), 100);

    let folder = Folder::new("gym_arriving");
    let room = CoachRoom::new(folder.path());
    room.sign_in();
    let typed = ChatDraft::new("Big task?".to_owned(), None);
    room.act(KeepChatDraft::new(Chat::New, typed, None));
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
