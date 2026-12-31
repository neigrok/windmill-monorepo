use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use device_account::event_queue::Event;
use device_ai::ids::CallId;
use device_ai::words::Words;
use device_app::coach_turn::CoachProduct;
use device_app::report::Report;
use device_app::turn::Lane;
use device_coach::call::{AbilityCall, AbilityRefusal, AbilityResult};
use device_coach::end::TurnEnd;
use device_coach::product::{
    Abilities, DraftRow, MarkedTurn, OpenedTurn, ProductFailure, ProductRule, Question, Ran,
    RoundMark, TurnRecords,
};
use device_coach::told::Told;
use device_gym::coach::link_call::LinkCall;
use device_kit::draft::{Draft, RecordWrite};
use device_kit::own_rows::NoOwnRows;
use device_kit::service_call::CallFault;
use device_kit::store::{DataPlace, ProductStore};
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;
use sync_replica::clock::ClockReading;
use sync_replica::instance::presence::Presence;
use sync_replica::model::replica_meta::Binding;
use sync_replica::queries::arguments::{ScopePart, ScopeType};
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{
    Drafted, LentStore, ReadingFunction, WritePlan, WritingDesk, WritingFunction,
};

use crate::kills::Life;

// What a real store holds of a small product with a Coach, which keeps its rows as the engine asks and as roadmap's registry has them.
#[derive(Clone, Debug, Default)]
pub struct Held {
    binding: Option<Binding>,
    draft: Option<String>,
    mark: Option<Json>,
    question: Option<String>,
    // The Coach message: its state and its text.
    answer: Option<(String, String)>,
    // What the abilities wrote, each record by its id.
    pub effects: Vec<String>,
}

impl Held {
    const SCOPE: &'static str = "self/roadmap";
    const DRAFT: &'static str = "chatDrafts:all";
    const MARK: &'static str = "runningTurn:coach-answer";
    const THREAD: &'static str = "original-thread";
    const QUESTION: &'static str = "person-question";
    const ANSWER: &'static str = "coach-answer";

    // Whether a person ever typed a question here.
    pub fn is_seeded(&self) -> bool {
        self.draft.is_some() || self.question.is_some()
    }

    pub fn has_mark(&self) -> bool {
        self.mark.is_some()
    }

    pub fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    // In how many places the person finds what they wrote.
    pub fn questions(&self) -> usize {
        [&self.draft, &self.question]
            .into_iter()
            .flatten()
            .filter(|words| *words == "Big task?")
            .count()
    }

    pub fn told(&self) -> String {
        let mut told = String::new();
        match (&self.draft, &self.answer) {
            (Some(_), None) => told.push_str("draft"),
            (None, Some((state, text))) => write!(told, "{state} \"{text}\"").unwrap(),
            (draft, answer) => write!(told, "{draft:?} and {answer:?}").unwrap(),
        }
        told
    }
}

#[derive(Clone)]
struct Read;

impl ReadingFunction for Read {
    type Answer = Held;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Held, TurnError> {
        let scope = ScopeRef::new(Held::SCOPE).unwrap();
        let keys = BTreeSet::from([Held::DRAFT.into(), Held::MARK.into()]);
        let rows = DeviceRowsQuery::new(store.registry(), &scope, DeviceRowsPart::Keys(keys))?;
        let rows = store.read(&rows)?;
        let row = |key: &str| {
            let found = rows.iter().find(|row| row.row_key() == key);
            found.map(|row| row.value().clone())
        };
        let mut held = Held {
            binding: store.read(&BindingQuery)?,
            draft: row(Held::DRAFT).map(|draft| draft.as_str().unwrap().to_owned()),
            mark: row(Held::MARK),
            ..Held::default()
        };

        for type_name in ["coachMessage", "coachThread"] {
            let of_type = ScopeType::new(store.registry(), scope.clone(), type_name)?;
            let view = store.read(&ViewQuery::new(
                ScopePart::OneType(of_type),
                ViewKind::Drawn,
            ))?;
            for row in view.records().iter().filter(|row| row.is_visible()) {
                let record = row.record().unwrap();
                let value = |field: &str| {
                    let declared = record.type_decl().field(field).unwrap();
                    let register = record.lattices().register(declared);
                    register.and_then(|register| register.value().as_str().map(str::to_owned))
                };
                match &*row.name().id().text().unwrap() {
                    Held::QUESTION => held.question = value("text"),
                    Held::ANSWER => {
                        let state = value("state").unwrap_or_else(|| "running".to_owned());
                        held.answer = Some((state, value("text").unwrap_or_default()));
                    }
                    Held::THREAD => {}
                    effect => held.effects.push(effect.to_owned()),
                }
            }
        }
        Ok(held)
    }
}

#[derive(Clone)]
struct Write(Draft);

impl WritingFunction for Write {
    type Answer = ();

    fn run(self, desk: &mut WritingDesk<'_, '_>) -> Result<Drafted<()>, TurnError> {
        let scope = ScopeRef::new(Held::SCOPE).unwrap();
        let gesture = self.0.gesture(desk.store().registry(), &scope)?;
        Ok(Drafted::new((), Some(gesture)))
    }
}

fn string(text: &str) -> Json {
    Json::String(text.into())
}

// The product over its file, in one life of the app. The life may end right after any commit, before anybody hears of it.
#[derive(Clone)]
pub struct KeptProduct {
    store: Arc<ProductStore>,
    life: Arc<Life>,
    refuses_end: Arc<AtomicBool>,
}

impl KeptProduct {
    pub fn new(folder: &Path, life: &Arc<Life>) -> KeptProduct {
        let registry =
            include_str!("../../../../../api-contract/roadmap/sync/roadmap.registry.json");
        let place = DataPlace::new(folder, folder);
        let store = ProductStore::new(
            &place,
            "roadmap",
            registry,
            Presence::new(true),
            Arc::new(NoOwnRows),
        )
        .unwrap();
        KeptProduct {
            store: Arc::new(store),
            life: Arc::clone(life),
            refuses_end: Arc::default(),
        }
    }

    // As a disk that is full for a moment.
    pub fn refuse_next_end(&self) {
        self.refuses_end.store(true, Ordering::SeqCst);
    }

    // A conversation, and a question that is typed and not sent.
    pub fn seed(&self) {
        let thread = RecordWrite::create("coachThread", RecordId::named(Held::THREAD));
        let thread = thread.with_value("title", string("Original thread"));
        let typed = Draft::new().with_device_row(Held::DRAFT, Some(string("Big task?")));
        self.write(typed.with(thread)).unwrap();
    }

    pub fn held(&self) -> Held {
        self.store.read(Read).unwrap().into_parts().0
    }

    fn write(&self, draft: Draft) -> Result<(), ProductFailure> {
        let moment = ClockReading::new(5_000, 1_000, "first boot");
        let plan = WritePlan::new(self.held().binding, moment);
        let written = self.store.write(plan, Write(draft));

        written.map_err(|_| ProductFailure::Fault)?;
        self.life.passes("a commit is made");
        Ok(())
    }

    fn message(id: &str, role: &str) -> RecordWrite {
        RecordWrite::create("coachMessage", RecordId::named(id))
            .with_value("threadId", string(Held::THREAD))
            .with_value("role", string(role))
            .with_value("replica", string("rp_00000000000000000000000000000000"))
    }

    fn answer() -> RecordWrite {
        RecordWrite::update("coachMessage", RecordId::named(Held::ANSWER))
    }

    fn mark(round: Option<&RoundMark>) -> Option<Json> {
        let bytes = round.map_or(0, RoundMark::bytes_before).try_into().unwrap();
        let mark = ObjectBuilder::new()
            .str_or_null("callId", round.map(|round| round.call().as_str()))
            .json("bytesBefore", Json::Number(Number::count(bytes)));
        Some(mark.object())
    }
}

impl CoachProduct for KeptProduct {
    fn lane(&self) -> Lane {
        Lane::Roadmap
    }

    fn is_kicked(&self) -> bool {
        self.store.is_kicked()
    }

    fn conversation(&self) -> Option<&str> {
        None
    }

    fn take_change(&mut self) -> bool {
        false
    }

    fn text_writes(&self) -> u32 {
        0
    }

    fn hear_told(&mut self, _: &Told) -> Option<Event> {
        None
    }

    fn take_reports(&mut self) -> Vec<Report> {
        vec![]
    }

    fn sweep_pictures(&mut self) {
        self.life.wrote("sweep");
    }

    fn link_call(&self) -> Option<&LinkCall> {
        None
    }

    fn hear_link(&mut self, _: Result<Json, CallFault>) -> Result<Ran, ProductFailure> {
        unreachable!("none of its abilities asks a service")
    }
}

impl TurnRecords for KeptProduct {
    fn open(&mut self) -> Result<OpenedTurn, ProductFailure> {
        let question = self.held().draft.ok_or(ProductFailure::Gone)?;
        let asked =
            KeptProduct::message(Held::QUESTION, "person").with_value("text", string(&question));
        let opened = Draft::new()
            .with(asked)
            .with(KeptProduct::message(Held::ANSWER, "coach"))
            .with_device_row(Held::MARK, KeptProduct::mark(None))
            .with_device_row(Held::DRAFT, None);
        self.write(opened)?;

        let question = Question::new(Words::new(question), Vec::new());
        Ok(OpenedTurn::new(question, Words::default(), Vec::new()))
    }

    fn recover(&mut self) -> Result<Option<MarkedTurn>, ProductFailure> {
        let held = self.held();
        let (Some(mark), Some((state, text))) = (held.mark, held.answer) else {
            return Ok(None);
        };
        assert_eq!(state, "running");

        let bytes = mark.get("bytesBefore").unwrap().as_number().unwrap().safe_count().unwrap();
        let round = mark
            .get("callId")
            .unwrap()
            .as_str()
            .map(|call| RoundMark::new(CallId::new(call).unwrap(), bytes.try_into().unwrap()));
        Ok(Some(MarkedTurn::new(Words::new(text), round)))
    }

    fn keep_round(&mut self, round: &RoundMark, text: &Words) -> Result<(), ProductFailure> {
        let answer = KeptProduct::answer().with_value("text", string(text.as_str()));
        self.write(
            Draft::new().with(answer).with_device_row(Held::MARK, KeptProduct::mark(Some(round))),
        )
    }

    fn show(&mut self, text: &Words) -> Result<(), ProductFailure> {
        let answer = KeptProduct::answer().with_value("text", string(text.as_str()));
        self.write(Draft::new().with(answer))
    }

    fn end(&mut self, end: &TurnEnd) -> Result<TurnEnd, ProductFailure> {
        if self.refuses_end.swap(false, Ordering::SeqCst) {
            return Err(ProductFailure::Fault);
        }

        let answer = KeptProduct::answer()
            .with_value("text", string(end.text().as_str()))
            .with_value("state", string(end.state().name()));
        self.write(Draft::new().with(answer).with_device_row(Held::MARK, None))?;
        Ok(end.clone())
    }

    fn withdraw(&mut self, question: &Question) -> Result<DraftRow, ProductFailure> {
        let question = string(question.words().as_str());
        let withdrawn = Draft::new()
            .with(RecordWrite::delete(
                "coachMessage",
                RecordId::named(Held::QUESTION),
            ))
            .with(RecordWrite::delete(
                "coachMessage",
                RecordId::named(Held::ANSWER),
            ))
            .with_device_row(Held::MARK, None)
            .with_device_row(Held::DRAFT, Some(question));
        self.write(withdrawn)?;
        Ok(DraftRow::new(Held::DRAFT))
    }
}

impl Abilities for KeptProduct {
    fn check(
        &mut self,
        _: ProductRule,
        _: &AbilityCall,
    ) -> Result<Option<AbilityRefusal>, ProductFailure> {
        Ok(None)
    }

    // The record is named by the call it was asked in, so whoever finds it later knows whose work it is.
    fn run(&mut self, call: &AbilityCall, asked_in: &CallId) -> Result<Ran, ProductFailure> {
        let effect = format!("{}-{}", asked_in.as_str(), call.id());
        self.life.wrote(&format!("run {effect}"));

        let thread = RecordWrite::create("coachThread", RecordId::named(&effect));
        let thread = thread.with_value("title", string("Small task"));
        self.write(Draft::new().with(thread))?;
        Ok(Ran::Answered(AbilityResult::Done(Words::new(
            "made".to_owned(),
        ))))
    }
}
