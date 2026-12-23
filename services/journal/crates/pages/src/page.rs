use crate::claim::{Claim, ClaimReceipt};
use crate::clock::{ContentClock, DocumentStamp, EpochMillis};
use crate::day::Day;
use crate::document::{Document, HeldDocument};
use crate::errors::ClaimRefusal;

// One day of an account's journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    day: Day,
    document: HeldDocument,
    stamp: DocumentStamp,
}

impl Page {
    // A page as its row holds it, not judged: the page a write leaves comes from `first`, `save` and `claim` alone.
    pub fn held(day: Day, document: HeldDocument, stamp: DocumentStamp) -> Page {
        Page {
            day,
            document,
            stamp,
        }
    }

    // A day's first save: no held stamp stands against it, so any is taken, the unset one included.
    pub fn first(day: Day, document: Document, stamp: DocumentStamp) -> Page {
        Page::held(day, document.into_held(), stamp)
    }

    // The page a claim meets on a day that has none; a save there is the first.
    pub fn empty(day: Day) -> Page {
        Page::held(day, HeldDocument::empty(), DocumentStamp::UNSET)
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn document(&self) -> &HeldDocument {
        &self.document
    }

    pub fn stamp(&self) -> &DocumentStamp {
        &self.stamp
    }

    // A tie stands too: the same save sent again writes nothing.
    pub fn save(self, document: Document, stamp: DocumentStamp) -> SaveOutcome {
        if stamp <= self.stamp {
            return SaveOutcome::Stands(self);
        }

        SaveOutcome::Replaced(Page {
            document: document.into_held(),
            stamp,
            ..self
        })
    }

    pub fn claim(
        self,
        claim: &Claim,
        clock: ContentClock,
        now: EpochMillis,
    ) -> Result<ClaimOutcome, ClaimRefusal> {
        let document = Document::joined(&self.document, claim.document())?;

        let ticked_clock = clock.tick(&self.stamp, now)?;
        let stamp = DocumentStamp::minted(ticked_clock);

        let receipt = ClaimReceipt::new(claim.id().clone(), self.day, stamp.clone());
        let page = Page {
            document: document.into_held(),
            stamp,
            ..self
        };
        Ok(ClaimOutcome::new(page, receipt, ticked_clock))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Stands(Page),
    Replaced(Page),
}

// What a claim leaves, stored together or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimOutcome {
    page: Page,
    receipt: ClaimReceipt,
    clock: ContentClock,
}

impl ClaimOutcome {
    pub fn new(page: Page, receipt: ClaimReceipt, clock: ContentClock) -> ClaimOutcome {
        ClaimOutcome {
            page,
            receipt,
            clock,
        }
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn receipt(&self) -> &ClaimReceipt {
        &self.receipt
    }

    pub fn clock(&self) -> ContentClock {
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claim::ClaimId;
    use crate::clock::ClockPair;
    use crate::document::{Body, Rating, Source};

    // A typed document of one text, which each test here needs and no rule turns on.
    fn typed(text: &str) -> Document {
        Document::new(
            Body::new(text.to_owned()).unwrap(),
            None,
            None,
            Source::Typed,
        )
    }

    #[test]
    fn a_save_replaces_the_whole_page_only_under_a_later_stamp() {
        let day = Day::new("2026-10-01").unwrap();
        let held_stamp = DocumentStamp::new(ClockPair::new(100, 5).unwrap(), "actor-b").unwrap();
        let page = Page::first(day, typed("Held words."), held_stamp.clone());

        let earlier = DocumentStamp::new(ClockPair::new(100, 5).unwrap(), "actor-a").unwrap();
        for stamp in [earlier, held_stamp] {
            let outcome = page.clone().save(typed("New words."), stamp);
            assert_eq!(outcome, SaveOutcome::Stands(page.clone()));
        }

        let later = DocumentStamp::new(ClockPair::new(100, 5).unwrap(), "actor-c").unwrap();
        assert_eq!(
            page.save(typed(" "), later.clone()),
            SaveOutcome::Replaced(Page::held(day, HeldDocument::empty(), later))
        );
    }

    #[test]
    fn a_claim_leaves_a_page_later_than_the_one_it_met_and_its_receipt() {
        let day = Day::new("2026-10-01").unwrap();
        let future_stamp = DocumentStamp::new(ClockPair::new(900, 5).unwrap(), "zzz").unwrap();
        let page = Page::first(day, typed("Held words."), future_stamp);
        let claim_id = ClaimId::new("claim-1").unwrap();
        let claim = Claim::new(claim_id.clone(), typed("Claimed words."));

        let outcome = page
            .claim(
                &claim,
                ContentClock::new(ClockPair::ZERO),
                EpochMillis::new(100),
            )
            .unwrap();

        let minted_pair = ClockPair::new(900, 6).unwrap();
        let minted_stamp = DocumentStamp::new(minted_pair, "srv").unwrap();
        assert_eq!(
            outcome,
            ClaimOutcome::new(
                Page::first(
                    day,
                    typed("Held words.\n\nClaimed words."),
                    minted_stamp.clone()
                ),
                ClaimReceipt::new(claim_id, day, minted_stamp),
                ContentClock::new(minted_pair),
            )
        );
    }

    #[test]
    fn a_claim_on_a_day_without_a_page_makes_it() {
        let day = Day::new("2026-10-01").unwrap();
        let claim = Claim::new(ClaimId::new("claim-1").unwrap(), typed(" Claimed words. "));

        let outcome = Page::empty(day)
            .claim(
                &claim,
                ContentClock::new(ClockPair::ZERO),
                EpochMillis::new(100),
            )
            .unwrap();

        let minted_stamp = DocumentStamp::new(ClockPair::new(100, 0).unwrap(), "srv").unwrap();
        assert_eq!(
            outcome.page(),
            &Page::first(day, typed(" Claimed words. "), minted_stamp)
        );
    }

    #[test]
    fn a_claim_is_refused_where_its_join_is_too_long_or_no_later_stamp_exists() {
        let day = Day::new("2026-10-01").unwrap();
        let last_pair = ClockPair::new(9_007_199_254_740_991, 4_294_967_295).unwrap();
        let last_stamp = DocumentStamp::new(last_pair, "actor-a").unwrap();
        let clock = ContentClock::new(ClockPair::ZERO);
        let now = EpochMillis::new(100);

        let long = Claim::new(
            ClaimId::new("claim-1").unwrap(),
            typed(&"x".repeat(131_072)),
        );
        let held = Page::first(day, typed("Held"), DocumentStamp::UNSET);
        assert_eq!(
            held.claim(&long, clock, now).unwrap_err().to_string(),
            "a page's body is up to 131072 bytes, and this one is 131078"
        );

        let short = Claim::new(ClaimId::new("claim-2").unwrap(), typed("Claimed words."));
        let last = Page::held(day, HeldDocument::empty(), last_stamp);
        assert_eq!(
            last.claim(&short, clock, now).unwrap_err().to_string(),
            "no content stamp follows 9007199254740991:4294967295 at 100, \
             since its milliseconds end at 9007199254740991"
        );
    }

    #[test]
    fn a_page_from_before_the_bound_is_replaced_by_a_save_and_takes_no_claim() {
        let day = Day::new("2026-10-01").unwrap();
        let long_document = HeldDocument::new("x".repeat(131_073), None, None, Source::Typed);
        let page = Page::held(day, long_document, DocumentStamp::UNSET);
        let clock = ContentClock::new(ClockPair::ZERO);
        let now = EpochMillis::new(100);

        let empty = Claim::new(ClaimId::new("claim-1").unwrap(), typed(""));
        assert_eq!(
            page.clone().claim(&empty, clock, now).unwrap_err().to_string(),
            "a page's body is up to 131072 bytes, and this one is 131073"
        );

        let stamp = DocumentStamp::new(ClockPair::new(100, 0).unwrap(), "actor-a").unwrap();
        assert_eq!(
            page.save(typed("New words."), stamp.clone()),
            SaveOutcome::Replaced(Page::first(day, typed("New words."), stamp))
        );
    }

    #[test]
    fn neither_a_page_nor_a_claim_prints_a_word_or_a_rating() {
        let day = Day::new("2026-10-01").unwrap();
        let body = Body::new("Private words.".to_owned()).unwrap();
        let rating = Rating::new(7).unwrap();
        assert_eq!(
            format!("{body:?} {rating:?}"),
            "Body(14 bytes) Rating(redacted)"
        );

        let document = Document::new(body, Some(rating), None, Source::Typed);
        let claim = Claim::new(ClaimId::new("claim-1").unwrap(), document.clone());
        let page = Page::first(day, document, DocumentStamp::UNSET);
        assert_eq!(
            format!("{claim:?}"),
            "Claim { id: ClaimId(\"claim-1\"), \
             document: Document(HeldDocument { body_bytes: 14, source: Typed, .. }) }"
        );
        assert_eq!(
            format!("{page:?}"),
            "Page { day: Day { year: 2026, month: 10, day: 1 }, \
             document: HeldDocument { body_bytes: 14, source: Typed, .. }, \
             stamp: DocumentStamp { pair: ClockPair { millis: 0, counter: 0 }, actor: \"\" } }"
        );
    }
}
