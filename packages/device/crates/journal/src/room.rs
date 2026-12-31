use device_kit::acts::Held;
use device_kit::refusals::Refusals;
use product_journal::day::Day;
use product_journal::errors::Violation;
use product_journal::first_run::{FirstRun, Invitation};
use product_journal::page::Page;
use sync_replica::queries::arguments::ScopePart;
use sync_replica::queries::binding::BindingQuery;
use sync_replica::queries::view::ViewQuery;
use sync_replica::views::view::ViewKind;
use sync_replica_sqlite::errors::TurnError;
use sync_replica_sqlite::function::{LentStore, ReadingFunction};

use crate::drawn::{DrawnRecord, JournalScope};
use crate::earlier::EarlierPages;
use crate::refused::RefusedSave;

// Whether this phone holds all that the account has. Until it does, a page it lacks may still be on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Partial,
    Whole,
}

// The journal as this phone draws it: a page for every day that has one, and how far the first run has come.
#[derive(Clone, Debug)]
pub struct Room {
    pages: Vec<Page>,
    first_run: FirstRun,
    reach: Reach,
    refused_days: Vec<Day>,
}

impl Room {
    pub fn new(pages: Vec<Page>, first_run: FirstRun, reach: Reach) -> Room {
        Room {
            pages,
            first_run,
            reach,
            refused_days: vec![],
        }
    }

    // The same journal with the words in it that the account did not take, each on its own day.
    pub fn with_refused(mut self, saves: &[RefusedSave]) -> Room {
        for save in saves {
            let joined = save.joined_to(&self.page(save.day()));
            self.pages.retain(|page| page.day() != save.day());
            self.pages.push(joined);
        }
        self.refused_days = saves.iter().map(RefusedSave::day).collect();

        self
    }

    // The days with words that the account did not take, so this phone alone keeps them.
    pub fn refused_days(&self) -> &[Day] {
        &self.refused_days
    }

    // The page of a day, or none where this phone has no page of it.
    pub fn written(&self, day: Day) -> Option<&Page> {
        self.pages.iter().find(|page| page.day() == day)
    }

    pub fn page(&self, day: Day) -> Page {
        self.written(day).cloned().unwrap_or_else(|| Page::empty(day))
    }

    pub fn tonight(&self, today: Day) -> Tonight {
        let page = self.page(today);

        let offers_placeholder = self.reach == Reach::Whole
            && self.first_run.placeholder() == Invitation::Pending
            && page.document().body().is_empty();

        Tonight {
            page,
            offers_placeholder,
            is_first_open: self.is_first_open(),
        }
    }

    pub fn earlier(&self, today: Day) -> EarlierPages {
        EarlierPages::new(self.pages.clone(), today)
    }

    // Once the first page is kept there is something to keep an account for. Whether that offer was sent away is the phone's to know.
    pub fn offers_keep(&self, is_declined: bool) -> bool {
        self.first_run.first_page() == Invitation::Retired && self.has_writing() && !is_declined
    }

    // How many days say something.
    pub fn written_count(&self) -> usize {
        self.pages.iter().filter(|page| page.document().has_writing()).count()
    }

    // The ink note says how to begin, once on a phone, and only in a journal that nobody has written in.
    pub fn shows_ink(&self, was_shown: bool) -> bool {
        self.is_first_open() && !was_shown
    }

    // Nobody has written in this journal yet, on this phone or on another one of the person's.
    fn is_first_open(&self) -> bool {
        self.reach == Reach::Whole
            && self.first_run.first_page() == Invitation::Pending
            && !self.has_writing()
    }

    fn has_writing(&self) -> bool {
        self.written_count() > 0
    }
}

// The room as the store holds it now, or the rule that a stored record breaks.
#[derive(Clone)]
pub struct ReadRoom;

impl ReadingFunction for ReadRoom {
    type Answer = Result<Held<Room>, Violation>;

    fn run(self, store: &mut LentStore<'_, '_>) -> Result<Self::Answer, TurnError> {
        let journal = JournalScope::new()?;
        let first_run_name = journal.first_run();
        let whole = ScopePart::Whole(journal.scope().clone());
        let view = store.read(&ViewQuery::new(whole, ViewKind::Drawn))?;

        let refused = RefusedSave::all(&Refusals::read(store, JournalScope::PRODUCT)?);

        // Signed in, all the account has is here once its first pull ended.
        let binding = store.read(&BindingQuery)?;
        let reach = if store.is_whole(journal.scope())? {
            Reach::Whole
        } else {
            Reach::Partial
        };

        let first_run = view.record(&first_run_name).map_or(Ok(FirstRun::default()), |record| {
            DrawnRecord::new(record).first_run()
        });
        let drawn_pages =
            view.records().iter().filter(|drawn| drawn.name().type_name() == JournalScope::PAGE);
        let pages = drawn_pages.filter_map(|drawn| {
            let id = drawn.name().id().text()?;
            let day = Day::new(&id).ok()?;
            drawn.record().map(|record| DrawnRecord::new(record).page(day))
        });
        let pages: Result<Vec<Page>, Violation> = pages.collect();

        Ok(pages.and_then(|pages| {
            let room = Room::new(pages, first_run?, reach).with_refused(&refused);
            Ok(Held::new(binding, room))
        }))
    }
}

// The page a person writes on, and what the room says beside it while it is empty.
#[derive(Debug, PartialEq, Eq)]
pub struct Tonight {
    page: Page,
    offers_placeholder: bool,
    is_first_open: bool,
}

impl Tonight {
    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn offers_placeholder(&self) -> bool {
        self.offers_placeholder
    }

    pub fn is_first_open(&self) -> bool {
        self.is_first_open
    }
}

#[cfg(test)]
mod tests {
    use product_journal::first_run::WrittenFirstRun;
    use product_journal::page::WrittenPage;

    use super::*;

    fn page(day: &str, body: &str) -> Page {
        let written = WrittenPage {
            body: Some(body.to_owned()),
            ..WrittenPage::default()
        };
        Page::new(Day::new(day).unwrap(), written).unwrap()
    }

    #[test]
    fn earlier_pages_are_the_written_ones_before_today_oldest_first() {
        let pages = vec![
            page("2026-10-03", "Big task"),
            page("2026-10-04", "Tonight"),
            page("2026-09-30", "Small task"),
            page("2026-10-02", " \n"),
            page("2026-10-05", "Written further east"),
        ];
        let room = Room::new(pages, FirstRun::default(), Reach::Whole);
        let today = Day::new("2026-10-04").unwrap();

        let earlier = room.earlier(today);
        let days: Vec<String> =
            earlier.window(0, 10).iter().map(|page| page.day().text()).collect();
        assert_eq!(days, ["2026-09-30", "2026-10-03"]);

        assert_eq!(room.tonight(today).page(), &page("2026-10-04", "Tonight"));
    }

    #[test]
    fn a_window_holds_what_there_is_of_what_was_asked_and_a_day_has_its_place() {
        let pages = (1..=5).map(|day| page(&format!("2026-10-0{day}"), "Big task")).collect();
        let earlier = EarlierPages::new(pages, Day::new("2026-10-10").unwrap());
        let days = |first, count| -> Vec<String> {
            earlier.window(first, count).iter().map(|page| page.day().text()).collect()
        };

        assert_eq!(earlier.count(), 5);
        assert_eq!(days(1, 2), ["2026-10-02", "2026-10-03"]);
        assert_eq!(days(4, 10), ["2026-10-05"]);
        assert_eq!(days(5, 1), Vec::<String>::new());
        assert_eq!(days(9, usize::MAX), Vec::<String>::new());

        assert_eq!(earlier.place(Day::new("2026-10-04").unwrap()), Some(3));
        assert_eq!(earlier.place(Day::new("2026-10-09").unwrap()), None);
    }

    #[test]
    fn a_new_journal_opens_with_an_empty_page_and_both_its_invitations() {
        let room = Room::new(vec![], FirstRun::default(), Reach::Whole);
        let today = Day::new("2026-10-04").unwrap();

        let expected = Tonight {
            page: Page::empty(today),
            offers_placeholder: true,
            is_first_open: true,
        };
        assert_eq!(room.tonight(today), expected);
        assert!(room.shows_ink(false));
        assert!(!room.shows_ink(true));
    }

    #[test]
    fn nothing_is_said_of_a_first_time_before_all_the_account_has_is_here() {
        let room = Room::new(vec![], FirstRun::default(), Reach::Partial);
        let tonight = room.tonight(Day::new("2026-10-04").unwrap());

        assert!(!tonight.offers_placeholder());
        assert!(!tonight.is_first_open());
    }

    #[test]
    fn a_journal_once_written_in_is_never_opened_for_the_first_time_again() {
        let today = Day::new("2026-10-04").unwrap();
        let is_first_open = |room: Room| -> bool {
            assert_eq!(room.shows_ink(false), room.tonight(today).is_first_open());
            room.shows_ink(false)
        };

        let written = vec![page("2026-10-01", "Big task")];
        assert!(!is_first_open(Room::new(
            written,
            FirstRun::default(),
            Reach::Whole
        )));

        let first_run = FirstRun::new(&WrittenFirstRun {
            first_page: Some("retired".to_owned()),
            ..WrittenFirstRun::default()
        })
        .unwrap();
        assert!(!is_first_open(Room::new(vec![], first_run, Reach::Whole)));

        let blank = vec![page("2026-10-01", " ")];
        assert!(is_first_open(Room::new(
            blank,
            FirstRun::default(),
            Reach::Whole
        )));
    }

    #[test]
    fn an_account_is_offered_to_a_journal_that_was_begun_and_holds_a_page_until_that_is_declined() {
        let begun = FirstRun::new(&WrittenFirstRun {
            first_page: Some("retired".to_owned()),
            ..WrittenFirstRun::default()
        })
        .unwrap();
        let room = |words: &str, first_run: FirstRun| {
            Room::new(vec![page("2026-10-01", words)], first_run, Reach::Whole)
        };

        assert!(room("Big task", begun).offers_keep(false));
        assert!(!room("Big task", begun).offers_keep(true));
        assert!(!room("Big task", FirstRun::default()).offers_keep(false));
        assert!(!room(" ", begun).offers_keep(false));
        assert!(!Room::new(vec![], begun, Reach::Whole).offers_keep(false));
    }

    #[test]
    fn the_placeholder_leaves_with_the_first_character_even_a_blank_one() {
        let today = Day::new("2026-10-04").unwrap();
        let room = Room::new(
            vec![page("2026-10-04", " ")],
            FirstRun::default(),
            Reach::Whole,
        );
        assert!(!room.tonight(today).offers_placeholder());

        let first_run = FirstRun::new(&WrittenFirstRun {
            placeholder: Some("retired".to_owned()),
            ..WrittenFirstRun::default()
        })
        .unwrap();
        let retired = Room::new(vec![], first_run, Reach::Whole);
        assert!(!retired.tonight(today).offers_placeholder());
    }
}
