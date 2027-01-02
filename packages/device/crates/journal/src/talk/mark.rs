use std::fmt;

use device_ai::ids::CallId;
use device_ai::words::Words;
use device_kit::day::EpochMillis;
use product_journal::day::Day;
use sync_core::digest::RowHash;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::number::Number;

// Which text a page held: the first eight bytes of its SHA-256. A short text could be guessed by it, so it is printed nowhere.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PageDigest(u64);

impl PageDigest {
    pub fn new(text: &str) -> PageDigest {
        let [first, _, _, _] = RowHash::sha256(text.as_bytes()).limbs();

        PageDigest(first)
    }

    pub fn from_text(text: &str) -> Option<PageDigest> {
        u64::from_str_radix(text, 16).ok().map(PageDigest)
    }

    fn text(self) -> String {
        format!("{:016x}", self.0)
    }
}

impl fmt::Debug for PageDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PageDigest")
    }
}

// One of a take's sessions as its mark keeps it: how much of the page is its words, and when it was last heard from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkedSession {
    call: CallId,
    bytes_saved: usize,
    heard_at: EpochMillis,
}

impl MarkedSession {
    pub fn new(call: CallId, saved: &Words, heard_at: EpochMillis) -> MarkedSession {
        MarkedSession {
            call,
            bytes_saved: saved.as_str().len(),
            heard_at,
        }
    }

    pub fn call(&self) -> &CallId {
        &self.call
    }

    pub fn bytes_saved(&self) -> usize {
        self.bytes_saved
    }

    pub fn heard_at(&self) -> EpochMillis {
        self.heard_at
    }
}

// A take as the phone keeps it beside its page, so that its words are found again when the app was ended in the middle of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeMark {
    // As it is written, since one that the calendar has not is today's never and so is cleared like any other day's.
    day: Box<str>,
    bytes_before: usize,
    page_digest: PageDigest,
    sessions: Vec<MarkedSession>,
}

impl TakeMark {
    pub const KEY: &'static str = "talkTake";

    pub fn new(
        day: Day,
        bytes_before: usize,
        page_digest: PageDigest,
        sessions: Vec<MarkedSession>,
    ) -> TakeMark {
        TakeMark {
            day: day.text().into(),
            bytes_before,
            page_digest,
            sessions,
        }
    }

    // None of a row that is no mark.
    pub fn from_row(row: &Json) -> Option<TakeMark> {
        let bytes = |json: &Json, name: &str| -> Option<usize> {
            json.get(name)?.as_number()?.safe_count()?.try_into().ok()
        };

        let sessions = row.get("sessions")?.as_array()?.iter().map(|session| {
            Some(MarkedSession {
                call: CallId::new(session.get("callId")?.as_str()?)?,
                bytes_saved: bytes(session, "bytesSaved")?,
                heard_at: EpochMillis::new(session.get("heardAt")?.as_number()?.safe_integer()?),
            })
        });
        Some(TakeMark {
            day: row.get("day")?.as_str()?.into(),
            bytes_before: bytes(row, "bytesBefore")?,
            page_digest: PageDigest::from_text(row.get("pageDigest")?.as_str()?)?,
            sessions: sessions.collect::<Option<Vec<MarkedSession>>>()?,
        })
    }

    pub fn to_row(&self) -> Json {
        let sessions = self.sessions.iter().map(|session| {
            ObjectBuilder::new()
                .str("callId", session.call.as_str())
                .count("bytesSaved", session.bytes_saved as u64)
                .json(
                    "heardAt",
                    Json::Number(Number::integer(session.heard_at.millis())),
                )
                .object()
        });

        ObjectBuilder::new()
            .str("day", &self.day)
            .count("bytesBefore", self.bytes_before as u64)
            .str("pageDigest", &self.page_digest.text())
            .json("sessions", Json::Array(sessions.collect()))
            .object()
    }

    // The same take after one more of its answers was written: another page, and other lengths in it.
    pub fn with_page(&self, page: &str, parts: &[Words]) -> TakeMark {
        let sessions = self.sessions.iter().zip(parts).map(|(session, part)| {
            MarkedSession::new(session.call.clone(), part, session.heard_at)
        });

        TakeMark {
            day: self.day.clone(),
            bytes_before: self.bytes_before,
            page_digest: PageDigest::new(page),
            sessions: sessions.collect(),
        }
    }

    pub fn is_on(&self, day: Day) -> bool {
        *self.day == day.text()
    }

    // How long the text before the take is, without the whitespace at its end.
    pub fn bytes_before(&self) -> usize {
        self.bytes_before
    }

    // Of the page as the take or its recovery last saved it.
    pub fn page_digest(&self) -> PageDigest {
        self.page_digest
    }

    // In the order they were made.
    pub fn sessions(&self) -> &[MarkedSession] {
        &self.sessions
    }

    // Whether it is of the same sessions, each last heard from at the same instant.
    pub fn names_same(&self, other: &TakeMark) -> bool {
        let named = |mark: &TakeMark| -> Vec<(CallId, EpochMillis)> {
            mark.sessions.iter().map(|session| (session.call.clone(), session.heard_at)).collect()
        };

        named(self) == named(other)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_row_is_a_mark_only_while_every_part_of_it_is_legible() {
        let row = json!({
            "day": "2026-10-04",
            "bytesBefore": 9,
            "pageDigest": "0613a7c564fd765d",
            "sessions": [{ "callId": "AAAAAAAAAAAAAAAAAAAAAA", "bytesSaved": 7, "heardAt": 1000 }],
        });
        let json = |row: &Value| Json::parse(row.to_string().as_bytes()).unwrap();
        let mark = TakeMark::from_row(&json(&row)).unwrap();
        assert_eq!(mark.to_row(), json(&row));

        let broken = [
            ("/day", json!(4)),
            ("/bytesBefore", json!(-9)),
            ("/pageDigest", json!("Up early")),
            ("/sessions", json!(null)),
            ("/sessions/0/callId", json!("A")),
            ("/sessions/0/bytesSaved", json!("7")),
            ("/sessions/0/heardAt", json!(null)),
        ];
        let marks = broken.map(|(place, part)| {
            let mut row = row.clone();
            *row.pointer_mut(place).unwrap() = part;
            TakeMark::from_row(&json(&row))
        });
        assert_eq!(marks, [const { None }; 7]);
    }
}
