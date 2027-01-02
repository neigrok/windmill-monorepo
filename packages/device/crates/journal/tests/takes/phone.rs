use std::collections::VecDeque;
use std::rc::Rc;

use device_ai::ids::{CallId, CallIds};
use device_journal::drawn::JournalScope;
use device_journal::held::{HeldDay, Keeper};
use device_journal::talk::mark::TakeMark;
use device_journal::talk::spoken_save::{HeldPage, SpokenSave};
use device_journal::talk::step::{StepMoment, TakeInput, TakeOrder, TakeStep};
use device_journal::talk::takes::Takes;
use device_kit::day::{EpochMillis, LocalDay};
use device_kit::draft::Draft;
use product_journal::day::Day;
use product_journal::first_run::FirstRun;
use product_journal::page::{Page, WrittenPage};
use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, ObjectBuilder};

use crate::story::{Happening, Story};

// The names a story gives its calls, in the order it uses them, and whether one more was asked for.
struct ListedCallIds {
    left: VecDeque<CallId>,
    is_overdrawn: bool,
}

impl CallIds for ListedCallIds {
    fn mint(&mut self) -> Option<CallId> {
        let call = self.left.pop_front();
        self.is_overdrawn = self.is_overdrawn || call.is_none();
        call
    }
}

// A phone with one page and one mark, whose store takes a page as the save has it. Joining it to another hand's is the engine's, and not in a story.
pub struct StoryPhone {
    pub takes: Takes,
    offset_seconds: i32,
    pub page: Json,
    pub mark: Json,
    calls: ListedCallIds,
    registry: Rc<Registry>,
}

impl StoryPhone {
    pub fn registry() -> Rc<Registry> {
        let registry =
            include_str!("../../../../../api-contract/journal/sync/journal.registry.json");
        let registry = Json::parse(registry.as_bytes()).unwrap();
        Rc::new(Registry::load(&registry).unwrap())
    }

    pub fn new(story: &Story, registry: &Rc<Registry>) -> StoryPhone {
        StoryPhone {
            takes: Takes::default(),
            offset_seconds: story.offset_seconds(),
            page: story.given("page").clone(),
            mark: story.given("mark").clone(),
            calls: ListedCallIds {
                left: story.calls().into(),
                is_overdrawn: false,
            },
            registry: Rc::clone(registry),
        }
    }

    // Whether the takes made the calls their story names, and no other.
    pub fn has_made_its_calls(&self) -> bool {
        self.calls.left.is_empty() && !self.calls.is_overdrawn
    }

    pub fn text(&self) -> &str {
        self.page.get("body").and_then(Json::as_str).unwrap_or_default()
    }

    fn today(&self, at: EpochMillis) -> Day {
        let today = LocalDay::shown(at, self.offset_seconds).unwrap();
        Day::new(&today.text()).unwrap()
    }

    fn page_on(&self, day: Day) -> Page {
        let member = |name: &str| self.page.get(name).and_then(Json::as_str).map(str::to_owned);
        let written = WrittenPage {
            body: member("body"),
            source: member("source"),
            ..WrittenPage::default()
        };
        Page::new(day, written).unwrap()
    }

    pub fn pressed_at(&self) -> Option<EpochMillis> {
        self.takes.take().map(|take| take.pressed_at())
    }

    // Whether a step opened the first door of a take, whose mark then names one session.
    pub fn has_opened_first(&self, step: &TakeStep) -> bool {
        let opens = |order: &TakeOrder| matches!(order, TakeOrder::OpenDoor(_));
        let mark = TakeMark::from_row(&self.mark);

        step.orders().iter().any(opens) && mark.is_some_and(|mark| mark.sessions().len() == 1)
    }

    // Does to the phone what the story says, and answers what a take is told of it, if anything.
    pub fn happen(&mut self, happening: &Happening) -> Option<TakeInput> {
        match happening {
            Happening::Input(input) => Some(input.clone()),
            Happening::Zone(offset_seconds) => {
                self.offset_seconds = *offset_seconds;
                Some(TakeInput::Wake)
            }
            Happening::Changed(page) => {
                self.page = page.clone();
                None
            }
            Happening::Unsaved { page, mark } => {
                self.page = page.clone();
                self.mark = mark.clone();
                Some(TakeInput::Unsaved)
            }
        }
    }

    // Takes a step without making its saves.
    pub fn step(&mut self, input: TakeInput, at: EpochMillis) -> TakeStep {
        let held = HeldPage::new(
            self.page_on(self.today(at)),
            TakeMark::from_row(&self.mark),
            false,
        );
        let now = StepMoment::new(at, self.offset_seconds);

        self.takes.step(input, now, held, &mut self.calls)
    }

    // As the journal's act makes a save, by the draft it is made into.
    pub fn save(&mut self, save: &SpokenSave) {
        let scope = JournalScope::new().unwrap();
        let gesture = |draft: Draft| draft.gesture(&self.registry, scope.scope()).unwrap();

        let held = HeldDay::new(
            self.page_on(save.day()),
            FirstRun::default(),
            Keeper::Account,
        );
        let Some(draft) = save.draft(&held).unwrap() else {
            return;
        };

        let mark = save.mark().map(TakeMark::to_row);
        let mark_alone = Draft::new().with_device_row(TakeMark::KEY, mark.clone());
        let writes_page = gesture(draft) != gesture(mark_alone);
        if let Some(page) = save.typed().filter(|_| writes_page) {
            let document = page.document();
            let saved = ObjectBuilder::new()
                .str("body", document.body())
                .str("source", document.source().name())
                .object();
            self.page = match document.has_writing() {
                true => saved,
                false => Json::Null,
            };
        }
        self.mark = mark.unwrap_or(Json::Null);
    }
}
