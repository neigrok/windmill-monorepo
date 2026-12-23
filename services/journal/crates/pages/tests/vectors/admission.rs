use pages::claim::{ClaimId, ClaimReceipt};
use pages::clock::{ClockPair, ContentClock, EpochMillis};
use pages::day::Day;
use pages::document::HeldDocument;
use pages::page::{ClaimOutcome, Page, SaveOutcome};
use serde_json::Value;

use crate::decode::{self, Command, Stopped};

// What a command left of the page it names, and beside it.
#[derive(Debug, PartialEq)]
pub enum Admission {
    Saved(SaveOutcome),
    Claimed(ClaimOutcome),
}

impl Admission {
    pub fn new(input: &Value) -> Result<Admission, Stopped> {
        let command = &input["intent"]["cmd"];
        let is_save = command["name"] == "journal.savePage";
        if is_save && command["args"].get("over").is_none() {
            return Err(Stopped::BeforeTheRules);
        }
        let mut deltas = input["intent"]["d"].as_array().into_iter().flatten();
        if command.is_null() || deltas.any(|delta| delta["t"] == "page") {
            return Err(Stopped::BeforeTheRules);
        }

        let account = Account(&input["state"]);
        match Command::new(&command["args"])? {
            Command::Save {
                day,
                document,
                stamp,
                over,
            } => Ok(Admission::Saved(match account.page(day) {
                Some(page) => page.save(document, stamp, over.as_ref()),
                None => SaveOutcome::Replaced(Page::first(day, document, stamp, over)),
            })),
            Command::Claim { day, claim } => {
                if account.receipt(claim.id()).is_some() {
                    return Err(Stopped::BeforeTheRules);
                }

                let page = account.page(day).unwrap_or(Page::empty(day));
                let now = EpochMillis::new(input["serverNow"].as_u64().unwrap());
                Ok(Admission::Claimed(page.claim(
                    &claim,
                    account.clock(),
                    now,
                )?))
            }
        }
    }

    pub fn expected(case: &Value) -> Result<Admission, Stopped> {
        let result = &case["expect"]["result"];
        match result["code"].as_str() {
            Some("invalid") => return Err(Stopped::Invalid),
            Some("too-large") => return Err(Stopped::TooLarge),
            Some(code) => panic!("no rule of a page refuses {code}"),
            None => {}
        }

        let account = Account(&case["expect"]["state"]);
        let args = &case["input"]["intent"]["cmd"]["args"];
        let page = account.page(Day::new(args["day"].as_str().unwrap())?).unwrap();
        let has_written = result["write"].as_array().is_some_and(|write| !write.is_empty());

        let Some(claim_id) = args["claimId"].as_str() else {
            return Ok(Admission::Saved(match has_written {
                true => SaveOutcome::Replaced(page),
                false => SaveOutcome::Stands(page),
            }));
        };
        let receipt = account.receipt(&ClaimId::new(claim_id)?).unwrap();
        Ok(Admission::Claimed(ClaimOutcome::new(
            page,
            receipt,
            account.clock(),
        )))
    }
}

// What the corpus says one account's journal holds: its rows, and the claims and the clock kept beside them.
struct Account<'a>(&'a Value);

impl Account<'_> {
    fn page(&self, day: Day) -> Option<Page> {
        let row = self.0["rows"]["acct:A/journal"]
            .as_array()?
            .iter()
            .find(|row| row["t"] == "page" && row["id"] == day.text())?;

        let registers = &row["f"];
        let document = HeldDocument::new(
            row["x"]["body"]["text"].as_str().unwrap().to_owned(),
            decode::rating(registers["mood"].get(0)).unwrap(),
            decode::rating(registers["energy"].get(0)).unwrap(),
            decode::source(&registers["source"][0]).unwrap(),
        );
        let stamp = decode::stamp(&registers["documentStamp"][0]).unwrap();
        let cleared_over =
            registers.get("clearedOver").and_then(|register| decode::over(&register[0]).unwrap());
        Some(Page::held(day, document, stamp, cleared_over))
    }

    fn receipt(&self, claim_id: &ClaimId) -> Option<ClaimReceipt> {
        let receipt =
            self.0["product"]["journalClaims"]["acct:A/journal"].get(claim_id.as_str())?;

        let day = Day::new(receipt["day"].as_str().unwrap()).unwrap();
        let stamp = decode::stamp(&receipt["documentStamp"]).unwrap();
        Some(ClaimReceipt::new(claim_id.clone(), day, stamp))
    }

    fn clock(&self) -> ContentClock {
        let books = &self.0["product"]["journalContentClocks"]["acct:A/journal"];
        let pair = books.get("server").map(|pair| decode::pair(pair).unwrap());
        ContentClock::new(pair.unwrap_or(ClockPair::ZERO))
    }
}
