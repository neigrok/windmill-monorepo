use product_journal::day::Day;
use product_journal::page::Page;

// The written pages before a day, oldest first. It never changes, so a list reads it in windows and shows one moment.
#[derive(Debug, PartialEq, Eq)]
pub struct EarlierPages(Vec<Page>);

impl EarlierPages {
    pub fn new(mut pages: Vec<Page>, today: Day) -> EarlierPages {
        pages.retain(|page| page.day() < today && page.document().has_writing());
        order::sort_by_key(&mut pages, Page::day);

        EarlierPages(pages)
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    // The pages from a place on, as many as asked for or as there are.
    pub fn window(&self, first: usize, count: usize) -> &[Page] {
        let from = self.0.get(first..).unwrap_or_default();

        from.get(..count).unwrap_or(from)
    }

    pub fn place(&self, day: Day) -> Option<usize> {
        self.0.binary_search_by_key(&day, Page::day).ok()
    }
}
