use pages::claim::{Claim, ClaimId};
use pages::clock::{ClockPair, DocumentStamp};
use pages::day::Day;
use pages::document::{Body, Document, Rating, Source};
use pages::errors::{BodyTooLong, ClaimRefusal, ValueError};
use serde_json::Value;

// Where a case ends without an outcome: refused under a code of the wire's, or decided before a page's rules are asked.
#[derive(Debug, PartialEq)]
pub enum Stopped {
    Invalid,
    TooLarge,
    BeforeTheRules,
}

impl From<ValueError> for Stopped {
    fn from(_: ValueError) -> Stopped {
        Stopped::Invalid
    }
}

impl From<BodyTooLong> for Stopped {
    fn from(_: BodyTooLong) -> Stopped {
        Stopped::TooLarge
    }
}

impl From<ClaimRefusal> for Stopped {
    fn from(refusal: ClaimRefusal) -> Stopped {
        match refusal {
            ClaimRefusal::BodyTooLong(_) => Stopped::TooLarge,
            ClaimRefusal::ClockExhausted(_) => Stopped::Invalid,
        }
    }
}

pub enum Command {
    Save {
        day: Day,
        document: Document,
        stamp: DocumentStamp,
        over: Option<DocumentStamp>,
    },
    Claim {
        day: Day,
        claim: Claim,
    },
}

impl Command {
    pub fn new(args: &Value) -> Result<Command, Stopped> {
        let mood = rating(args.get("mood"))?;
        let energy = rating(args.get("energy"))?;
        let source = source(&args["source"])?;

        let day = Day::new(text(&args["day"])?)?;
        let body = Body::new(text(&args["body"])?.to_owned())?;
        let document = Document::new(body, mood, energy, source);

        match args.get("claimId") {
            Some(claim_id) => {
                let claim = Claim::new(ClaimId::new(text(claim_id)?)?, document);
                Ok(Command::Claim { day, claim })
            }
            None => {
                let stamp = stamp(&args["stamp"])?;
                let over = over(&args["over"])?;
                Ok(Command::Save {
                    day,
                    document,
                    stamp,
                    over,
                })
            }
        }
    }
}

pub fn stamp(value: &Value) -> Result<DocumentStamp, Stopped> {
    Ok(DocumentStamp::new(pair(value)?, text(&value["actor"])?)?)
}

// The stamp of the page a save was written on, which the device's own cases do not name yet.
pub fn over(value: &Value) -> Result<Option<DocumentStamp>, Stopped> {
    if value.is_null() {
        return Ok(None);
    }

    Ok(Some(stamp(value)?))
}

pub fn pair(value: &Value) -> Result<ClockPair, Stopped> {
    let millis = value["ms"].as_i64().ok_or(Stopped::BeforeTheRules)?;
    let counter = value["counter"].as_i64().ok_or(Stopped::BeforeTheRules)?;

    Ok(ClockPair::new(millis, counter)?)
}

pub fn rating(value: Option<&Value>) -> Result<Option<Rating>, Stopped> {
    match value {
        Some(Value::Null) => Ok(None),
        Some(answer) => {
            let answer = answer.as_i64().ok_or(Stopped::BeforeTheRules)?;
            Ok(Some(Rating::new(answer)?))
        }
        None => Err(Stopped::BeforeTheRules),
    }
}

pub fn source(value: &Value) -> Result<Source, Stopped> {
    match value.as_str() {
        Some("typed") => Ok(Source::Typed),
        Some("spoken") => Ok(Source::Spoken),
        Some(_) | None => Err(Stopped::BeforeTheRules),
    }
}

// The engine refuses U+0000 anywhere in an intent, so no text of a page holds it.
fn text(value: &Value) -> Result<&str, Stopped> {
    value.as_str().filter(|text| !text.contains('\0')).ok_or(Stopped::BeforeTheRules)
}
