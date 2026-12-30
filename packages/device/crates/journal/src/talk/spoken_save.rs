use std::collections::BTreeSet;

use device_kit::acts::Held;
use device_kit::draft::Draft;
use product_journal::day::Day;
use product_journal::errors::Violation;
use product_journal::page::Page;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::device_rows::{DeviceRowsPart, DeviceRowsQuery};
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::drawn::JournalScope;
use crate::edit::PageEdit;
use crate::held::HeldDay;
use crate::talk::mark::{PageDigest, TakeMark};

// Today's page and the mark that stands beside it, as the phone holds them. A page without writing is an empty one.
#[derive(Clone, Debug)]
pub struct HeldPage {
    page: Page,
    mark: Option<TakeMark>,
    // Whether the phone itself joins a save to the page, or draws the save's own until the account has joined them.
    joins_here: bool,
}

impl HeldPage {
    pub fn new(page: Page, mark: Option<TakeMark>, joins_here: bool) -> HeldPage {
        let page = match page.document().has_writing() {
            true => page,
            false => Page::empty(page.day()),
        };

        HeldPage {
            page,
            mark,
            joins_here,
        }
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn text(&self) -> &str {
        self.page.document().body()
    }

    pub fn mark(&self) -> Option<&TakeMark> {
        self.mark.as_ref()
    }

    pub fn holds_same(&self, other: &HeldPage) -> bool {
        self.text() == other.text() && self.mark == other.mark
    }

    // What the phone holds once a save was made, as the save itself will decide it.
    pub fn after(&self, save: &SpokenSave) -> HeldPage {
        if !save.is_let(self) {
            return self.clone();
        }

        let page = match &save.edit {
            None => self.page.clone(),
            Some(edit) if self.joins_here => edit.joined_to(&self.page),
            Some(edit) => edit.typed().clone(),
        };
        HeldPage::new(page, save.mark.clone(), self.joins_here)
    }
}

// The page of a day and the mark of a take, with whose they are, read in one turn.
#[derive(Clone)]
pub struct ReadHeldPage(pub Day);

impl ReadingFunction for ReadHeldPage {
    type Answer = Result<Held<HeldPage>, Violation>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let journal = JournalScope::new()?;
        let keys = DeviceRowsPart::Keys(BTreeSet::from([TakeMark::KEY.into()]));
        let rows = DeviceRowsQuery::new(store.registry(), journal.scope(), keys)?;

        let rows = store.read(&rows)?;
        let mark = rows.first().and_then(|row| TakeMark::from_row(row.value()));

        let binding = store.read(&BindingQuery)?;
        let held = HeldDay::read(store, self.0)?;
        Ok(held.map(|held| {
            Held::new(
                binding,
                HeldPage::new(held.shown(), mark, held.joins_here()),
            )
        }))
    }
}

// Whether every page that the account has is here, as far as the phone knows. Signed out they all are.
#[derive(Clone)]
pub struct ReadCaughtUp;

impl ReadingFunction for ReadCaughtUp {
    type Answer = bool;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<bool, TurnError> {
        store.has_caught_up(JournalScope::new()?.scope())
    }
}

// The one write of a take and of its recovery: the page with the spoken words in it, and the mark, both or neither.
#[derive(Clone, Debug)]
pub struct SpokenSave {
    day: Day,
    // None leaves the page as it is.
    edit: Option<PageEdit>,
    // None clears the mark.
    mark: Option<TakeMark>,
    // Nothing is written unless the page still holds this text.
    only_over: Option<PageDigest>,
}

impl SpokenSave {
    pub fn new(typed: Page, typed_over: Page, mark: Option<TakeMark>) -> SpokenSave {
        SpokenSave {
            day: typed.day(),
            edit: Some(PageEdit::spoken(typed, typed_over)),
            mark,
            only_over: None,
        }
    }

    pub fn mark_alone(day: Day, mark: Option<TakeMark>) -> SpokenSave {
        SpokenSave {
            day,
            edit: None,
            mark,
            only_over: None,
        }
    }

    pub fn only_over(self, digest: PageDigest) -> SpokenSave {
        SpokenSave {
            only_over: Some(digest),
            ..self
        }
    }

    pub fn day(&self) -> Day {
        self.day
    }

    // The page as the words were written on it, or none where the mark alone is written.
    pub fn typed(&self) -> Option<&Page> {
        self.edit.as_ref().map(PageEdit::typed)
    }

    pub fn mark(&self) -> Option<&TakeMark> {
        self.mark.as_ref()
    }

    pub fn is_guarded(&self) -> bool {
        self.only_over.is_some()
    }

    fn is_let(&self, held: &HeldPage) -> bool {
        self.only_over.is_none_or(|digest| digest == PageDigest::new(held.text()))
    }

    // None where the page has changed since.
    pub fn draft(&self, held: &HeldDay) -> Result<Option<Draft>, Violation> {
        if !self.is_let(&HeldPage::new(held.shown(), None, held.joins_here())) {
            return Ok(None);
        }

        let written = match &self.edit {
            Some(edit) => held.draft(edit)?,
            None => None,
        };
        let mark = self.mark.as_ref().map(TakeMark::to_row);
        let draft = written.unwrap_or_default().with_device_row(TakeMark::KEY, mark);
        Ok(Some(draft))
    }
}
