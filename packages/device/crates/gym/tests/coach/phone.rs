use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, fs, process, vec};

use device_ai::consent::AiConsent;
use device_ai::ids::{CallId, CallIds};
use device_ai::service::{AnswerEnd, Ask, Said, ServiceEvent, ServiceHeard, Stop};
use device_ai::words::{WordedJson, Words};
use device_coach::asked::ChatDraft;
use device_coach::call::{AbilityCall, AbilityResult};
use device_coach::product::{ProductFailure, Ran};
use device_coach::profile::Profile;
use device_coach::told::SeatKind;
use device_coach::turn::{Connection, Heard, Next, Turn, TurnPorts};
use device_gym::acts::GymAct;
use device_gym::coach::gym_turn::{GymTurn, TurnSubject};
use device_gym::coach::profile::GymCoach;
use device_gym::coach::records::act::CoachAct;
use device_gym::coach::records::chat::Chat;
use device_gym::coach::records::coach_message::CoachMessage;
use device_gym::coach::records::coach_reading::CoachReading;
use device_gym::coach::records::keep_chat_draft::KeepChatDraft;
use device_gym::coach::records::turn_mark::TurnMark;
use device_gym::coach::turn_store::TurnStore;
use device_gym::errors::{ReadError, Unreadable};
use device_gym::gym::Gym;
use device_gym::notes::NoteSave;
use device_gym::records::{GymScope, GymView, StoredRecord};
use device_gym::routine_save::RoutineSave;
use device_kit::acts::Outcome;
use device_kit::clock::Clock;
use device_kit::draft::Draft;
use device_kit::picture_row::PictureFiles;
use device_kit::store::DataPlace;
use product_gym::addresses::AppOrigin;
use product_gym::coach::{Created, Role, Thread};
use product_gym::ids::{MovementId, NoteId, RoutineId, WorkoutId};
use product_gym::note::Note;
use product_gym::plan::{PlanEntry, SetTarget, Targets};
use product_gym::proposal::RoutineProposal;
use product_gym::routine::Routine;
use product_gym::values::{HeldLoad, Name, TargetReps};
use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::instance::presence::Presence;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::binding::BindingQuery;
use sync_replica_sqlite::asked::AskedRequest;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{
    Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
};

pub fn parsed(text: &str) -> Json {
    Json::parse(text.as_bytes()).unwrap()
}

pub fn call_id(letter: &str) -> CallId {
    CallId::new(&letter.repeat(22)).unwrap()
}

pub fn call(id: &str, name: &str, input: &str) -> AbilityCall {
    let message =
        format!(r#"{{"parts":[{{"toolCall":{{"id":"{id}","name":"{name}","input":{input}}}}}]}}"#);

    AbilityCall::parsed(&WordedJson::new(parsed(&message))).unwrap().remove(0)
}

pub fn words(text: &str) -> Words {
    Words::new(text.to_owned())
}

pub fn told(ran: Result<Ran, ProductFailure>) -> String {
    match ran.unwrap() {
        Ran::Answered(AbilityResult::Done(words)) => words.as_str().to_owned(),
        Ran::Answered(AbilityResult::Refused(refusal)) => format!("refused: {}", refusal.code()),
        Ran::Elsewhere => "elsewhere".to_owned(),
    }
}

// What the model reads of the calls it made in its first answer: a whole turn, whose service answers a second time with nothing.
pub fn read_by_model(turn: &mut GymTurn, profile: Profile, calls: &str) -> Vec<String> {
    let answers = |stop: Stop, message: &str| {
        let end = AnswerEnd::new(stop, WordedJson::new(parsed(message)));
        ServiceHeard::Event(ServiceEvent::new(1, Said::Ended(end)))
    };
    let asked = format!(r#"{{"role":"assistant","parts":[{calls}]}}"#);
    let mut machine = Turn::new(Arc::new(profile), SeatKind::Bound, ports(), 0);

    loop {
        let heard = match machine.next(0) {
            Next::Step(_) => {
                machine.step(turn, 0);
                continue;
            }
            Next::Ask { number, ask, .. } => {
                let heard = match ask {
                    Ask::Pass { .. } => ServiceHeard::PassReady,
                    Ask::Picture(_) => ServiceHeard::PictureKept,
                    Ask::Answer { .. } => unreachable!("every answer came whole"),
                    Ask::Words(leaving) if leaving.call() == &call_id("A") => {
                        answers(Stop::ToolCalls, &asked)
                    }
                    Ask::Words(leaving) => {
                        let body = parsed(leaving.body().as_str());
                        let messages = body.get("messages").and_then(Json::as_array).unwrap();
                        let results = messages.last().and_then(|said| said.get("results"));
                        let results = results.and_then(Json::as_array).unwrap().iter();
                        let read = results.map(|result| result.get("content").unwrap());
                        return read.map(|read| read.as_str().unwrap().to_owned()).collect();
                    }
                };
                Heard::Service { number, heard }
            }
            Next::Wait { .. } | Next::Elsewhere | Next::Over(_) => {
                unreachable!("nothing holds this turn up")
            }
        };
        machine.hear(heard, 0);
    }
}

// A folder of one test's, which goes with it.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let folder = env::temp_dir().join(format!("gym_coach_{name}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn copy(&self, name: &str) -> Folder {
        let copy = Folder::new(name);
        for file in fs::read_dir(&self.0).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), copy.0.join(file.file_name())).unwrap();
        }
        copy
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// What a person does while a turn runs.
pub type Meddling = Box<dyn FnOnce() + Send>;

// A clock that a test winds, and at one of whose readings, each of them before a write, a person does something.
#[derive(Clone)]
pub struct WoundClock {
    at: Arc<AtomicU64>,
    readings: Arc<AtomicU64>,
    meddling: Arc<Mutex<BTreeMap<u64, Meddling>>>,
}

impl WoundClock {
    pub fn new(at: u64) -> WoundClock {
        WoundClock {
            at: Arc::new(AtomicU64::new(at)),
            readings: Arc::new(AtomicU64::new(0)),
            meddling: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    pub fn wind(&self, ms: u64) {
        self.at.fetch_add(ms, Ordering::SeqCst);
    }

    // At so many readings from now.
    pub fn meddle(&self, after: u64, meddling: Meddling) {
        let reading = self.readings.load(Ordering::SeqCst) + after;
        self.meddling.lock().unwrap().insert(reading, meddling);
    }
}

impl Clock for WoundClock {
    fn now(&self) -> ClockReading {
        let reading = self.readings.fetch_add(1, Ordering::SeqCst);
        let meddling = self.meddling.lock().unwrap().remove(&reading);
        if let Some(meddling) = meddling {
            meddling();
        }

        ClockReading::new(self.at.load(Ordering::SeqCst), 1000, "first boot")
    }
}

struct Always;

impl AiConsent for Always {
    fn is_turned_on(&self) -> bool {
        true
    }
}

impl Connection for Always {
    fn is_connected(&self) -> bool {
        true
    }
}

struct ListedCallIds(vec::IntoIter<CallId>);

impl CallIds for ListedCallIds {
    fn mint(&mut self) -> Option<CallId> {
        self.0.next()
    }
}

pub fn ports() -> TurnPorts {
    let calls = ["A", "B", "C"].map(call_id).to_vec();
    TurnPorts::new(
        Arc::new(Always),
        Arc::new(Always),
        Box::new(ListedCallIds(calls.into_iter())),
    )
}

// Gym over a real store in a folder, with one routine.
#[derive(Clone)]
pub struct Phone {
    pub gym: Arc<Gym>,
    pub coach: Arc<GymCoach>,
}

impl Phone {
    pub const ROUTINE: &'static str = "original-routine";
    pub const PICTURE: &'static str = "picture-of-the-big-task";

    pub fn new(folder: &Path) -> Phone {
        let place = DataPlace::new(folder, folder);

        Phone {
            gym: Arc::new(Gym::new(&place, Presence::new(true)).unwrap()),
            coach: Arc::new(GymCoach::new().unwrap()),
        }
    }

    pub fn binding(&self) -> Option<Binding> {
        self.gym.store().read(AskBinding).unwrap().into_parts().0
    }

    // Nothing of the account's has come yet.
    pub fn sign_in(&self) {
        let sign_in = || AskedRequest::SignIn {
            account: AccountId::new("John Doe").unwrap(),
            holds_records: Default::default(),
            answers: Default::default(),
            asks: false,
        };

        self.gym.store().change_account(sign_in).unwrap();
    }

    pub fn plan(&self, at: u64) -> WritePlan {
        WritePlan::new(self.binding(), ClockReading::new(at, 1000, "first boot"))
    }

    pub fn act<A: CoachAct>(&self, at: u64, act: A) -> A::Made
    where
        A::Made: Clone,
    {
        match self.gym.coach_act(self.plan(at), act).unwrap().outcome() {
            Outcome::Done(made) => made,
            Outcome::Refused(never) => match never {},
            Outcome::NotTaken(_) => panic!("not taken"),
            Outcome::Unreadable(unreadable) => panic!("{unreadable:?}"),
        }
    }

    // What the person does with their own hand.
    pub fn person(&self, at: u64, act: GymAct) {
        let outcome = self.gym.act(self.plan(at), act).unwrap().outcome();

        assert_eq!(outcome, Outcome::Done(()));
    }

    pub fn write(&self, at: u64, changes: &str) {
        let write = WriteChanges(parsed(changes));
        let written = self.gym.store().write(self.plan(at), write).unwrap();

        assert!(written.decided().is_some());
    }

    pub fn write_row(&self, at: u64, key: &str, row: &str) {
        let write = WriteRow {
            key: key.to_owned(),
            row: parsed(row),
        };
        let written = self.gym.store().write(self.plan(at), write).unwrap();

        assert!(written.decided().is_some());
    }

    pub fn make(&self) {
        let target = SetTarget::new(
            Some(TargetReps::new(5).unwrap()),
            Some(HeldLoad::new(80.0).unwrap()),
        );
        let squat = MovementId::new("back-squat").unwrap();
        let line = PlanEntry::new(squat, Targets::new(Some(vec![target]), None));
        let id = RoutineId::new(Phone::ROUTINE).unwrap();
        let routine = Routine::new(id, Name::new("Original routine"), vec![line]);

        self.person(
            1000,
            GymAct::SaveRoutine(RoutineSave::new(None, routine, vec![])),
        );
    }

    // A note of the person's own, under an id that something else may want.
    pub fn note(&self, at: u64, id: &str) {
        let save = NoteSave::create(NoteId::new(id).unwrap(), "My own note", "My own words");

        self.person(at, GymAct::SaveNote(save));
    }

    // A question that waits to be sent, with a picture beside it.
    pub fn ask(&self, words: &str) {
        let original = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let model = vec![255, 216, 255, 224, 0, 16];
        let picture = PictureFiles::new("image/jpeg", original, model);
        let draft = ChatDraft::new(words.to_owned(), Some(Phone::PICTURE.to_owned()));

        self.act(2000, KeepChatDraft::new(Chat::New, draft, Some(picture)));
    }

    pub fn turn(&self, clock: Box<dyn Clock>, subject: TurnSubject) -> GymTurn {
        self.turn_of(self.binding(), clock, subject)
    }

    pub fn turn_of(
        &self,
        binding: Option<Binding>,
        clock: Box<dyn Clock>,
        subject: TurnSubject,
    ) -> GymTurn {
        GymTurn::new(
            TurnStore::new(self.gym.clone(), clock, binding),
            self.coach.clone(),
            AppOrigin::new("https://example.test"),
            SeatKind::Bound,
            subject,
        )
    }

    // The id that a write of a message's gives what it makes, by its place among them.
    pub fn seeded(&self, type_name: &str, message: &str, ordinal: u64) -> String {
        let seeded = SeededId {
            type_name: type_name.to_owned(),
            message: message.to_owned(),
            ordinal,
        };

        self.gym.store().read(seeded).unwrap().into_parts().0
    }

    pub fn row(&self, key: &str) -> Option<String> {
        self.gym.store().read(ReadRow(key.to_owned())).unwrap().into_parts().0.unwrap()
    }

    pub fn held(&self) -> HeldPhone {
        self.gym.store().read(ReadHeld).unwrap().into_parts().0.unwrap()
    }
}

// All that a test asks about of the one gym and its Coach.
pub struct HeldPhone {
    pub draft: Option<ChatDraft>,
    pub threads: Vec<Thread>,
    pub messages: Vec<CoachMessage>,
    pub marks: usize,
    pub pictures: Vec<String>,
    pub notes: Vec<Note>,
    pub routines: Vec<Routine>,
    pub workouts: Vec<WorkoutId>,
    pub proposals: Vec<RoutineProposal>,
}

impl HeldPhone {
    pub fn note(&self, id: &str) -> Option<&Note> {
        self.notes.iter().find(|note| note.id().as_str() == id)
    }

    pub fn answer(&self) -> Option<&CoachMessage> {
        self.messages.iter().find(|message| message.is_answer())
    }

    // Everything there is that the person did not make: its kind and its id, in one order.
    pub fn made(&self) -> Vec<String> {
        let notes = self.notes.iter().filter(|note| note.title().as_str() != "My own note");
        let notes = notes.map(|note| format!("note {}", note.id().as_str()));
        let routines = self.routines.iter().filter(|it| it.id().as_str() != Phone::ROUTINE);
        let routines = routines.map(|routine| format!("routine {}", routine.id().as_str()));
        let proposals = self.proposals.iter();
        let proposals = proposals.map(|it| format!("proposal {}", it.id().as_str()));

        let mut made: Vec<String> = notes.chain(routines).chain(proposals).collect();
        made.sort();
        made
    }

    // The same as the calls of the answer tell of it.
    pub fn told_made(&self) -> Vec<String> {
        let calls = self.answer().and_then(CoachMessage::calls);
        let calls = calls.iter().flat_map(|calls| calls.all());

        HeldPhone::listed(calls.flat_map(|call| call.created()))
    }

    // And as the receipt under it does, once the turn is over.
    pub fn receipt(&self) -> Option<Vec<String>> {
        let receipt = self.answer()?.message().receipt()?.entered().unwrap();

        Some(HeldPhone::listed(receipt.results().iter()))
    }

    fn listed<'c>(created: impl Iterator<Item = &'c Created>) -> Vec<String> {
        let made = created.map(|made| format!("{} {}", made.kind().name(), made.id()));

        let mut made: Vec<String> = made.collect();
        made.sort();
        made
    }

    // Each call of the answer by its name and how it ended.
    pub fn calls(&self) -> Vec<String> {
        let calls = self.answer().and_then(CoachMessage::calls);
        let calls = calls.iter().flat_map(|calls| calls.all());

        calls.map(|call| format!("{}: {}", call.name(), call.outcome().name())).collect()
    }

    // In how many places the person finds what they asked, its picture with it.
    pub fn questions(&self, words: &str) -> usize {
        assert_eq!(self.pictures, [Phone::PICTURE]);

        let is_asked =
            |draft: &ChatDraft| draft.text() == words && draft.picture() == Some(Phone::PICTURE);
        let is_sent = |held: &&CoachMessage| {
            held.message().role() == Role::Lifter
                && held.message().text() == words
                && held.pictures().iter().any(|picture| picture.id() == Phone::PICTURE)
        };
        usize::from(self.draft.as_ref().is_some_and(is_asked))
            + self.messages.iter().filter(is_sent).count()
    }

    // How the turn stands, in one line.
    pub fn told(&self) -> String {
        match (&self.draft, self.answer()) {
            (Some(_), None) => "draft".to_owned(),
            (None, Some(answer)) => {
                let answer = answer.message();
                format!("{} \"{}\"", answer.state().name(), answer.text())
            }
            (draft, answer) => format!(
                "a draft: {}, an answer: {}",
                draft.is_some(),
                answer.is_some()
            ),
        }
    }
}

#[derive(Clone)]
struct ReadHeld;

impl ReadingFunction for ReadHeld {
    type Answer = Result<HeldPhone, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let held = GymView::drawn(store).and_then(|drawn| {
            let mut reading = CoachReading::new(store)?;
            let marks = [TurnMark::TURN, TurnMark::ROUND].map(|key| reading.row(key));

            Ok(HeldPhone {
                draft: reading.chat_row(&Chat::New)?.typed().cloned(),
                threads: drawn.records(GymScope::THREAD, StoredRecord::thread)?,
                messages: drawn.records(GymScope::MESSAGE, StoredRecord::message)?,
                marks: marks.into_iter().filter(|mark| mark != &Ok(None)).count(),
                pictures: reading.kept_pictures()?,
                notes: drawn.records(GymScope::NOTE, StoredRecord::note)?,
                routines: drawn.records(GymScope::ROUTINE, StoredRecord::routine)?,
                workouts: drawn
                    .records(GymScope::WORKOUT, |id, _| Ok(WorkoutId::new(id).unwrap()))?,
                proposals: drawn
                    .records(GymScope::ROUTINE_PROPOSAL, StoredRecord::routine_proposal)?,
            })
        });
        ReadError::answered(held)
    }
}

#[derive(Clone)]
struct ReadRow(String);

impl ReadingFunction for ReadRow {
    type Answer = Result<Option<String>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let row = CoachReading::new(store).and_then(|mut reading| reading.row(&self.0));

        let row = row.map(|row| row.map(|row| Canonical::new(&row).into_string()));
        ReadError::answered(row)
    }
}

#[derive(Clone)]
struct SeededId {
    type_name: String,
    message: String,
    ordinal: u64,
}

impl ReadingFunction for SeededId {
    type Answer = String;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let made = store.registry().type_decl(&self.type_name).unwrap();

        Ok(made.seeded_id(&self.message, self.ordinal).unwrap().to_string())
    }
}

#[derive(Clone)]
struct AskBinding;

impl ReadingFunction for AskBinding {
    type Answer = Option<Binding>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        store.read(&BindingQuery)
    }
}

#[derive(Clone)]
struct WriteChanges(Json);

impl WritingFunction for WriteChanges {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let registry = desk.store().registry();
        let scope = Json::String("self/gym".into());
        let gesture = Gesture::decode(registry, Some(&scope), Some(&self.0), None)?;

        Ok(Drafted::new((), Some(gesture)))
    }
}

#[derive(Clone)]
struct WriteRow {
    key: String,
    row: Json,
}

impl WritingFunction for WriteRow {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let gym = GymScope::new()?;
        let draft = Draft::new().with_device_row(&self.key, Some(self.row));

        Ok(Drafted::new(
            (),
            Some(draft.gesture(desk.store().registry(), gym.scope())?),
        ))
    }
}
