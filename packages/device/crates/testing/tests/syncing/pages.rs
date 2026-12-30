use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::{env, fs, process};

use device_journal::acts::PageAct;
use device_journal::edit::PageEdit;
use device_journal::room::ReadRoom;
use device_kit::errors::StoreError;
use device_kit::own_rows::NoOwnRows;
use device_kit::store::{DataPlace, ProductStore};
use device_kit::syncing::orders::Question;
use device_testing::line::Line;
use device_testing::phone::Phone;
use device_testing::service::Service;
use product_journal::day::Day;
use sync_core::id::{AccountId, ScopeRef};
use sync_core::json::Json;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::instance::presence::Presence;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device::DeviceQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{
    Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
};

// The folder of one phone's journal, which goes with the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn new(test: &str) -> Folder {
        let folder = env::temp_dir().join(format!("syncing_{test}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    // Another phone's folder, with all that Android copies of this one: the stores, as they lie on the disk, and nothing beside them.
    pub fn copied(&self, test: &str) -> Folder {
        let other = Folder::new(test);
        let stores = self.0.join("stores");
        let copied = Command::new("cp").arg("-R").arg(stores).arg(&other.0).status();
        assert!(copied.unwrap().success());
        other
    }

    pub fn open(&self) -> ProductStore {
        Folder::open_at(&self.0)
    }

    pub fn open_at(folder: &Path) -> ProductStore {
        let place = DataPlace::new(folder, folder);
        let registry =
            include_str!("../../../../../api-contract/journal/sync/journal.registry.json");
        ProductStore::new(
            &place,
            "journal",
            registry,
            Presence::new(true),
            Arc::new(NoOwnRows),
        )
        .unwrap()
    }

    pub fn phone(&self, service: &Rc<dyn Service>) -> Phone {
        Phone::new(self.open(), Line::new(service.clone()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
pub struct WritePage {
    day: String,
    is_held: bool,
    rounds: Rc<Cell<u32>>,
}

impl WritePage {
    pub fn new(day: &str, is_held: bool) -> WritePage {
        WritePage {
            day: day.to_owned(),
            is_held,
            rounds: Rc::default(),
        }
    }
}

// It answers with the round it ran in, since a call that is made again runs it again.
impl WritingFunction for WritePage {
    type Answer = u32;

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<u32>, TurnError> {
        self.rounds.set(self.rounds.get() + 1);

        let day = self.day;
        let page =
            format!(r#"[{{"op":"write","t":"page","id":"{day}","x":{{"body":"Big task"}}}}]"#);
        let page = Json::parse(page.as_bytes()).unwrap();
        let scope = Json::String("self/journal".into());
        let held = Json::parse(br#"{"hold":true}"#).unwrap();

        let registry = desk.store().registry();
        let opts = self.is_held.then_some(&held);
        let gesture = Gesture::decode(registry, Some(&scope), Some(&page), opts)?;
        Ok(Drafted::new(self.rounds.get(), Some(gesture)))
    }
}

#[derive(Clone)]
struct Days;

impl ReadingFunction for Days {
    type Answer = Vec<String>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Vec<String>, TurnError> {
        let scope = ScopeRef::new("self/journal").unwrap();
        let pages = ScopeType::new(store.registry(), scope, "page")?;
        let view = store.read(&ViewQuery::new(ScopePart::OneType(pages), ViewKind::Drawn))?;

        let days = view.records().iter().filter_map(|page| page.name().id().text());
        Ok(days.map(String::from).collect())
    }
}

#[derive(Clone)]
struct Whole;

impl ReadingFunction for Whole {
    type Answer = String;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<String, TurnError> {
        Ok(store.read(&DeviceQuery::Stored)?.canonical().into_string())
    }
}

#[derive(Clone)]
pub struct WhoseItIs;

impl ReadingFunction for WhoseItIs {
    type Answer = Option<Binding>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        store.read(&BindingQuery)
    }
}

// What a person does with a journal, and what a test reads of it.
pub trait Person {
    fn signs_in(&mut self, account: &str);

    fn writes_page(&mut self, day: &str);

    // A page the store takes no step for yet.
    fn saves_page(&self, day: &str);

    // The round in which it was written, where it was.
    fn tries_page(&self, day: &str) -> Result<u32, StoreError>;

    // A page that waits a few seconds before it goes, as an act that offers an Undo does.
    fn writes_held_page(&mut self, day: &str);

    fn is_signed_in(&self) -> bool;

    fn days(&self) -> Vec<String>;

    // All that the store holds.
    fn whole(&self) -> String;

    // What was sent, by its doors and accounts, a push with the numbers of its entries.
    fn requests(&mut self) -> Vec<String>;

    // The scopes each pull asked for, those with a cursor by a plus.
    fn pulls(&mut self) -> Vec<String>;

    // A day as the journal's own room shows it.
    fn shown_words(&self, day: Day) -> String;

    // Other words, typed over all that is shown.
    fn saves_words(&mut self, day: Day, words: &str);
}

impl Person for Phone {
    fn signs_in(&mut self, account: &str) {
        let account = AccountId::new(account).unwrap();
        let sign_in = || AskedRequest::SignIn {
            account: account.clone(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };

        self.store().change_account(sign_in).unwrap();
        self.step();
    }

    fn writes_page(&mut self, day: &str) {
        self.saves_page(day);
        self.step();
    }

    fn saves_page(&self, day: &str) {
        self.tries_page(day).unwrap();
    }

    fn tries_page(&self, day: &str) -> Result<u32, StoreError> {
        let (whose, _) = self.store().read(WhoseItIs).unwrap().into_parts();
        let plan = WritePlan::new(whose, self.moment());
        let is_held = false;
        let written = self.store().write(plan, WritePage::new(day, is_held))?;
        Ok(*written.answer())
    }

    fn writes_held_page(&mut self, day: &str) {
        let (whose, _) = self.store().read(WhoseItIs).unwrap().into_parts();
        let plan = WritePlan::new(whose, self.moment());
        let is_held = true;
        self.store().write(plan, WritePage::new(day, is_held)).unwrap();
        self.step();
    }

    fn shown_words(&self, day: Day) -> String {
        let room = self.store().read(ReadRoom).unwrap().into_parts().0.unwrap();
        room.shown().page(day).document().body().to_owned()
    }

    fn saves_words(&mut self, day: Day, words: &str) {
        let room = self.store().read(ReadRoom).unwrap().into_parts().0.unwrap();
        let shown = room.shown().page(day);
        let edit = PageEdit::new(shown.with_body(words.to_owned()).unwrap(), shown);

        let plan = WritePlan::new(room.binding().cloned(), self.moment());
        let saved = self.store().write(plan, PageAct::Save(edit)).unwrap();
        assert_eq!(*saved.answer(), Ok(()));
        self.step();
    }

    fn is_signed_in(&self) -> bool {
        let (whose, _) = self.store().read(WhoseItIs).unwrap().into_parts();
        whose.is_some_and(|binding| binding.account().is_some())
    }

    fn days(&self) -> Vec<String> {
        self.store().read(Days).unwrap().into_parts().0
    }

    fn whole(&self) -> String {
        self.store().read(Whole).unwrap().into_parts().0
    }

    fn requests(&mut self) -> Vec<String> {
        let sent = self.line().sent().iter();
        let requests = sent.filter_map(|request| {
            let account = request.speaker().account().unwrap().as_str();
            let body = match request.question() {
                Question::Hello => return Some(format!("{} {account}", request.path())),
                Question::Push(body) => body,
                Question::Pull(_) => return None,
            };

            let body = Json::parse(body.as_str().as_bytes()).unwrap();
            let entries = body.get("intents").and_then(Json::as_array).unwrap();
            let numbers = entries.iter().map(|entry| {
                let n = entry.get("n").and_then(Json::as_number).unwrap();
                n.safe_count().unwrap().to_string()
            });
            let numbers = numbers.collect::<Vec<String>>().join(",");
            Some(format!("{} {account} {numbers}", request.path()))
        });
        requests.collect()
    }

    fn pulls(&mut self) -> Vec<String> {
        let pulls = self.line().sent().iter().filter_map(|request| {
            let Question::Pull(body) = request.question() else {
                return None;
            };

            let body = Json::parse(body.as_str().as_bytes()).unwrap();
            let scopes = body.get("scopes").and_then(Json::as_array).unwrap();
            let scopes = scopes.iter().map(|asked| {
                let scope = asked.get("scope").and_then(Json::as_str).unwrap();
                match asked.get("cursor").and_then(Json::as_str) {
                    Some(_) => format!("{scope}+"),
                    None => scope.to_owned(),
                }
            });
            let scopes = scopes.collect::<Vec<String>>().join(",");
            Some(format!(
                "{} {scopes}",
                request.speaker().account().unwrap().as_str()
            ))
        });
        pulls.collect()
    }
}
