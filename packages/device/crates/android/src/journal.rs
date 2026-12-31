use std::sync::Arc;

use device_app::entry::Entry;
use device_app::journal::TypedPage;
use device_app::report::CallName;
use device_app::turn::{Answer, End, Turn};
use device_journal::earlier::EarlierPages;
use device_journal::room::{Room, Tonight};
use device_kit::acts::Held;
use product_journal::day::Day;
use product_journal::errors::{Breach, Violation};
use product_journal::page::Page;

use crate::device::Device;
use crate::turn::{FailureOut, TurnOut};

#[uniffi::export]
impl Device {
    pub fn journal(&self) -> JournalReadOut {
        let (room, read) = self.0.journal_room();
        let (offers_keep, asked) =
            room.as_ref().map_or((false, Turn::default()), |room| self.0.offers_keep(room));
        let (shows_ink, looked) =
            room.as_ref().map_or((false, Turn::default()), |room| self.0.shows_ink(room));

        JournalReadOut {
            room: room.map(|room| Arc::new(HeldJournal(room))),
            offers_keep,
            shows_ink,
            turn: TurnOut::from(&read.followed_by(asked).followed_by(looked)),
        }
    }

    // The person sent away the offer to keep these pages in an account.
    pub fn decline_keep(&self, room: Arc<HeldJournal>) -> TurnOut {
        TurnOut::from(&self.0.decline_keep(&room.0))
    }

    // The ink note stands before the person.
    pub fn keep_ink_shown(&self) -> TurnOut {
        TurnOut::from(&self.0.keep_ink_shown())
    }

    // Whether the phone shows its first echoes now, which is so once.
    pub fn introduce_echoes(&self) -> FirstEchoesOut {
        let (are_first, turn) = self.0.introduce_echoes();

        FirstEchoesOut {
            are_first,
            turn: TurnOut::from(&turn),
        }
    }

    // The words as they were typed, over those the field held before them.
    pub fn save_page(
        &self,
        room: Arc<HeldJournal>,
        day: String,
        words: String,
        typed_over: String,
    ) -> JournalAnswerOut {
        JournalAnswerOut::on_day("journal.save_page", &day, |day| {
            self.0.save_page(&room.0, TypedPage::new(day, &words, &typed_over))
        })
    }

    pub fn delete_page(&self, room: Arc<HeldJournal>, day: String) -> JournalAnswerOut {
        JournalAnswerOut::on_day("journal.delete_page", &day, |day| {
            self.0.delete_page(&room.0, day)
        })
    }
}

#[uniffi::export]
pub fn max_page_bytes() -> u32 {
    Page::MAX_BODY_BYTES as u32
}

#[derive(uniffi::Record)]
#[uniffi(name = "JournalRead")]
pub struct JournalReadOut {
    // None where the journal could not be read.
    pub room: Option<Arc<HeldJournal>>,
    // Whether to offer an account that keeps its pages.
    pub offers_keep: bool,
    // Whether a page that is opened now says how to begin.
    pub shows_ink: bool,
    pub turn: TurnOut,
}

#[derive(uniffi::Record)]
#[uniffi(name = "FirstEchoes")]
pub struct FirstEchoesOut {
    pub are_first: bool,
    pub turn: TurnOut,
}

// The journal as it stood at one moment. It never changes: after a change another one is read.
#[derive(uniffi::Object)]
pub struct HeldJournal(pub(crate) Held<Room>);

#[uniffi::export]
impl HeldJournal {
    // None for a text that is no day.
    pub fn tonight(&self, today: String) -> Result<Option<TonightOut>, FailureOut> {
        FailureOut::or_read("journal.tonight", || {
            let today = Day::new(&today).ok()?;

            Some(TonightOut::from(&self.0.shown().tonight(today)))
        })
    }

    pub fn earlier(&self, today: String) -> Result<Option<Arc<HeldPages>>, FailureOut> {
        FailureOut::or_read("journal.earlier", || {
            let today = Day::new(&today).ok()?;

            Some(Arc::new(HeldPages(self.0.shown().earlier(today))))
        })
    }

    // The days with words that the account did not take, so this phone alone keeps them.
    pub fn refused_days(&self) -> Result<Vec<String>, FailureOut> {
        FailureOut::or_read("journal.refused_days", || {
            self.0.shown().refused_days().iter().map(|day| day.text()).collect()
        })
    }

    pub fn page(&self, day: String) -> Result<Option<PageOut>, FailureOut> {
        FailureOut::or_read("journal.page", || {
            let day = Day::new(&day).ok()?;

            Some(PageOut::from(&self.0.shown().page(day)))
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeldPage")]
pub struct PageOut {
    pub day: String,
    pub words: String,
}

impl From<&Page> for PageOut {
    fn from(page: &Page) -> Self {
        PageOut {
            day: page.day().text(),
            words: page.document().body().to_owned(),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeldTonight")]
pub struct TonightOut {
    pub page: PageOut,
    pub offers_placeholder: bool,
    pub is_first_open: bool,
}

impl From<&Tonight> for TonightOut {
    fn from(tonight: &Tonight) -> Self {
        TonightOut {
            page: PageOut::from(tonight.page()),
            offers_placeholder: tonight.offers_placeholder(),
            is_first_open: tonight.is_first_open(),
        }
    }
}

// The written pages before a day, read in windows.
#[derive(uniffi::Object)]
pub struct HeldPages(EarlierPages);

#[uniffi::export]
impl HeldPages {
    pub fn count(&self) -> Result<u32, FailureOut> {
        FailureOut::or_read("journal.count", || self.0.count() as u32)
    }

    pub fn window(&self, first: u32, count: u32) -> Result<Vec<PageOut>, FailureOut> {
        FailureOut::or_read("journal.window", || {
            self.0.window(first as usize, count as usize).iter().map(PageOut::from).collect()
        })
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "JournalEnd")]
pub enum JournalEndOut {
    Done,
    // With another device's words in it, or by itself, the page is longer than a page may be.
    TooLong,
    NotWritten,
    // Whether it was written shows once the journal is read again.
    NotKnown,
}

impl From<&End<Violation>> for JournalEndOut {
    fn from(end: &End<Violation>) -> Self {
        match end {
            End::Done(()) => JournalEndOut::Done,
            End::Refused(violation) => match violation.breach() {
                Breach::TooLong { .. } => JournalEndOut::TooLong,
                Breach::Nul | Breach::Below { .. } | Breach::Above { .. } | Breach::NotOneOf => {
                    JournalEndOut::NotWritten
                }
            },
            End::NotWritten => JournalEndOut::NotWritten,
            End::NotKnown => JournalEndOut::NotKnown,
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "JournalAnswer")]
pub struct JournalAnswerOut {
    pub end: JournalEndOut,
    pub turn: TurnOut,
}

impl JournalAnswerOut {
    // The app makes every day it names from one, so a text that is none is a mistake of its own.
    fn on_day(
        call: &'static str,
        day: &str,
        act: impl FnOnce(Day) -> Answer<Violation>,
    ) -> JournalAnswerOut {
        let answered = Entry::new().run(CallName::new(call), || {
            Day::new(day).map(|day| JournalAnswerOut::from(&act(day)))
        });
        let turn = match answered {
            Ok(Ok(answer)) => return answer,
            Ok(Err(_)) => Turn::default(),
            Err(report) => Turn::default().with_report(report),
        };

        JournalAnswerOut {
            end: JournalEndOut::NotWritten,
            turn: TurnOut::from(&turn),
        }
    }
}

impl From<&Answer<Violation>> for JournalAnswerOut {
    fn from(answer: &Answer<Violation>) -> Self {
        JournalAnswerOut {
            end: JournalEndOut::from(answer.end()),
            turn: TurnOut::from(answer.turn()),
        }
    }
}
