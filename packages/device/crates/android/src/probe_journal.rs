use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use device_journal::earlier::EarlierPages;
use device_journal::room::{Reach, Room, Tonight};
use device_kit::day::EpochMillis;
use device_kit::zone::ZoneTables;
use product_journal::day::Day;
use product_journal::first_run::FirstRun;
use product_journal::page::{Page, WrittenPage};
use sync_core::text::diff3::Diff3;

// A journal that lasts as long as its process, for the page to be tried on until there is a store.
#[derive(uniffi::Object)]
pub struct ProbeJournal(Mutex<Vec<Page>>);

#[uniffi::export]
impl ProbeJournal {
    #[uniffi::constructor]
    pub fn new() -> ProbeJournal {
        ProbeJournal(Mutex::new(Vec::new()))
    }

    // The day where the phone is, by its own tables, or none where they cannot be read.
    pub fn today(&self, zone_tables: String, zone: String, at_millis: i64) -> Option<String> {
        let tables = ZoneTables::open(Path::new(&zone_tables)).ok()?;
        let day = tables.zone(&zone).ok()?.day(EpochMillis::new(at_millis)).ok()?;

        Some(day.text())
    }

    pub fn max_bytes(&self) -> u32 {
        Page::MAX_BODY_BYTES as u32
    }

    pub fn tonight(&self, today: String) -> Option<ProbeTonight> {
        let today = Day::new(&today).ok()?;
        let tonight = self.room().tonight(today);

        Some(ProbeTonight::from(&tonight))
    }

    pub fn earlier(&self, today: String) -> Option<Arc<ProbePages>> {
        let today = Day::new(&today).ok()?;
        let earlier = self.room().earlier(today);

        Some(Arc::new(ProbePages(earlier)))
    }

    // Joins the words with what the day holds by now, and answers with the whole, or with nothing where it is no page.
    pub fn save(&self, day: String, words: String, over: String) -> Option<String> {
        let day = Day::new(&day).ok()?;
        let mut pages = self.pages();
        let kept = pages.iter().position(|page| page.day() == day);
        let held = kept.and_then(|at| pages.get(at)).map_or("", |page| page.document().body());

        let joined = Diff3::new(&over, held, &words).text().to_owned();
        let written = WrittenPage {
            body: Some(joined.clone()),
            ..WrittenPage::default()
        };
        let page = Page::new(day, written).ok()?;

        pages.retain(|page| page.day() != day);
        pages.push(page);

        Some(joined)
    }

    // A day that holds nothing is deleted already.
    pub fn delete(&self, day: String) -> bool {
        let Ok(day) = Day::new(&day) else {
            return false;
        };
        self.pages().retain(|page| page.day() != day);

        true
    }
}

impl ProbeJournal {
    // A call that failed leaves a whole list behind: it is changed only once nothing can fail any more.
    fn pages(&self) -> MutexGuard<'_, Vec<Page>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn room(&self) -> Room {
        Room::new(self.pages().clone(), FirstRun::default(), Reach::Whole)
    }
}

impl Default for ProbeJournal {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(uniffi::Object)]
pub struct ProbePages(EarlierPages);

#[uniffi::export]
impl ProbePages {
    pub fn count(&self) -> u32 {
        self.0.count() as u32
    }

    pub fn window(&self, first: u32, count: u32) -> Vec<ProbePage> {
        self.0.window(first as usize, count as usize).iter().map(ProbePage::from).collect()
    }
}

#[derive(uniffi::Record)]
pub struct ProbePage {
    pub day: String,
    pub words: String,
}

impl From<&Page> for ProbePage {
    fn from(page: &Page) -> Self {
        ProbePage {
            day: page.day().text(),
            words: page.document().body().to_owned(),
        }
    }
}

#[derive(uniffi::Record)]
pub struct ProbeTonight {
    pub page: ProbePage,
    pub offers_placeholder: bool,
    pub is_first_open: bool,
}

impl From<&Tonight> for ProbeTonight {
    fn from(tonight: &Tonight) -> Self {
        ProbeTonight {
            page: ProbePage::from(tonight.page()),
            offers_placeholder: tonight.offers_placeholder(),
            is_first_open: tonight.is_first_open(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_from_two_phones_are_joined_and_one_too_long_leaves_the_page_as_it_was() {
        let journal = ProbeJournal::new();
        let day = "2026-10-04".to_owned();
        let save =
            |words: &str, over: &str| journal.save(day.clone(), words.to_owned(), over.to_owned());

        assert_eq!(save("Big task", ""), Some("Big task".to_owned()));
        assert_eq!(
            save("Big task done", "Big task"),
            Some("Big task done".to_owned())
        );
        assert_eq!(
            save("One Big task", "Big task"),
            Some("One Big task done".to_owned())
        );

        assert_eq!(
            save(&"a".repeat(Page::MAX_BODY_BYTES + 1), "One Big task done"),
            None
        );
        assert_eq!(
            journal.tonight(day.clone()).map(|tonight| tonight.page.words),
            Some("One Big task done".to_owned())
        );
    }
    #[test]
    fn a_deleted_page_is_gone_from_the_earlier_ones_and_deleting_it_again_is_no_failure() {
        let journal = ProbeJournal::new();
        for (day, words) in [("2026-10-02", "Big task"), ("2026-10-03", "Small task")] {
            journal.save(day.to_owned(), words.to_owned(), String::new());
        }

        assert!(journal.delete("2026-10-02".to_owned()));
        assert!(journal.delete("2026-10-02".to_owned()));

        let earlier = journal.earlier("2026-10-04".to_owned()).unwrap();
        let words: Vec<String> = earlier.window(0, 10).into_iter().map(|page| page.words).collect();
        assert_eq!(words, ["Small task"]);
    }
}
