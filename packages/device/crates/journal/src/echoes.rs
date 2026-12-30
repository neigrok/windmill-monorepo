use std::ops::Range;

use device_kit::acts::Held;
use product_journal::day::Day;
use product_journal::document::Source;
use product_journal::quote::Quote;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_replica::model::replica_meta::Binding;

use crate::echo_call::EchoCall;
use crate::room::Room;

// How the words came into the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoOrigin {
    Typed,
    Spoken,
    // They are somebody else's.
    Copied,
}

// The words of an earlier page that a later one echoes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Echo {
    day: Day,
    quote: Quote,
    origin: EchoOrigin,
    is_useful: bool,
}

impl Echo {
    // The day whose page says them.
    pub fn day(&self) -> Day {
        self.day
    }

    pub fn quote(&self) -> &Quote {
        &self.quote
    }

    pub fn origin(&self) -> EchoOrigin {
        self.origin
    }

    pub fn is_useful(&self) -> bool {
        self.is_useful
    }

    fn parse(listed: &Json) -> Option<Echo> {
        let is_own = listed.get("isSelf")?.as_bool()?;
        let is_spoken = listed.get("source")?.as_str()? == Source::Spoken.name();
        let origin = match (is_own, is_spoken) {
            (true, true) => EchoOrigin::Spoken,
            (true, false) => EchoOrigin::Typed,
            (false, true | false) => EchoOrigin::Copied,
        };

        // It is left out where an edit has moved the words since they were cut.
        let hint = listed.get("occurrenceHint").and_then(Json::as_number);
        let occurrence = hint.and_then(|hint| hint.safe_integer());

        Some(Echo {
            day: Day::new(listed.get("day")?.as_str()?).ok()?,
            quote: Quote::new(listed.get("text")?.as_str()?.to_owned(), occurrence),
            origin,
            is_useful: listed.get("useful")?.as_bool()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EchoedPage {
    day: Day,
    echoes: Vec<Echo>,
}

impl EchoedPage {
    fn parse(listed: &Json) -> Option<EchoedPage> {
        let day = Day::new(listed.get("day")?.as_str()?).ok()?;
        let matches = listed.get("matches")?.as_array()?;
        let echoes: Option<Vec<Echo>> = matches.iter().map(Echo::parse).collect();

        // Each comes from an earlier day than the one before it, so no day is there twice.
        let mut echoes = echoes?;
        let mut before = day;
        echoes.retain(|echo| {
            let is_earlier = echo.day < before;
            before = before.min(echo.day);
            is_earlier
        });

        Some(EchoedPage { day, echoes })
    }
}

// The echoes the service has found in one account's journal. They are kept in memory alone, and never change: an answer of the service makes them anew.
#[derive(Debug, PartialEq, Eq)]
pub struct Echoes {
    account: AccountId,
    pages: Vec<EchoedPage>,
}

impl Echoes {
    // With fewer written pages than that there is too little to look back on.
    const WRITTEN_PAGES_NEEDED: i64 = 20;

    // None are known yet of this journal, and none are ever looked for in one without an account.
    pub fn new(room: &Held<Room>) -> Option<Echoes> {
        let account = room.binding()?.account()?;

        Some(Echoes {
            account: account.clone(),
            pages: vec![],
        })
    }

    // Whose credential every call carries.
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // The echoes once the service has answered a call, or none where it did not do what was asked.
    pub fn after(&self, call: EchoCall, status: u16, body: &[u8]) -> Option<Echoes> {
        if status != call.done_status() {
            return None;
        }

        let mut pages = self.pages.clone();
        match call {
            EchoCall::ReadAll { .. } => pages = Echoes::parse(body)?,
            EchoCall::ReadPage(day) => {
                pages.retain(|page| page.day != day);
                pages.extend(Echoes::parse(body)?);
            }
            EchoCall::Open { .. } => {}
            EchoCall::MarkUseful { page: day, earlier } => {
                let on_page = pages.iter_mut().filter(|page| page.day == day);
                for echo in on_page.flat_map(|page| &mut page.echoes) {
                    echo.is_useful |= echo.day == earlier;
                }
            }
            EchoCall::Dismiss { page: day } => pages.retain(|page| page.day != day),
        }

        Some(Echoes {
            account: self.account.clone(),
            pages,
        })
    }

    // Those on a page that this phone can show, the newest first: its own copy of each earlier page still says the words.
    pub fn shown(&self, day: Day, room: &Held<Room>) -> Vec<ShownEcho<'_>> {
        let is_theirs = room.binding().and_then(Binding::account) == Some(&self.account);
        let room = room.shown();
        let has_writing = room.written(day).is_some_and(|page| page.document().has_writing());
        if !is_theirs || !has_writing {
            return vec![];
        }

        let found = self.pages.iter().filter(|page| page.day == day).flat_map(|page| &page.echoes);
        let shown = found.filter_map(|echo| {
            let earlier = room.written(echo.day)?.document();
            let place = echo.quote.find_in(earlier)?;
            let units = |bytes: usize| earlier.body()[..bytes].encode_utf16().count();

            Some(ShownEcho {
                echo,
                place: units(place.start)..units(place.end),
            })
        });
        shown.collect()
    }

    fn parse(body: &[u8]) -> Option<Vec<EchoedPage>> {
        let list = Json::parse(body).ok()?;
        let written_count = list.get("pagesWritten")?.as_number()?.safe_integer()?;
        let is_floor_waived = list.get("floorWaived")?.as_bool()?;

        if written_count < Echoes::WRITTEN_PAGES_NEEDED && !is_floor_waived {
            return Some(vec![]);
        }

        list.get("pages")?.as_array()?.iter().map(EchoedPage::parse).collect()
    }
}

// An echo, and where its page says it.
#[derive(Debug, PartialEq, Eq)]
pub struct ShownEcho<'e> {
    echo: &'e Echo,
    place: Range<usize>,
}

impl ShownEcho<'_> {
    pub fn echo(&self) -> &Echo {
        self.echo
    }

    // In units of UTF-16, as Kotlin counts a text.
    pub fn place(&self) -> Range<usize> {
        self.place.clone()
    }
}

#[cfg(test)]
mod tests {
    use product_journal::first_run::FirstRun;
    use product_journal::page::{Page, WrittenPage};
    use sync_core::id::ReplicaId;
    use sync_replica::store::key::Handle;

    use super::*;
    use crate::room::Reach;

    fn day(text: &str) -> Day {
        Day::new(text).unwrap()
    }

    fn room(account: Option<&str>, pages: &[(&str, &str)]) -> Held<Room> {
        let pages = pages.iter().map(|(of_day, body)| {
            let written = WrittenPage {
                body: Some((*body).to_owned()),
                ..WrittenPage::default()
            };
            Page::new(day(of_day), written).unwrap()
        });
        let room = Room::new(pages.collect(), FirstRun::default(), Reach::Whole);

        let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let account = account.map(|name| AccountId::new(name).unwrap());
        Held::new(Some(Binding::new(Handle::new(&replica), account)), room)
    }

    fn page(of_day: &str, echoes: &[(&str, &str)]) -> String {
        let listed = echoes.iter().map(|(of_day, words)| {
            format!(
                r#"{{"day":"{of_day}","text":"{words}","isSelf":true,"source":"typed","useful":false,"occurrenceHint":0}}"#
            )
        });
        let listed: Vec<String> = listed.collect();

        format!(r#"{{"day":"{of_day}","matches":[{}]}}"#, listed.join(","))
    }

    fn list(pages: &[String]) -> String {
        let pages = pages.join(",");
        format!(r#"{{"pages":[{pages}],"pagesWritten":20,"floorWaived":false}}"#)
    }

    fn read_all(room: &Held<Room>, list: &str) -> Option<Echoes> {
        let through = day("2026-10-04");
        Echoes::new(room).unwrap().after(EchoCall::ReadAll { through }, 200, list.as_bytes())
    }

    fn shown(echoes: &Echoes, on: &str, room: &Held<Room>) -> Vec<(String, String, Range<usize>)> {
        let shown = echoes.shown(day(on), room);
        let told = shown.iter().map(|shown| {
            let echo = shown.echo();
            (
                echo.day().text(),
                echo.quote().words().to_owned(),
                shown.place(),
            )
        });
        told.collect()
    }

    #[test]
    fn an_echo_is_shown_once_its_earlier_page_is_here_and_only_while_that_says_the_words() {
        let arriving = room(Some("John Doe"), &[("2026-10-04", "Tonight")]);
        let echoed = page("2026-10-04", &[("2026-09-30", "Big task")]);
        let echoes = read_all(&arriving, &list(&[echoed])).unwrap();
        assert_eq!(shown(&echoes, "2026-10-04", &arriving), []);

        let without_the_words = [("2026-10-04", "Tonight"), ("2026-09-30", "Small task")];
        let arrived = room(Some("John Doe"), &without_the_words);
        assert_eq!(shown(&echoes, "2026-10-04", &arrived), []);

        let whole = [("2026-10-04", "Tonight"), ("2026-09-30", "🌱 Big task")];
        let arrived = room(Some("John Doe"), &whole);
        let expected = ("2026-09-30".to_owned(), "Big task".to_owned(), 3..11);
        assert_eq!(shown(&echoes, "2026-10-04", &arrived), [expected]);

        let emptied = [("2026-10-04", " \n"), ("2026-09-30", "🌱 Big task")];
        let emptied = room(Some("John Doe"), &emptied);
        assert_eq!(shown(&echoes, "2026-10-04", &emptied), []);
    }

    #[test]
    fn where_no_place_is_named_the_first_one_that_says_the_words_is_meant() {
        let pages = [
            ("2026-10-04", "Tonight"),
            ("2026-10-03", "Big task, Big task"),
            ("2026-10-02", "Big task, Big task"),
        ];
        let room = room(Some("John Doe"), &pages);

        let echo = |of_day: &str, hint: &str| {
            format!(
                r#"{{"day":"{of_day}","text":"Big task","isSelf":true,"source":"typed","useful":false{hint}}}"#
            )
        };
        let named = echo("2026-10-03", r#","occurrenceHint":1"#);
        let unnamed = echo("2026-10-02", "");
        let echoed = format!(r#"{{"day":"2026-10-04","matches":[{named},{unnamed}]}}"#);
        let echoes = read_all(&room, &list(&[echoed])).unwrap();

        let places: Vec<Range<usize>> =
            echoes.shown(day("2026-10-04"), &room).iter().map(ShownEcho::place).collect();
        assert_eq!(places, [10..18, 0..8]);
    }

    #[test]
    fn echoes_are_shown_in_the_journal_of_their_own_account_alone() {
        let pages = [("2026-10-04", "Tonight"), ("2026-09-30", "Big task")];
        let theirs = room(Some("John Doe"), &pages);
        let echoed = page("2026-10-04", &[("2026-09-30", "Big task")]);
        let echoes = read_all(&theirs, &list(&[echoed])).unwrap();

        assert_eq!(echoes.account().as_str(), "John Doe");
        assert_eq!(shown(&echoes, "2026-10-04", &theirs).len(), 1);

        let another = room(Some("Jane Doe"), &pages);
        assert_eq!(shown(&echoes, "2026-10-04", &another), []);

        let signed_out = room(None, &pages);
        assert_eq!(shown(&echoes, "2026-10-04", &signed_out), []);
        assert_eq!(Echoes::new(&signed_out), None);
    }

    #[test]
    fn echoes_wait_for_twenty_written_pages_unless_that_is_waived() {
        let pages = [("2026-10-04", "Tonight"), ("2026-09-30", "Big task")];
        let room = room(Some("John Doe"), &pages);
        let echoed = page("2026-10-04", &[("2026-09-30", "Big task")]);

        let shown_count = |written_count: usize, is_waived: bool| {
            let list = format!(
                r#"{{"pages":[{echoed}],"pagesWritten":{written_count},"floorWaived":{is_waived}}}"#
            );
            shown(&read_all(&room, &list).unwrap(), "2026-10-04", &room).len()
        };
        assert_eq!(shown_count(19, false), 0);
        assert_eq!(shown_count(19, true), 1);
        assert_eq!(shown_count(20, false), 1);
    }

    #[test]
    fn a_page_read_by_itself_leaves_the_others_and_so_does_a_word_on_it() {
        let pages = [
            ("2026-10-04", "Tonight"),
            ("2026-10-03", "Small task"),
            ("2026-09-30", "Big task"),
            ("2026-09-29", "Big task"),
        ];
        let room = room(Some("John Doe"), &pages);
        let tonight = day("2026-10-04");
        let yesterday = page("2026-10-03", &[("2026-09-30", "Big task")]);
        let first = page("2026-10-04", &[("2026-09-30", "Big task")]);
        let read = read_all(&room, &list(&[first, yesterday])).unwrap();

        let both = [("2026-09-30", "Big task"), ("2026-09-29", "Big task")];
        let again = list(&[page("2026-10-04", &both)]);
        let read = read.after(EchoCall::ReadPage(tonight), 200, again.as_bytes()).unwrap();

        let marks = |echoes: &Echoes, on: &str| -> Vec<(String, bool)> {
            let shown = echoes.shown(day(on), &room);
            shown.iter().map(|shown| (shown.echo.day.text(), shown.echo.is_useful)).collect()
        };
        let earliest = ("2026-09-29".to_owned(), false);
        let unmarked = [("2026-09-30".to_owned(), false), earliest.clone()];
        assert_eq!(marks(&read, "2026-10-04"), unmarked);
        assert_eq!(marks(&read, "2026-10-03"), unmarked[..1]);

        let useful = EchoCall::MarkUseful {
            page: tonight,
            earlier: day("2026-09-30"),
        };
        let marked = read.after(useful, 204, b"").unwrap();
        let expected = [("2026-09-30".to_owned(), true), earliest];
        assert_eq!(marks(&marked, "2026-10-04"), expected);
        assert_eq!(marks(&marked, "2026-10-03"), unmarked[..1]);

        let dismissed = marked.after(EchoCall::Dismiss { page: tonight }, 204, b"").unwrap();
        assert_eq!(marks(&dismissed, "2026-10-04"), []);
        assert_eq!(marks(&dismissed, "2026-10-03"), unmarked[..1]);

        let emptied = list(&[]);
        let emptied = marked.after(EchoCall::ReadPage(tonight), 200, emptied.as_bytes()).unwrap();
        assert_eq!(marks(&emptied, "2026-10-04"), []);
        assert_eq!(marks(&emptied, "2026-10-03"), unmarked[..1]);
    }

    #[test]
    fn a_list_of_all_takes_the_place_of_what_was_known_and_a_word_on_one_echo_leaves_the_others() {
        let pages = [
            ("2026-10-04", "Tonight"),
            ("2026-10-03", "Small task"),
            ("2026-09-30", "Big task"),
            ("2026-09-29", "Big task"),
        ];
        let room = room(Some("John Doe"), &pages);
        let both = [("2026-09-30", "Big task"), ("2026-09-29", "Big task")];
        let tonight = day("2026-10-04");
        let read = read_all(&room, &list(&[page("2026-10-04", &both)])).unwrap();

        let mark = |echoes: &Echoes, earlier: &str| {
            let earlier = day(earlier);
            let useful = EchoCall::MarkUseful {
                page: tonight,
                earlier,
            };
            echoes.after(useful, 204, b"").unwrap()
        };
        let marked = mark(&mark(&read, "2026-09-30"), "2026-09-29");
        let marks: Vec<bool> =
            marked.shown(tonight, &room).iter().map(|shown| shown.echo.is_useful).collect();
        assert_eq!(marks, [true, true]);

        let through = EchoCall::ReadAll { through: tonight };
        let yesterday = list(&[page("2026-10-03", &both[..1])]);
        let anew = marked.after(through, 200, yesterday.as_bytes()).unwrap();
        assert_eq!(shown(&anew, "2026-10-04", &room), []);
        let expected = ("2026-09-30".to_owned(), "Big task".to_owned(), 0..8);
        assert_eq!(shown(&anew, "2026-10-03", &room), [expected]);
    }

    #[test]
    fn an_answer_that_did_not_do_what_was_asked_makes_no_echoes() {
        let room = room(Some("John Doe"), &[]);
        let none = Echoes::new(&room).unwrap();
        let through = day("2026-10-04");
        let all = EchoCall::ReadAll { through };
        let whole = list(&[]);

        assert_eq!(
            none.after(all, 200, whole.as_bytes()),
            Some(Echoes::new(&room).unwrap())
        );
        assert_eq!(none.after(all, 503, whole.as_bytes()), None);
        assert_eq!(none.after(all, 200, b"<html>"), None);
        assert_eq!(none.after(all, 200, br#"{"pages":[]}"#), None);

        let unread = list(&[r#"{"day":"2026-10-04","matches":[{"day":"yesterday"}]}"#.to_owned()]);
        assert_eq!(none.after(all, 200, unread.as_bytes()), None);

        let dismissal = EchoCall::Dismiss { page: through };
        assert_eq!(none.after(dismissal, 401, b""), None);
    }

    #[test]
    fn a_day_is_echoed_once_by_a_later_one_and_says_how_its_words_came_in() {
        let room = room(Some("John Doe"), &[]);
        let echo = |of_day: &str, is_own: bool, source: &str| {
            format!(
                r#"{{"day":"{of_day}","text":"Big task","isSelf":{is_own},"source":"{source}","useful":false}}"#
            )
        };
        let listed = [
            echo("2026-10-04", true, "typed"),
            echo("2026-10-03", true, "typed"),
            echo("2026-10-03", true, "spoken"),
            echo("2026-10-02", true, "spoken"),
            echo("2026-10-01", false, "spoken"),
            echo("2026-10-02", false, "typed"),
            echo("2026-10-01", true, "typed"),
        ];
        let echoed = format!(r#"{{"day":"2026-10-04","matches":[{}]}}"#, listed.join(","));
        let echoes = read_all(&room, &list(&[echoed])).unwrap();

        let origins: Vec<(String, EchoOrigin)> =
            echoes.pages[0].echoes.iter().map(|echo| (echo.day.text(), echo.origin)).collect();
        let expected = [
            ("2026-10-03".to_owned(), EchoOrigin::Typed),
            ("2026-10-02".to_owned(), EchoOrigin::Spoken),
            ("2026-10-01".to_owned(), EchoOrigin::Copied),
        ];
        assert_eq!(origins, expected);
    }

    #[test]
    fn each_call_names_the_days_it_is_about() {
        let page = day("2026-10-04");
        let earlier = day("2026-09-30");

        let calls = [
            EchoCall::ReadAll { through: page },
            EchoCall::ReadPage(page),
            EchoCall::Open { page, earlier },
            EchoCall::MarkUseful { page, earlier },
            EchoCall::Dismiss { page },
        ];
        let expected = [
            "/journal/v1/echoes?to=2026-10-04",
            "/journal/v1/echoes?from=2026-10-04&to=2026-10-04",
            "/journal/v1/echoes/2026-10-04/2026-09-30/opened",
            "/journal/v1/echoes/2026-10-04/2026-09-30/useful",
            "/journal/v1/echoes/2026-10-04/dismiss",
        ];
        assert_eq!(calls.map(|call| call.request().path().to_owned()), expected);
    }
}
