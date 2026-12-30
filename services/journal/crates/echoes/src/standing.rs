use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use product_journal::day::Day;
use product_journal::document::{Document, Source};

use crate::ids::{EchoId, PassageId};
use crate::passages::{Identity, Passage};
use crate::selection::Dismissal;
use crate::versions::CuratorVersion;

// One of an echo's two passages, on the day of its page.
#[derive(Clone, Debug, PartialEq)]
pub struct EchoSide {
    id: PassageId,
    day: Day,
    passage: Passage,
}

impl EchoSide {
    pub fn new(id: PassageId, day: Day, passage: Passage) -> EchoSide {
        EchoSide { id, day, passage }
    }
}

// What an echo was kept for: how near its texts lie, how strongly they hold together, and whether the older one is the writer's own voice.
#[derive(Clone, Debug, PartialEq)]
pub struct EchoWorth {
    cosine: f32,
    relation: f32,
    is_own_voice: bool,
    curator: CuratorVersion,
}

impl EchoWorth {
    pub fn new(
        cosine: f32,
        relation: f32,
        is_own_voice: bool,
        curator: CuratorVersion,
    ) -> EchoWorth {
        EchoWorth {
            cosine,
            relation,
            is_own_voice,
            curator,
        }
    }

    pub fn cosine(&self) -> f32 {
        self.cosine
    }

    pub fn relation(&self) -> f32 {
        self.relation
    }

    pub fn is_own_voice(&self) -> bool {
        self.is_own_voice
    }

    pub fn curator(&self) -> &CuratorVersion {
        &self.curator
    }
}

// An echo as it is stored: a passage of its page, the one of an older page that it echoes, and whether its reader called it useful.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingEcho {
    trigger: EchoSide,
    matched: EchoSide,
    worth: EchoWorth,
    is_useful: bool,
}

impl StandingEcho {
    pub fn new(
        trigger: EchoSide,
        matched: EchoSide,
        worth: EchoWorth,
        is_useful: bool,
    ) -> StandingEcho {
        StandingEcho {
            trigger,
            matched,
            worth,
            is_useful,
        }
    }

    pub fn id(&self) -> EchoId {
        EchoId::new(self.trigger.id, self.matched.id)
    }

    pub fn day(&self) -> Day {
        self.trigger.day
    }

    pub fn match_day(&self) -> Day {
        self.matched.day
    }

    pub fn trigger(&self) -> &Passage {
        &self.trigger.passage
    }

    // The older page's words.
    pub fn quote(&self) -> &Passage {
        &self.matched.passage
    }

    // Its two texts as a dismissal of it would keep them.
    pub fn texts(&self) -> Dismissal {
        Dismissal::new(
            Identity::new(self.trigger.passage.text()).hash(),
            Identity::new(self.matched.passage.text()).hash(),
        )
    }

    pub fn worth(&self) -> &EchoWorth {
        &self.worth
    }

    pub fn is_useful(&self) -> bool {
        self.is_useful
    }
}

// An echo as its reader is shown it, beside how the older page's words arrived.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedEcho {
    echo: StandingEcho,
    source: Source,
    occurrence: Option<usize>,
}

impl ListedEcho {
    // None where the older page says the quote no longer: what a person took out of a page is shown nowhere.
    pub fn new(echo: StandingEcho, older_page: &Document) -> Option<ListedEcho> {
        let quote = echo.quote();
        let places: Vec<usize> =
            older_page.body().match_indices(quote.text()).map(|(at, _)| at).collect();
        if places.is_empty() {
            return None;
        }

        Some(ListedEcho {
            occurrence: places.iter().position(|at| *at == quote.start()),
            source: older_page.source(),
            echo,
        })
    }

    pub fn echo(&self) -> &StandingEcho {
        &self.echo
    }

    pub fn source(&self) -> Source {
        self.source
    }

    // Which of the places where the page says the quote is meant, from 0, or none where an edit moved it from where it was cut.
    pub fn occurrence(&self) -> Option<usize> {
        self.occurrence
    }
}

// A page's echoes, the newest day they reach back to first.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedPage {
    day: Day,
    echoes: Vec<ListedEcho>,
}

impl ListedPage {
    pub fn new(day: Day, listed: Vec<ListedEcho>) -> ListedPage {
        let mut echoes = listed;
        echoes.sort_by_key(|listed| {
            let echo = &listed.echo;
            (
                Reverse(echo.match_day()),
                echo.trigger().start(),
                echo.quote().start(),
            )
        });

        ListedPage { day, echoes }
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn echoes(&self) -> &[ListedEcho] {
        &self.echoes
    }

    pub fn into_echoes(self) -> Vec<ListedEcho> {
        self.echoes
    }
}

// The echoes their reader has not waved apart, by the day of the older page each quotes, until that page tells its place.
#[derive(Debug)]
pub struct UnplacedEchoes {
    by_match_day: BTreeMap<Day, Vec<StandingEcho>>,
}

impl UnplacedEchoes {
    pub fn new(standing: Vec<StandingEcho>, dismissals: &HashSet<Dismissal>) -> UnplacedEchoes {
        let mut by_match_day: BTreeMap<Day, Vec<StandingEcho>> = BTreeMap::new();
        for echo in standing {
            if !dismissals.contains(&echo.texts()) {
                by_match_day.entry(echo.match_day()).or_default().push(echo);
            }
        }

        UnplacedEchoes { by_match_day }
    }

    pub fn match_days(&self) -> Vec<Day> {
        self.by_match_day.keys().copied().collect()
    }

    // Takes out those that quote these pages, as they stand now, each with its place.
    pub fn place(&mut self, older_pages: &HashMap<Day, Document>) -> Vec<ListedEcho> {
        let mut placed = Vec::new();
        for (day, older_page) in older_pages {
            let quoting = self.by_match_day.remove(day).unwrap_or_default();
            placed.extend(quoting.into_iter().filter_map(|echo| ListedEcho::new(echo, older_page)));
        }

        placed
    }
}

// The pages of a journal that have echoes to show, the newest first, and how many pages of it hold writing.
#[derive(Clone, Debug, PartialEq)]
pub struct EchoList {
    pages: Vec<ListedPage>,
    written_count: usize,
}

impl EchoList {
    // Echoes in one list, those of the newest pages. Whoever has more asks for the older ones by their days.
    pub const MOST_ECHOES: usize = 5_000;

    pub fn new(listed: Vec<ListedEcho>, written_count: usize) -> EchoList {
        let mut by_day: BTreeMap<Reverse<Day>, Vec<ListedEcho>> = BTreeMap::new();
        for listed in listed {
            by_day.entry(Reverse(listed.echo.day())).or_default().push(listed);
        }

        let pages = by_day.into_iter().map(|(Reverse(day), echoes)| ListedPage::new(day, echoes));
        EchoList {
            pages: pages.collect(),
            written_count,
        }
    }

    pub fn pages(&self) -> &[ListedPage] {
        &self.pages
    }

    pub fn into_pages(self) -> Vec<ListedPage> {
        self.pages
    }

    pub fn written_count(&self) -> usize {
        self.written_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // An echo between a passage of this page and the words that began at this byte of an older one.
    fn echo(day: &str, trigger: &str, match_day: &str, start: usize, words: &str) -> StandingEcho {
        let side = |id: i64, day: &str, start: usize, words: &str| {
            let passage = Passage::new(start, words.to_owned());
            EchoSide::new(PassageId::new(id), Day::new(day).unwrap(), passage)
        };

        StandingEcho::new(
            side(20, day, 0, trigger),
            side(10, match_day, start, words),
            EchoWorth::new(0.5, 0.75, true, CuratorVersion::new("served")),
            false,
        )
    }

    fn told(list: &EchoList) -> Vec<String> {
        let echoes = list.pages().iter().flat_map(|page| {
            page.echoes().iter().map(|listed| {
                format!(
                    "{} -> {} {} {:?}",
                    page.day().text(),
                    listed.echo().match_day().text(),
                    listed.echo().quote().text(),
                    listed.occurrence()
                )
            })
        });

        echoes.collect()
    }

    // The list over older pages of these bodies, which are read one after another.
    fn list(
        standing: Vec<StandingEcho>,
        dismissals: &HashSet<Dismissal>,
        bodies: &[(&str, &str)],
    ) -> EchoList {
        let mut unplaced = UnplacedEchoes::new(standing, dismissals);
        let mut listed = Vec::new();
        for (day, body) in bodies {
            let document = Document::new(body.to_string(), Source::Typed);
            let older_pages = HashMap::from([(Day::new(day).unwrap(), document)]);
            listed.extend(unplaced.place(&older_pages));
        }

        EchoList::new(listed, bodies.len() + 1)
    }

    #[test]
    fn the_newest_page_is_listed_first_and_of_each_the_newest_day_it_reaches_back_to() {
        let standing = vec![
            echo("2026-09-01", "small task", "2026-01-01", 0, "big task"),
            echo("2026-10-01", "last task", "2026-01-01", 0, "big task"),
            echo("2026-10-01", "last task", "2026-09-01", 0, "small task"),
        ];
        let bodies = [("2026-01-01", "big task"), ("2026-09-01", "small task")];

        let list = list(standing, &HashSet::new(), &bodies);

        assert_eq!(
            told(&list),
            [
                "2026-10-01 -> 2026-09-01 small task Some(0)",
                "2026-10-01 -> 2026-01-01 big task Some(0)",
                "2026-09-01 -> 2026-01-01 big task Some(0)",
            ]
        );
        assert_eq!(list.written_count(), 3);
    }

    #[test]
    fn a_quote_is_placed_among_its_repeats_and_one_the_older_page_says_no_longer_is_not_listed() {
        let quoted = |start: usize| {
            let standing = vec![echo(
                "2026-10-01",
                "last task",
                "2026-01-01",
                start,
                "ab ab",
            )];
            let bodies = ["ab ab, ab ab ab ab", "so ab ab", "ab, ab"];
            bodies.map(|body| {
                let list = list(standing.clone(), &HashSet::new(), &[("2026-01-01", body)]);
                list.pages().first().map(|page| page.echoes()[0].occurrence())
            })
        };

        assert_eq!(quoted(0), [Some(Some(0)), Some(None), None]);
        assert_eq!(quoted(7), [Some(Some(1)), Some(None), None]);
        assert_eq!(quoted(13), [Some(Some(2)), Some(None), None]);
        assert_eq!(quoted(10), [Some(None), Some(None), None]);
    }

    // By what they say: a page cut again gives the same words another passage.
    #[test]
    fn two_texts_the_reader_waved_apart_are_listed_no_more_and_neither_is_a_day_without_a_page() {
        let standing = vec![
            echo("2026-10-01", "last task", "2026-01-01", 0, "big task"),
            echo("2026-10-01", "last task", "2026-02-01", 0, "small task"),
            echo("2026-10-01", "last task", "2026-03-01", 0, "red task"),
        ];
        let bodies = [("2026-01-01", "big task"), ("2026-02-01", "small task")];
        let hash = |text: &str| Identity::new(text).hash();
        let dismissals = HashSet::from([Dismissal::new(hash("last  task"), hash("big task"))]);

        let list = list(standing, &dismissals, &bodies);

        assert_eq!(told(&list), ["2026-10-01 -> 2026-02-01 small task Some(0)"]);
    }
}
