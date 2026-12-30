use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, fs, process, vec};

use device_ai::consent::AiConsent;
use device_ai::ids::{CallId, CallIds};
use device_ai::service::{AnswerEnd, Ask, Said, ServiceEvent, ServiceHeard, Stop};
use device_ai::words::{WordedJson, Words};
use device_coach::asked::ChatDraft;
use device_coach::call::{AbilityCall, AbilityResult};
use device_coach::picture::{PictureFiles, PictureRow};
use device_coach::product::{Abilities as _, ProductFailure, Ran, RoundMark, TurnRecords as _};
use device_coach::profile::Profile;
use device_coach::told::SeatKind;
use device_coach::turn::{Connection, Heard, Next, Turn, TurnPorts};
use device_kit::acts::{Outcome, Unwritten};
use device_kit::clock::Clock;
use device_kit::draft::Draft;
use device_kit::store::DataPlace;
use device_roadmap::acts::act::RoadmapAct;
use device_roadmap::acts::create_step::CreateStep;
use device_roadmap::coach::profile::RoadmapCoach;
use device_roadmap::coach::proposals::readings::{OpenProposal, ReadPendingProposal, ReadProposal};
use device_roadmap::coach::records::chat_drafts::{Chat, ChatDrafts};
use device_roadmap::coach::records::coach_reading::CoachReading;
use device_roadmap::coach::records::coach_record::CoachRecord;
use device_roadmap::coach::records::delete_conversation::DeleteConversation;
use device_roadmap::coach::records::keep_chat_draft::KeepChatDraft;
use device_roadmap::coach::records::picture::MessagePictures;
use device_roadmap::coach::records::running_mark::RunningMark;
use device_roadmap::coach::roadmap_turn::{RoadmapTurn, TurnSubject};
use device_roadmap::drawn::{DrawnRecord, RoadmapScope};
use device_roadmap::errors::{ReadingError, Unreadable};
use device_roadmap::reading::RoadmapReading;
use device_roadmap::roadmaps::Roadmaps;
use device_roadmap::words::StepWords;
use product_roadmap::coach::{CoachMessage, MessageRole, Payload};
use product_roadmap::ids::{ProposalId, StepId, TreeId};
use product_roadmap::records::{Life as _, Step};
use product_roadmap::roadmap::Roadmap;
use sync_core::id::GestureId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::clock::ClockReading;
use sync_replica::gestures::gesture::Gesture;
use sync_replica::instance::presence::Presence;
use sync_replica::model::device_row::DeviceRow;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::undo_offers::UndoOffersQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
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

pub fn call(name: &str, input: &str) -> AbilityCall {
    let input = input.replace("TREE", Phone::TREE);
    let message = format!(
        r#"{{"parts":[{{"toolCall":{{"id":"{name}","name":"{name}","input":{input}}}}}]}}"#
    );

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
pub fn read_by_model(turn: &mut RoadmapTurn, profile: Profile, calls: &str) -> Vec<String> {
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
        let folder = env::temp_dir().join(format!("roadmap_coach_{name}_{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn copy(&self, name: &str) -> Folder {
        let copy = Folder::new(name);
        let copied = Command::new("cp").arg("-R").arg(self.0.join(".")).arg(&copy.0).status();
        assert!(copied.unwrap().success());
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
        0,
    )
}

// Roadmap over a real store in a folder, with one roadmap: `first`, and `next` after it.
#[derive(Clone)]
pub struct Phone {
    pub roadmaps: Arc<Roadmaps>,
    pub coach: Arc<RoadmapCoach>,
}

impl Phone {
    pub const TREE: &'static str = "t_000000000000000a";
    pub const PICTURE: &'static str = "picture-of-the-big-task";

    pub fn new(folder: &Path) -> Phone {
        let place = DataPlace::new(folder, folder);

        Phone {
            roadmaps: Arc::new(Roadmaps::new(&place, Presence::new(true)).unwrap()),
            coach: Arc::new(RoadmapCoach::new().unwrap()),
        }
    }

    pub fn tree() -> TreeId {
        TreeId::new(Phone::TREE).unwrap()
    }

    pub fn chat() -> Chat {
        Chat::new(Some(Phone::tree()), None)
    }

    pub fn binding(&self) -> Option<Binding> {
        self.roadmaps.store().read(AskBinding).unwrap().into_parts().0
    }

    pub fn plan(&self, at: u64) -> WritePlan {
        WritePlan::new(self.binding(), ClockReading::new(at, 1000, "first boot"))
    }

    pub fn act<A: RoadmapAct>(&self, at: u64, act: A) -> A::Made
    where
        A::Made: Clone,
    {
        match self.roadmaps.act(self.plan(at), act).unwrap().outcome() {
            Outcome::Done(made) => made,
            Outcome::Refused(_) => panic!("refused"),
            Outcome::NotTaken(_) => panic!("not taken"),
            Outcome::Unreadable(_) => panic!("unreadable"),
        }
    }

    // What earlier acts left to write is written, but for what this answers.
    pub fn finish(&self, at: u64) -> Vec<Unwritten<Unreadable>> {
        self.roadmaps.finish(self.plan(at).moment()).unwrap()
    }

    pub fn write(&self, at: u64, scope: &str, changes: &str) {
        let write = WriteChanges {
            scope: Json::String(scope.into()),
            changes: parsed(changes),
        };
        let written = self.roadmaps.store().write(self.plan(at), write).unwrap();

        assert!(written.decided().is_some());
    }

    pub fn write_row(&self, at: u64, key: &str, row: &str) {
        let write = WriteRow {
            key: key.to_owned(),
            row: parsed(row),
        };
        let written = self.roadmaps.store().write(self.plan(at), write).unwrap();

        assert!(written.decided().is_some());
    }

    // Deletes the one conversation, which can be undone for a while.
    pub fn delete_conversation(&self, at: u64) {
        let messages = self.held().messages;
        let thread = messages[0].thread().unwrap().clone();

        assert_eq!(self.act(at, DeleteConversation::new(thread)), Ok(()));
    }

    // Takes back the last delete while it waits. The library lends no undo yet, so a gesture of nothing takes its place, which leaves the records as an undo does.
    pub fn take_back(&self, at: u64) {
        let offers = self.roadmaps.store().read(ReadOffers).unwrap().into_parts().0;
        let written = self.roadmaps.store().write(self.plan(at), TakeBack(offers)).unwrap();

        assert!(written.decided().is_some());
    }

    pub fn make(&self) {
        let listed = format!(r#"[{{"op":"create","t":"tree","id":"{}"}}]"#, Phone::TREE);
        self.write(1000, "self/roadmap", &listed);

        let named = r#"[{"op":"write","t":"meta","id":"meta","f":{"title":"Original roadmap"}}]"#;
        self.write(1000, &format!("tree/{}", Phone::TREE), named);
        let first = StepId::new("first").unwrap();
        let next = StepId::new("next").unwrap();
        let words = |label: &str| StepWords::default().with_label(label).unwrap();
        let made = CreateStep::new(Phone::tree(), words("Big task"), vec![]);
        self.act(1000, made.with_id(first.clone()));
        let made = CreateStep::new(Phone::tree(), words("Next task"), vec![first]);
        self.act(1000, made.with_id(next));
    }

    // Steps beside the two made first, until the roadmap takes no more.
    pub fn fill(&self) {
        let steps: Vec<String> = (2..Roadmap::MAX_STEPS)
            .map(|step| {
                format!(
                    r#"{{"op":"create","t":"node","id":"step{step}","f":{{"label":"Task {step}"}}}}"#
                )
            })
            .collect();

        for chunk in steps.chunks(500) {
            let chunk = format!("[{}]", chunk.join(","));
            self.write(1000, &format!("tree/{}", Phone::TREE), &chunk);
        }
    }

    // A question about the roadmap that waits to be sent, with a picture beside it.
    pub fn ask(&self, words: &str) {
        self.types(words, Phone::PICTURE);
    }

    pub fn types(&self, words: &str, picture: &str) {
        let original = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let model = vec![255, 216, 255, 224, 0, 16];
        let files = PictureFiles::new("image/png", original, model);
        let draft = ChatDraft::new(words.to_owned(), Some(picture.to_owned()));

        self.act(2000, KeepChatDraft::new(Phone::chat(), draft, Some(files)));
    }

    pub fn turn(&self, clock: &WoundClock, subject: TurnSubject) -> RoadmapTurn {
        RoadmapTurn::new(
            self.roadmaps.clone(),
            self.coach.clone(),
            Box::new(clock.clone()),
            self.binding(),
            subject,
        )
    }

    pub fn row(&self, key: &str) -> Option<String> {
        let rows = self.roadmaps.store().read(ReadRow(key.to_owned())).unwrap().into_parts().0;

        rows.first().map(|row| Canonical::new(row.value()).as_str().to_owned())
    }

    // Every record of the roadmap that is drawn, a line for each.
    pub fn drawn(&self) -> Vec<String> {
        self.roadmaps.store().read(ReadDrawn).unwrap().into_parts().0.unwrap()
    }

    pub fn proposal(&self, id: &ProposalId) -> OpenProposal {
        let read = ReadProposal::new(id.clone());
        let read = self.roadmaps.store().read(read).unwrap().into_parts().0;

        read.unwrap().unwrap().into_shown()
    }

    pub fn pending(&self) -> Option<ProposalId> {
        let read = ReadPendingProposal::new(Phone::tree());

        self.roadmaps.store().read(read).unwrap().into_parts().0.unwrap()
    }

    pub fn held(&self) -> HeldPhone {
        self.roadmaps.store().read(ReadHeld).unwrap().into_parts().0.unwrap()
    }
}

// A phone whose question about its roadmap is asked, in the round of the call A.
pub struct Asked {
    pub phone: Phone,
    pub clock: WoundClock,
    pub turn: RoadmapTurn,
    // The last of all, so that the store is closed before its folder goes.
    pub folder: Option<Folder>,
}

impl Asked {
    pub fn new(name: &str) -> Asked {
        let folder = Folder::new(name);
        let phone = Phone::new(folder.path());
        phone.make();

        Asked {
            folder: Some(folder),
            ..Asked::later(phone)
        }
    }

    // The question that begins one more conversation of a phone that stands.
    pub fn later(phone: Phone) -> Asked {
        phone.ask("Big task?");

        let clock = WoundClock::new(10_000);
        let chat = Phone::chat();
        let mut turn = phone.turn(&clock, TurnSubject::Draft { chat, thread: None });
        turn.open().unwrap();
        turn.keep_round(&RoundMark::new(call_id("A"), 0), &words("")).unwrap();

        Asked {
            phone,
            clock,
            turn,
            folder: None,
        }
    }

    pub fn run(&mut self, name: &str, input: &str) -> String {
        told(self.turn.run(&call(name, input), &call_id("A")))
    }
}

// All that a test asks about of the one roadmap and its Coach.
pub struct HeldPhone {
    pub drafts: ChatDrafts,
    pub conversations: usize,
    pub proposals: usize,
    pub messages: Vec<CoachMessage>,
    pub marks: Vec<String>,
    pictures: Vec<String>,
    steps: Vec<Step>,
    // Of the step `first`.
    pub subtasks: Vec<String>,
    pub is_done: bool,
}

impl HeldPhone {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|step| step.present() && step.id().as_str() == id)
    }

    pub fn labelled(&self, label: &str) -> usize {
        self.steps.iter().filter(|step| step.present() && step.label() == label).count()
    }

    pub fn draft(&self) -> Option<ChatDraft> {
        self.drafts.draft(None)
    }

    // In how many places the person finds what they asked, and its picture with it.
    pub fn questions(&self, words: &str) -> usize {
        let row = PictureRow::key(Phone::PICTURE);
        assert_eq!(self.pictures, [row]);

        let is_asked =
            |draft: &ChatDraft| draft.text() == words && draft.picture() == Some(Phone::PICTURE);
        let is_sent = |message: &&CoachMessage| {
            message.role() == Some(MessageRole::Person)
                && message.text() == Some(words)
                && MessagePictures::new(&[message]).ids().contains(Phone::PICTURE)
        };
        usize::from(self.draft().as_ref().is_some_and(is_asked))
            + self.messages.iter().filter(is_sent).count()
    }

    pub fn answer(&self) -> Option<&CoachMessage> {
        self.messages.iter().find(|message| message.role() == Some(MessageRole::Coach))
    }

    // How the turn stands, in one line.
    pub fn told(&self) -> String {
        match (self.draft(), self.answer()) {
            (Some(_), None) => "draft".to_owned(),
            (None, Some(answer)) => {
                format!(
                    "{} \"{}\"",
                    answer.state().name(),
                    answer.text().unwrap_or_default()
                )
            }
            (draft, answer) => format!(
                "a draft: {}, an answer: {}",
                draft.is_some(),
                answer.is_some()
            ),
        }
    }

    pub fn receipts(&self) -> String {
        let receipts = self.answer().and_then(CoachMessage::receipts);

        receipts.map(Payload::as_str).unwrap_or_default().to_owned()
    }

    pub fn calls(&self) -> String {
        let calls = self.answer().and_then(CoachMessage::calls);

        calls.map(Payload::as_str).unwrap_or_default().to_owned()
    }
}

#[derive(Clone)]
struct ReadDrawn;

impl ReadingFunction for ReadDrawn {
    type Answer = Result<Vec<String>, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let drawn = RoadmapReading::new(store).and_then(|mut reading| {
            let mut lines = Vec::new();
            for scope in [
                RoadmapScope::Tree(Phone::tree()),
                RoadmapScope::Overlay(Phone::tree()),
            ] {
                let view = reading.store().drawn(ScopePart::Whole(scope.reference()?))?;
                let drawn = RoadmapReading::drawn(&view, None).into_iter();
                let drawn = drawn.filter(|drawn| drawn.record().is_alive());
                lines.extend(drawn.map(|drawn| {
                    let fields = drawn.record().lattices().registers();
                    let fields = fields.filter(|(_, held)| !held.stamp().is_unset());
                    let fields = fields.map(|(field, held)| {
                        format!(
                            " {}={}",
                            field.name(),
                            Canonical::new(held.value()).as_str()
                        )
                    });
                    let id = drawn.record_id().to_json();
                    let id = Canonical::new(&id).as_str().to_owned();
                    format!("{} {id}{}", drawn.type_name(), fields.collect::<String>())
                }));
            }
            Ok(lines)
        });

        ReadingError::answered(drawn)
    }
}

#[derive(Clone)]
struct ReadHeld;

impl ReadingFunction for ReadHeld {
    type Answer = Result<HeldPhone, Unreadable>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let held = RoadmapReading::new(store).and_then(|mut roadmaps| {
            let steps = roadmaps.steps(Phone::tree())?.steps().to_vec();
            let first = StepId::new("first").unwrap();
            let beside = roadmaps.workspaces(Phone::tree())?;
            let subtasks = beside.step(&first).subtasks().iter();
            let subtasks = subtasks.map(|subtask| subtask.label().to_owned()).collect();
            let (mark, _) = roadmaps.overlay(Phone::tree(), &first)?;

            let mut reading = CoachReading::new(&mut roadmaps);
            let drafts = reading.drafts(&Phone::chat())?;
            let keys =
                |rows: Vec<DeviceRow>| rows.iter().map(|row| row.row_key().to_owned()).collect();
            let marks = keys(reading.rows(RunningMark::KIND)?);
            let pictures = keys(reading.rows(PictureRow::KIND)?);

            Ok(HeldPhone {
                drafts,
                conversations: alive(DrawnRecord::THREAD, &mut roadmaps)?,
                proposals: alive(DrawnRecord::PROPOSAL, &mut roadmaps)?,
                messages: every_message(&mut roadmaps)?,
                marks,
                pictures,
                steps,
                subtasks,
                is_done: mark.is_some_and(|mark| mark.is_complete()),
            })
        });
        ReadingError::answered(held)
    }
}

fn alive(type_name: &str, reading: &mut RoadmapReading<'_, '_, '_>) -> Result<usize, ReadingError> {
    let scope = RoadmapScope::Account.reference()?;
    let records = ScopeType::new(reading.store().registry(), scope, type_name)?;
    let every = ViewQuery::new(ScopePart::OneType(records), ViewKind::Drawn);
    let view = reading.store().read(&every)?;

    let drawn = RoadmapReading::drawn(&view, None).into_iter();
    Ok(drawn.filter(|drawn| drawn.record().is_alive()).count())
}

fn every_message(
    reading: &mut RoadmapReading<'_, '_, '_>,
) -> Result<Vec<CoachMessage>, ReadingError> {
    let scope = RoadmapScope::Account.reference()?;
    let messages = ScopeType::new(reading.store().registry(), scope, DrawnRecord::MESSAGE)?;
    let every = ViewQuery::new(ScopePart::OneType(messages), ViewKind::Drawn);
    let view = reading.store().read(&every)?;

    let drawn = RoadmapReading::drawn(&view, None).into_iter();
    let drawn: Vec<DrawnRecord<'_>> = drawn.filter(|drawn| drawn.record().is_alive()).collect();
    let messages = drawn.iter().map(|drawn| CoachRecord::new(drawn).message());
    Ok(messages.collect::<Result<Vec<CoachMessage>, Unreadable>>()?)
}

#[derive(Clone)]
struct ReadRow(String);

impl ReadingFunction for ReadRow {
    type Answer = Vec<DeviceRow>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let keys = DeviceRowsPart::Keys(BTreeSet::from([self.0.as_str().into()]));
        let account = RoadmapScope::Account.reference()?;
        store.read(&DeviceRowsQuery::new(store.registry(), &account, keys)?)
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
struct ReadOffers;

impl ReadingFunction for ReadOffers {
    type Answer = Vec<GestureId>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let account = RoadmapScope::Account.reference()?;
        let offers = store.read(&UndoOffersQuery::new(account))?;

        Ok(offers.offers().iter().map(|offer| offer.gesture().clone()).collect())
    }
}

#[derive(Clone)]
struct TakeBack(Vec<GestureId>);

impl WritingFunction for TakeBack {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        assert_eq!(self.0.len(), 1);
        let scope = RoadmapScope::Account.reference()?;
        let draft =
            Draft::new().superseding(&self.0).with_device_row("runningTurn:nobodys-turn", None);

        Ok(Drafted::new(
            (),
            Some(draft.gesture(desk.store().registry(), &scope)?),
        ))
    }
}

#[derive(Clone)]
struct WriteChanges {
    scope: Json,
    changes: Json,
}

impl WritingFunction for WriteChanges {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let registry = desk.store().registry();
        let gesture = Gesture::decode(registry, Some(&self.scope), Some(&self.changes), None)?;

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
        let scope = RoadmapScope::Account.reference()?;
        let draft = Draft::new().with_device_row(&self.key, Some(self.row));

        Ok(Drafted::new(
            (),
            Some(draft.gesture(desk.store().registry(), &scope)?),
        ))
    }
}
