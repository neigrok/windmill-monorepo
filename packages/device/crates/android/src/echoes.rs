use std::sync::Arc;

use device_account::account_call::AccountAnswer;
use device_journal::echo_call::EchoCall;
use device_journal::echoes::{EchoOrigin, Echoes, ShownEcho};
use product_journal::day::Day;
use product_journal::errors::DayError;

use crate::account_doors::CallMethodOut;
use crate::events::{ApiFailure, ApiOperation};
use crate::journal::HeldJournal;
use crate::turn::FailureOut;

#[uniffi::export]
impl HeldJournal {
    // None are known yet, and there is nothing to look for them in where nobody is signed in.
    pub fn no_echoes(&self) -> Result<Option<Arc<HeldEchoes>>, FailureOut> {
        FailureOut::or_read("journal.no_echoes", || {
            Echoes::new(&self.0).map(|echoes| Arc::new(HeldEchoes(echoes)))
        })
    }

    // Those on a page that this journal still says the words of, the newest first.
    pub fn echoes(&self, day: String, known: &HeldEchoes) -> Result<Vec<EchoOut>, FailureOut> {
        FailureOut::or_read("journal.echoes", || {
            let Ok(day) = Day::new(&day) else {
                return vec![];
            };

            known.0.shown(day, &self.0).iter().map(EchoOut::from).collect()
        })
    }
}

// The echoes the service has found in the journal of one account. They never change: an answer makes them anew.
#[derive(uniffi::Object)]
pub struct HeldEchoes(Echoes);

#[uniffi::export]
impl HeldEchoes {
    // Whose credential every call carries.
    pub fn account(&self) -> String {
        self.0.account().as_str().to_owned()
    }

    // What the service answered to a call, or none of either where no answer came.
    pub fn hear(
        &self,
        call: EchoCallIn,
        status: Option<u16>,
        body: Vec<u8>,
    ) -> Result<HeardEchoesOut, FailureOut> {
        FailureOut::or_read("journal.hear_echoes", || {
            let call = EchoCall::try_from(call).ok();
            let after =
                call.zip(status).and_then(|(call, status)| self.0.after(call, status, &body));

            let answer = AccountAnswer::new(status.map(|status| (status, body.as_slice())));
            HeardEchoesOut {
                failure: after.is_none().then(|| ApiFailure::from(answer.fault())),
                echoes: after.map(|echoes| Arc::new(HeldEchoes(echoes))),
            }
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardEchoes")]
pub struct HeardEchoesOut {
    // None where the service did not do what was asked. What was known before stands.
    pub echoes: Option<Arc<HeldEchoes>>,
    pub failure: Option<ApiFailure>,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "EchoCall")]
pub enum EchoCallIn {
    ReadAll { through: String },
    ReadPage { day: String },
    Open { page: String, earlier: String },
    MarkUseful { page: String, earlier: String },
    Dismiss { page: String },
}

impl TryFrom<EchoCallIn> for EchoCall {
    type Error = DayError;

    fn try_from(call: EchoCallIn) -> Result<Self, DayError> {
        Ok(match call {
            EchoCallIn::ReadAll { through } => EchoCall::ReadAll {
                through: Day::new(&through)?,
            },
            EchoCallIn::ReadPage { day } => EchoCall::ReadPage(Day::new(&day)?),
            EchoCallIn::Open { page, earlier } => EchoCall::Open {
                page: Day::new(&page)?,
                earlier: Day::new(&earlier)?,
            },
            EchoCallIn::MarkUseful { page, earlier } => EchoCall::MarkUseful {
                page: Day::new(&page)?,
                earlier: Day::new(&earlier)?,
            },
            EchoCallIn::Dismiss { page } => EchoCall::Dismiss {
                page: Day::new(&page)?,
            },
        })
    }
}

// How a call goes over the line, and the name it is told under where it fails.
#[derive(uniffi::Record)]
#[uniffi(name = "EchoRequest")]
pub struct EchoRequestOut {
    pub method: CallMethodOut,
    pub path: String,
    pub operation: ApiOperation,
}

// None for a text that is no day.
#[uniffi::export]
pub fn echo_request(call: EchoCallIn) -> Option<EchoRequestOut> {
    let call = EchoCall::try_from(call).ok()?;
    let (method, operation) = if call.is_reading() {
        (CallMethodOut::Get, ApiOperation::ReadEchoes)
    } else {
        (CallMethodOut::Post, ApiOperation::MarkEchoes)
    };

    Some(EchoRequestOut {
        method,
        path: call.path(),
        operation,
    })
}

// Words of an earlier page that a later one echoes, and where in that page they stand, in units of UTF-16.
#[derive(uniffi::Record)]
#[uniffi(name = "Echo")]
pub struct EchoOut {
    pub day: String,
    pub words: String,
    pub start: u32,
    pub end: u32,
    pub origin: EchoOriginOut,
    pub is_useful: bool,
}

impl From<&ShownEcho<'_>> for EchoOut {
    fn from(shown: &ShownEcho<'_>) -> Self {
        let echo = shown.echo();
        let place = shown.place();

        EchoOut {
            day: echo.day().text(),
            words: echo.quote().words().to_owned(),
            start: place.start as u32,
            end: place.end as u32,
            origin: match echo.origin() {
                EchoOrigin::Typed => EchoOriginOut::Typed,
                EchoOrigin::Spoken => EchoOriginOut::Spoken,
                EchoOrigin::Copied => EchoOriginOut::Copied,
            },
            is_useful: echo.is_useful(),
        }
    }
}

// How the words came into the journal.
#[derive(uniffi::Enum)]
#[uniffi(name = "EchoOrigin")]
pub enum EchoOriginOut {
    Typed,
    Spoken,
    // They are somebody else's.
    Copied,
}

#[cfg(test)]
mod tests {
    use device_journal::room::{Reach, Room};
    use device_kit::acts::Held;
    use product_journal::first_run::FirstRun;
    use product_journal::page::{Page, WrittenPage};
    use sync_core::id::{AccountId, ReplicaId};
    use sync_replica::model::replica_meta::Binding;
    use sync_replica::store::key::Handle;

    use super::*;

    fn journal(pages: &[(&str, &str)]) -> HeldJournal {
        let pages = pages.iter().map(|(day, body)| {
            let written = WrittenPage {
                body: Some((*body).to_owned()),
                ..WrittenPage::default()
            };
            Page::new(Day::new(day).unwrap(), written).unwrap()
        });
        let room = Room::new(pages.collect(), FirstRun::default(), Reach::Whole);

        let replica = ReplicaId::new("rp_00000000000000000000000000000001").unwrap();
        let account = AccountId::new("John Doe").unwrap();
        let binding = Binding::new(Handle::new(&replica), Some(account));
        HeldJournal(Held::new(Some(binding), room))
    }

    fn read_all() -> EchoCallIn {
        EchoCallIn::ReadAll {
            through: "2026-10-04".to_owned(),
        }
    }

    #[test]
    fn an_echo_crosses_with_its_words_and_their_place() {
        let journal = journal(&[("2026-10-04", "Tonight"), ("2026-09-30", "🌱 Big task")]);
        let none = journal.no_echoes().unwrap().unwrap();
        assert_eq!(none.account(), "John Doe");

        let list = r#"{"pages":[{"day":"2026-10-04","matches":[{"day":"2026-09-30","text":"Big task",
            "isSelf":false,"source":"typed","useful":true,"occurrenceHint":0}]}],"pagesWritten":20,"floorWaived":false}"#;
        let heard = none.hear(read_all(), Some(200), list.as_bytes().to_vec()).unwrap();
        assert!(heard.failure.is_none());

        let echoes = journal.echoes("2026-10-04".to_owned(), &heard.echoes.unwrap()).unwrap();
        let crossed: Vec<_> = echoes
            .iter()
            .map(|echo| (echo.day.as_str(), echo.words.as_str(), echo.start, echo.end))
            .collect();
        assert_eq!(crossed, [("2026-09-30", "Big task", 3, 11)]);
        assert!(matches!(echoes[0].origin, EchoOriginOut::Copied));
        assert!(echoes[0].is_useful);
    }

    #[test]
    fn each_call_crosses_as_itself_and_only_what_a_person_did_is_posted() {
        let page = || "2026-10-04".to_owned();
        let earlier = || "2026-09-30".to_owned();
        let calls = [
            read_all(),
            EchoCallIn::ReadPage { day: page() },
            EchoCallIn::Open {
                page: page(),
                earlier: earlier(),
            },
            EchoCallIn::MarkUseful {
                page: page(),
                earlier: earlier(),
            },
            EchoCallIn::Dismiss { page: page() },
        ];

        let requests = calls.map(|call| {
            let request = echo_request(call).unwrap();
            let method = match request.method {
                CallMethodOut::Get => "GET",
                CallMethodOut::Post => "POST",
                CallMethodOut::Delete => "DELETE",
            };
            let is_mark = matches!(request.operation, ApiOperation::MarkEchoes);
            (format!("{method} {}", request.path), is_mark)
        });

        let expected = [
            ("GET /journal/v1/echoes?to=2026-10-04", false),
            (
                "GET /journal/v1/echoes?from=2026-10-04&to=2026-10-04",
                false,
            ),
            ("POST /journal/v1/echoes/2026-10-04/2026-09-30/opened", true),
            ("POST /journal/v1/echoes/2026-10-04/2026-09-30/useful", true),
            ("POST /journal/v1/echoes/2026-10-04/dismiss", true),
        ];
        assert_eq!(
            requests,
            expected.map(|(line, is_mark)| (line.to_owned(), is_mark))
        );
    }

    #[test]
    fn a_call_that_failed_says_how_and_leaves_what_was_known() {
        let none = journal(&[]).no_echoes().unwrap().unwrap();
        let heard = |status: Option<u16>, body: &str| {
            let heard = none.hear(read_all(), status, body.as_bytes().to_vec()).unwrap();
            assert!(heard.echoes.is_none());
            heard.failure.unwrap()
        };

        assert!(matches!(heard(None, ""), ApiFailure::Transport));
        assert!(matches!(heard(Some(503), "{}"), ApiFailure::Http));
        assert!(matches!(heard(Some(200), "<html>"), ApiFailure::Decode));
    }
}
