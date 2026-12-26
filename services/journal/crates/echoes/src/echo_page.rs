use std::fmt;

use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::{Document, Source};
use sha2::{Digest, Sha256};

use crate::answers::Refusal;
use crate::errors::StepError;
use crate::ids::{AccountId, Version};
use crate::versions::{EmbedVersion, PipelineVersions, SegmentVersion};
use crate::work::{RecentJudgements, UnansweredCalls, Work};

// SHA-256 of a page's body as it was typed: another blank is another body, and is cut again.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BodyHash([u8; 32]);

impl BodyHash {
    pub fn new(body: &str) -> BodyHash {
        BodyHash(Sha256::digest(body).into())
    }

    pub fn held(bytes: [u8; 32]) -> BodyHash {
        BodyHash(bytes)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

// A short page can be guessed from its hash, so none is printed.
impl fmt::Debug for BodyHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BodyHash(..)")
    }
}

// What Echoes knows of a page's document, and when its body was last saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageContent {
    has_writing: bool,
    source: Source,
    body: BodyHash,
    saved_at: EpochMillis,
}

impl PageContent {
    pub fn new(document: &Document, saved_at: EpochMillis) -> PageContent {
        PageContent {
            has_writing: document.has_writing(),
            source: document.source(),
            body: BodyHash::new(document.body()),
            saved_at,
        }
    }

    pub fn held(
        has_writing: bool,
        source: Source,
        body: BodyHash,
        saved_at: EpochMillis,
    ) -> PageContent {
        PageContent {
            has_writing,
            source,
            body,
            saved_at,
        }
    }

    pub fn has_writing(&self) -> bool {
        self.has_writing
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn body(&self) -> BodyHash {
        self.body
    }

    pub fn saved_at(&self) -> EpochMillis {
        self.saved_at
    }
}

// The body and the versions a page's stored passages were cut and placed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutFrom {
    body: BodyHash,
    segment: SegmentVersion,
    embed: EmbedVersion,
}

impl CutFrom {
    pub fn new(body: BodyHash, segment: SegmentVersion, embed: EmbedVersion) -> CutFrom {
        CutFrom {
            body,
            segment,
            embed,
        }
    }

    pub fn body(&self) -> BodyHash {
        self.body
    }

    pub fn segment(&self) -> &SegmentVersion {
        &self.segment
    }

    pub fn embed(&self) -> &EmbedVersion {
        &self.embed
    }
}

// What is owed for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Derivation {
    Due {
        ready_at: EpochMillis,
        cause: DueCause,
    },
    Claimed {
        until: EpochMillis,
        cause: DueCause,
        work: Work,
    },
    Settled(Settlement),
    Resting,
}

// `opened_bytes` is the body's size at the save the wait began with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueCause {
    Saved { opened_bytes: usize },
    MatchChanged,
    HistoryChanged,
    VersionMoved,
}

impl DueCause {
    pub fn name(self) -> &'static str {
        match self {
            DueCause::Saved { .. } => "saved",
            DueCause::MatchChanged => "match_changed",
            DueCause::HistoryChanged => "history_changed",
            DueCause::VersionMoved => "version_moved",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    Derived,
    Declined,
}

// A page as Echoes knows it: what it holds, and what is owed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EchoPage {
    account: AccountId,
    day: Day,
    content: PageContent,
    cut: Option<CutFrom>,
    derivation: Derivation,
    derived: Option<PipelineVersions>,
    judged: RecentJudgements<{ EchoPage::JUDGED_A_DAY }>,
    attempts: u32,
    unanswered: UnansweredCalls,
    version: Version,
}

impl EchoPage {
    // How long a page is left alone after a save, by its judgements of the last day, so that the last one falls after the writing.
    pub const QUIET_MILLIS: [u64; EchoPage::JUDGED_A_DAY] = [8_000, 60_000, 600_000, 3_600_000];
    // So many bytes, come or gone since the wait began, end the wait for the first of them.
    pub const MATERIAL_BYTES: usize = 400;
    // How long an account's history is left alone, so that a day of edits is one new look at the later pages.
    pub const HISTORY_QUIET_MILLIS: u64 = 6 * 60 * 60 * 1_000;
    pub const RETRY_MILLIS: u64 = 6 * 60 * 60 * 1_000;
    // How long a page waits after a call without an answer, by how often it had none before. One lost with its process is asked again at once the first time.
    pub const UNANSWERED_MILLIS: [u64; 4] = [
        0,
        6 * 60 * 60 * 1_000,
        EpochMillis::DAY_MILLIS,
        7 * EpochMillis::DAY_MILLIS,
    ];
    // Longer than two calls at their deadline of 660 s, each asked twice.
    pub const LEASE_MILLIS: u64 = 60 * 60 * 1_000;
    pub const MAX_ATTEMPTS: u32 = 6;
    pub const JUDGED_A_DAY: usize = 4;

    // A day's first save. Nothing is owed for a page without writing.
    pub fn first(account: AccountId, day: Day, document: &Document, now: EpochMillis) -> EchoPage {
        let content = PageContent::new(document, now);
        let opened_bytes = document.body().len();
        let derivation = if content.has_writing {
            Derivation::Due {
                ready_at: now.plus_millis(EchoPage::QUIET_MILLIS[0]),
                cause: DueCause::Saved { opened_bytes },
            }
        } else {
            Derivation::Settled(Settlement::Derived)
        };

        EchoPage::held(account, day, content, derivation, Version::UNSTORED)
    }

    // A page as its row holds it. `with_record` adds what was done for it before.
    pub fn held(
        account: AccountId,
        day: Day,
        content: PageContent,
        derivation: Derivation,
        version: Version,
    ) -> EchoPage {
        EchoPage {
            account,
            day,
            content,
            cut: None,
            derivation,
            derived: None,
            judged: RecentJudgements::default(),
            attempts: 0,
            unanswered: UnansweredCalls::default(),
            version,
        }
    }

    pub fn with_record(
        self,
        cut: Option<CutFrom>,
        derived: Option<PipelineVersions>,
        judged: RecentJudgements<{ EchoPage::JUDGED_A_DAY }>,
        attempts: u32,
        unanswered: UnansweredCalls,
    ) -> EchoPage {
        EchoPage {
            cut,
            derived,
            judged,
            attempts,
            unanswered,
            ..self
        }
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn day(&self) -> Day {
        self.day
    }

    pub fn content(&self) -> &PageContent {
        &self.content
    }

    pub fn cut(&self) -> Option<&CutFrom> {
        self.cut.as_ref()
    }

    pub fn derivation(&self) -> Derivation {
        self.derivation
    }

    // Why it is owed, or none where nothing is.
    pub fn cause(&self) -> Option<DueCause> {
        match self.derivation {
            Derivation::Due { cause, .. } | Derivation::Claimed { cause, .. } => Some(cause),
            Derivation::Settled(_) | Derivation::Resting => None,
        }
    }

    // The versions the page settled or came to rest under.
    pub fn derived(&self) -> Option<&PipelineVersions> {
        self.derived.as_ref()
    }

    pub fn judged(&self) -> &RecentJudgements<{ EchoPage::JUDGED_A_DAY }> {
        &self.judged
    }

    // How many derivations in a row the page itself has failed.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn unanswered(&self) -> UnansweredCalls {
        self.unanswered
    }

    pub fn version(&self) -> Version {
        self.version
    }

    // Whether its passages are its own body's, cut and placed by what is served now.
    pub fn is_cut(&self, versions: &PipelineVersions) -> bool {
        self.is_segmented(versions.segment())
            && self.cut.as_ref().is_some_and(|cut| cut.embed == *versions.embed())
    }

    // Whether its passages lie where its own body has them, cut by the segmenter served now.
    pub fn is_segmented(&self, segment: &SegmentVersion) -> bool {
        self.cut
            .as_ref()
            .is_some_and(|cut| cut.body == self.content.body && cut.segment == *segment)
    }

    // Whether its passages are of a body it had before, so that they may say what it no longer does.
    pub fn has_older_passages(&self) -> bool {
        self.cut.as_ref().is_some_and(|cut| cut.body != self.content.body)
    }

    // From when a worker may claim it, or none where nothing is owed. A claim that lapsed has used up its judgement.
    pub fn ready_at(&self) -> Option<EpochMillis> {
        match self.derivation {
            Derivation::Due { ready_at, .. } => Some(ready_at),
            Derivation::Claimed { until, .. } => Some(until.max(self.judged.has_room_at())),
            Derivation::Settled(_) | Derivation::Resting => None,
        }
    }

    pub fn is_ready(&self, now: EpochMillis) -> bool {
        self.ready_at().is_some_and(|ready_at| ready_at <= now)
    }

    // The end of the claim it is under, by which that claim knows its page again.
    pub fn claimed_until(&self) -> Option<EpochMillis> {
        match self.derivation {
            Derivation::Claimed { until, .. } => Some(until),
            Derivation::Due { .. } | Derivation::Settled(_) | Derivation::Resting => None,
        }
    }

    // Whether a worker holds it. A claim past its end holds nothing.
    pub fn is_claimed(&self, now: EpochMillis) -> bool {
        self.claimed_until().is_some_and(|until| now < until)
    }

    pub fn is_saved_lately(&self, now: EpochMillis) -> bool {
        now < self.content.saved_at.plus_millis(EpochMillis::DAY_MILLIS)
    }

    // Whether its save still goes before a backlog. A call without an answer adds a day, so that a silent one costs the page no place.
    pub fn is_fresh(&self, now: EpochMillis) -> bool {
        let days = if self.unanswered.count() > 0 { 2 } else { 1 };

        now < self.content.saved_at.plus_millis(days * EpochMillis::DAY_MILLIS)
    }

    // The page after a save, or none where the save left body and source alone. A rating is nothing Echoes reads.
    pub fn save(self, document: &Document, now: EpochMillis) -> Option<EchoPage> {
        let content = PageContent::new(document, now);
        if content.body == self.content.body {
            if content.source == self.content.source {
                return None;
            }

            // No judgement reads the source, so one under way stands.
            let relabelled = PageContent {
                source: content.source,
                ..self.content
            };
            return Some(EchoPage {
                content: relabelled,
                ..self
            });
        }

        let saved = EchoPage {
            content,
            attempts: 0,
            unanswered: self.unanswered.uncounted(),
            ..self
        };
        if !content.has_writing {
            let emptied = EchoPage {
                derivation: Derivation::Settled(Settlement::Derived),
                derived: None,
                unanswered: UnansweredCalls::default(),
                ..saved
            };
            return Some(emptied.without_passages());
        }

        let bytes = document.body().len();
        let judged_count = saved.judged.count_in_last_day(now);
        let quiet_millis = EchoPage::QUIET_MILLIS[judged_count.min(EchoPage::JUDGED_A_DAY - 1)];
        let quiet_at = now.plus_millis(quiet_millis);
        // A page that waits for longer than its writer's quiet was put off, and this save begins its wait anew.
        let opened_bytes = match saved.derivation {
            Derivation::Due {
                ready_at,
                cause: DueCause::Saved { opened_bytes },
            } if ready_at <= quiet_at => opened_bytes,
            Derivation::Due { .. }
            | Derivation::Claimed { .. }
            | Derivation::Settled(_)
            | Derivation::Resting => bytes,
        };
        let is_material =
            judged_count == 0 && bytes.abs_diff(opened_bytes) >= EchoPage::MATERIAL_BYTES;
        let ready_at = if is_material { now } else { quiet_at };

        Some(saved.owe(ready_at, DueCause::Saved { opened_bytes }))
    }

    // The page without a cut, which storage keeps no passage of. A body typed again is cut again.
    pub fn without_passages(self) -> EchoPage {
        EchoPage { cut: None, ..self }
    }

    // The page held by one worker. A derivation counts among the day's judgements from here, so that no restart forgets it.
    pub fn claim(self, work: Work, now: EpochMillis) -> Result<EchoPage, StepError> {
        let Some(cause) = self.cause() else {
            return Err(StepError::NothingOwed { day: self.day });
        };
        if let Some(ready_at) = self.ready_at().filter(|ready_at| now < *ready_at) {
            return Err(StepError::NotReady {
                day: self.day,
                ready_at,
            });
        }

        let judged = match work {
            Work::Derive => self.judged.with_begun(now),
            Work::CutAlone | Work::PlaceAlone => self.judged,
        };
        let until = now.plus_millis(EchoPage::LEASE_MILLIS);

        Ok(EchoPage {
            derivation: Derivation::Claimed { until, cause, work },
            judged,
            ..self
        })
    }

    // A claim that ended with its step, short of a judgement.
    pub fn release(self, now: EpochMillis) -> EchoPage {
        match self.derivation {
            Derivation::Claimed { cause, .. } => self.owe(now, cause),
            Derivation::Due { .. } | Derivation::Settled(_) | Derivation::Resting => self,
        }
    }

    // A claim whose pass never ended it: its call may have been paid for, and the next may be lost the same way.
    pub fn lose(self, now: EpochMillis) -> EchoPage {
        match self.derivation {
            Derivation::Claimed { cause, .. } => {
                let waited = self.unanswered.count() as usize;
                self.owe_unanswered(waited, cause, now)
            }
            Derivation::Due { .. } | Derivation::Settled(_) | Derivation::Resting => self,
        }
    }

    // The page with its passages stored, by the claim that ends at `until`. They must be those of the body it still has.
    pub fn store_cut(
        self,
        until: EpochMillis,
        cut: CutFrom,
        now: EpochMillis,
    ) -> Result<EchoPage, StepError> {
        self.check_claimed(until, now)?;
        if cut.body != self.content.body {
            return Err(StepError::BodyMoved { day: self.day });
        }

        Ok(EchoPage {
            cut: Some(cut),
            unanswered: self.unanswered.uncounted(),
            ..self
        })
    }

    // `is_charged` is whether a call was made for it. A judgement that needed none is given back.
    pub fn judge(
        self,
        until: EpochMillis,
        is_charged: bool,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<EchoPage, StepError> {
        self.check_claimed(until, now)?;
        if !self.is_cut(versions) {
            return Err(StepError::NotCut { day: self.day });
        }

        let judged = if is_charged {
            self.judged
        } else {
            self.judged.without_last()
        };
        let page = EchoPage { judged, ..self };

        Ok(page.settle(Settlement::Derived, versions))
    }

    // The page after either call of its claim was refused. A judgement no call was made for is given back.
    pub fn refuse(
        self,
        until: EpochMillis,
        refusal: Refusal,
        versions: &PipelineVersions,
        now: EpochMillis,
    ) -> Result<EchoPage, StepError> {
        let (cause, work) = self.check_claimed(until, now)?;
        let judged = match work {
            Work::Derive if !refusal.is_charged() => self.judged.without_last(),
            Work::Derive | Work::CutAlone | Work::PlaceAlone => self.judged,
        };
        let refused = EchoPage { judged, ..self };

        // The page is cut later, or never. What was taken out of it waits for neither.
        let refused = if refused.has_older_passages() {
            refused.without_passages()
        } else {
            refused
        };

        match refusal {
            Refusal::Declined => Ok(refused.settle(Settlement::Declined, versions)),
            Refusal::Unusable => {
                let attempts = refused.attempts + 1;
                let failed = EchoPage {
                    attempts,
                    unanswered: UnansweredCalls::default(),
                    ..refused
                };
                if attempts < EchoPage::MAX_ATTEMPTS {
                    let retry_at = now.plus_millis(EchoPage::RETRY_MILLIS);
                    return Ok(failed.owe(retry_at, cause));
                }

                Ok(EchoPage {
                    derivation: Derivation::Resting,
                    derived: Some(versions.clone()),
                    ..failed
                })
            }
            Refusal::ProviderFailed
            | Refusal::EmbedderFailed
            | Refusal::ResultGone
            | Refusal::NoAnswer => {
                let waited = refused.unanswered.count() as usize + 1;
                Ok(refused.owe_unanswered(waited, cause, now))
            }
            Refusal::ServiceUnavailable => {
                let waiting = EchoPage {
                    unanswered: refused.unanswered.with_none_taken(now),
                    ..refused
                };
                Ok(waiting.owe(now, cause))
            }
            Refusal::SubjectExhausted
            | Refusal::AccountBusy
            | Refusal::PassExpired
            | Refusal::PassRefused
            | Refusal::Unexpected
            | Refusal::EchoesOff
            | Refusal::AccountGone
            | Refusal::Stopping => Ok(refused.owe(now, cause)),
        }
    }

    // The page after one its echoes point at changed its passages, or none where it is owed a look anyway or has no echo.
    pub fn match_changed(self, now: EpochMillis) -> Option<EchoPage> {
        if !self.content.has_writing {
            return None;
        }

        match self.derivation {
            Derivation::Settled(Settlement::Derived)
            | Derivation::Due {
                cause: DueCause::HistoryChanged,
                ..
            } => Some(self.owe(now, DueCause::MatchChanged)),
            // One due by its version keeps its turn after the cuts, or each cut before it would buy it a judgement.
            Derivation::Due {
                cause: DueCause::Saved { .. } | DueCause::MatchChanged | DueCause::VersionMoved,
                ..
            }
            | Derivation::Claimed { .. }
            | Derivation::Settled(Settlement::Declined)
            | Derivation::Resting => None,
        }
    }

    // The page after an earlier day changed its passages, or none where it stands. Each change puts the look off again.
    pub fn history_changed(self, now: EpochMillis) -> Option<EchoPage> {
        if !self.content.has_writing {
            return None;
        }
        let quiet_at = now.plus_millis(EchoPage::HISTORY_QUIET_MILLIS);

        match self.derivation {
            Derivation::Settled(Settlement::Derived)
            | Derivation::Due {
                cause: DueCause::HistoryChanged,
                ..
            } => Some(self.owe(quiet_at, DueCause::HistoryChanged)),
            Derivation::Due {
                cause: DueCause::Saved { .. } | DueCause::MatchChanged | DueCause::VersionMoved,
                ..
            }
            | Derivation::Claimed { .. }
            | Derivation::Settled(Settlement::Declined)
            | Derivation::Resting => None,
        }
    }

    // The page once other versions are served, or none where it ended under these or is owed anyway.
    pub fn version_moved(self, served: &PipelineVersions, now: EpochMillis) -> Option<EchoPage> {
        if !self.content.has_writing {
            return None;
        }

        match self.derivation {
            Derivation::Settled(_) | Derivation::Resting => {
                if self.derived.as_ref() == Some(served) {
                    return None;
                }

                let reopened = EchoPage {
                    attempts: 0,
                    ..self
                };
                Some(reopened.owe(now, DueCause::VersionMoved))
            }
            Derivation::Due { .. } | Derivation::Claimed { .. } => None,
        }
    }

    // Due from `ready_at`, from when the page's day has room for a judgement, or once its wait for want of an answer is over.
    fn owe(self, ready_at: EpochMillis, cause: DueCause) -> EchoPage {
        let waits_until = match self.derivation {
            Derivation::Due { ready_at, .. } if self.unanswered.count() > 0 => ready_at,
            Derivation::Due { .. }
            | Derivation::Claimed { .. }
            | Derivation::Settled(_)
            | Derivation::Resting => EpochMillis::new(0),
        };
        let ready_at = ready_at.max(self.judged.has_room_at()).max(waits_until);

        EchoPage {
            derivation: Derivation::Due { ready_at, cause },
            ..self
        }
    }

    // Owed again after one more call without an answer. It waits longer each time, for it never rests, and each call may be a cut of the month or a pause for everyone.
    fn owe_unanswered(self, waited: usize, cause: DueCause, now: EpochMillis) -> EchoPage {
        let longest = EchoPage::UNANSWERED_MILLIS.len() - 1;
        let wait = EchoPage::UNANSWERED_MILLIS[waited.min(longest)];
        let unanswered = EchoPage {
            unanswered: self.unanswered.with_one_more(now),
            ..self
        };

        unanswered.owe(now.plus_millis(wait), cause)
    }

    fn settle(self, settlement: Settlement, versions: &PipelineVersions) -> EchoPage {
        EchoPage {
            derivation: Derivation::Settled(settlement),
            derived: Some(versions.clone()),
            attempts: 0,
            unanswered: UnansweredCalls::default(),
            ..self
        }
    }

    // What it was claimed for. A page saved meanwhile, or whose claim has lapsed, takes no late answer.
    fn check_claimed(
        &self,
        by: EpochMillis,
        now: EpochMillis,
    ) -> Result<(DueCause, Work), StepError> {
        match self.derivation {
            Derivation::Claimed { until, cause, work } if until == by && now < until => {
                Ok((cause, work))
            }
            Derivation::Claimed { .. }
            | Derivation::Due { .. }
            | Derivation::Settled(_)
            | Derivation::Resting => Err(StepError::NotClaimed {
                day: self.day,
                until: by,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use product_journal::document::Document;

    use crate::rules::SelectionRules;

    use super::*;

    fn second(number: u64) -> EpochMillis {
        EpochMillis::new(number * 1_000)
    }

    fn hour(number: u64) -> EpochMillis {
        second(number * 60 * 60)
    }

    fn typed(body: &str) -> Document {
        Document::new(body.to_owned(), Source::Typed)
    }

    fn versions(embed: &str) -> PipelineVersions {
        PipelineVersions::served(EmbedVersion::new(embed), &SelectionRules::SHIPPED)
    }

    fn cut(body: &str) -> CutFrom {
        CutFrom::new(
            BodyHash::new(body),
            SegmentVersion::served(),
            EmbedVersion::new("served"),
        )
    }

    fn saved(body: &str, now: EpochMillis) -> EchoPage {
        let day = Day::new("2026-10-01").unwrap();
        EchoPage::first(AccountId::new("John Doe"), day, &typed(body), now)
    }

    fn end(claimed: &EchoPage) -> EpochMillis {
        claimed.claimed_until().unwrap()
    }

    // The page claimed as soon as it may be, and judged there and then.
    fn judged(page: EchoPage, body: &str) -> EchoPage {
        let now = page.ready_at().unwrap();
        let claimed = page.claim(Work::Derive, now).unwrap();
        let until = end(&claimed);

        let cut_page = claimed.store_cut(until, cut(body), now).unwrap();
        cut_page.judge(until, true, &versions("served"), now).unwrap()
    }

    // The page claimed then, and its call refused there and then.
    fn refused(page: EchoPage, refusal: Refusal, now: EpochMillis) -> EchoPage {
        let claimed = page.claim(Work::Derive, now).unwrap();
        let until = end(&claimed);
        claimed.refuse(until, refusal, &versions("served"), now).unwrap()
    }

    fn due(ready_at: EpochMillis, cause: DueCause) -> Derivation {
        Derivation::Due { ready_at, cause }
    }

    #[test]
    fn a_page_is_due_once_its_writer_has_been_quiet() {
        let first = saved("Big task", second(100));
        let again = first.clone().save(&typed("Big task, begun"), second(105)).unwrap();

        let cause = DueCause::Saved { opened_bytes: 8 };
        assert_eq!(first.derivation(), due(second(108), cause));
        assert_eq!(again.derivation(), due(second(113), cause));
        assert_eq!(again.content().saved_at(), second(105));
    }

    #[test]
    fn a_page_that_grew_or_shrank_by_much_is_due_at_once() {
        let opened = saved(&"a".repeat(1_000), second(100));
        let ready_after = |bytes: usize| {
            let page = opened.clone().save(&typed(&"b".repeat(bytes)), second(105)).unwrap();
            page.ready_at().unwrap()
        };

        assert_eq!(ready_after(1_399), second(113));
        assert_eq!(ready_after(1_400), second(105));
        assert_eq!(ready_after(601), second(113));
        assert_eq!(ready_after(600), second(105));
    }

    #[test]
    fn a_page_is_left_alone_for_longer_after_each_judgement_of_its_day() {
        let mut page = saved("Big task", hour(0));
        let mut said = "Big task".to_owned();
        let mut waits = Vec::new();
        for (number, body) in (1..).zip(["one", "two", "three", "four"]) {
            let now = hour(3 * number);
            let opened = judged(page, &said).save(&typed(body), now).unwrap();

            // Much longer at once, which ends the wait for a day's first judgement alone.
            said = body.repeat(200);
            page = opened.save(&typed(&said), now).unwrap();
            waits.push((page.ready_at().unwrap().millis() - now.millis()) / 1_000);
        }

        // The fourth used the day up, until the first of them, eight seconds into it, is a day old.
        assert_eq!(waits, [60, 600, 3_600, 12 * 3_600 + 8]);

        let day_later = judged(saved("Big task", hour(0)), "Big task");
        let again = day_later.save(&typed("Small task"), hour(25)).unwrap();
        assert_eq!(again.ready_at(), Some(hour(25).plus_millis(8_000)));
    }

    #[test]
    fn a_save_of_a_rating_alone_leaves_the_page_as_it_was() {
        let page = saved("Big task", second(100));

        assert_eq!(page.clone().save(&typed("Big task"), second(200)), None);
        assert_eq!(
            judged(page, "Big task").save(&typed("Big task"), second(200)),
            None
        );
    }

    #[test]
    fn another_source_for_the_same_words_costs_no_answer_under_way() {
        let spoken = Document::new("Big task".to_owned(), Source::Spoken);
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();

        let relabelled = claimed.clone().save(&spoken, second(20)).unwrap();

        assert_eq!(relabelled.content().source(), Source::Spoken);
        assert_eq!(relabelled.content().saved_at(), second(0));
        assert_eq!(relabelled.derivation(), claimed.derivation());
    }

    #[test]
    fn a_page_put_off_begins_its_wait_anew_when_it_is_saved() {
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();
        let until = end(&claimed);
        let put_off = claimed
            .refuse(
                until,
                Refusal::ProviderFailed,
                &versions("served"),
                second(10),
            )
            .unwrap();

        let saved = put_off.save(&typed(&"a".repeat(500)), second(20)).unwrap();

        assert_eq!(
            saved.derivation(),
            due(second(80), DueCause::Saved { opened_bytes: 500 })
        );
    }

    #[test]
    fn a_page_saved_while_it_is_claimed_is_due_again_and_takes_no_answer() {
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();
        let until = end(&claimed);
        let day = claimed.day();

        let saved = claimed.save(&typed("Small task"), second(20)).unwrap();

        assert_eq!(
            saved.derivation(),
            due(second(80), DueCause::Saved { opened_bytes: 10 })
        );
        let late = Err(StepError::NotClaimed { day, until });
        assert_eq!(
            saved.clone().store_cut(until, cut("Big task"), second(21)),
            late
        );
        assert_eq!(
            saved.clone().judge(until, true, &versions("served"), second(21)),
            late
        );
        assert_eq!(
            saved.refuse(until, Refusal::Declined, &versions("served"), second(21)),
            late
        );
    }

    #[test]
    fn a_page_is_held_by_one_claim_at_a_time() {
        let page = saved("Big task", second(0));
        let day = page.day();
        let early = page.clone().claim(Work::Derive, EpochMillis::new(7_999));
        assert_eq!(
            early,
            Err(StepError::NotReady {
                day,
                ready_at: second(8)
            })
        );

        let claimed = page.claim(Work::Derive, second(8)).unwrap();
        let until = second(8 + 3_600);
        assert_eq!(end(&claimed), until);
        assert!(claimed.is_claimed(EpochMillis::new(until.millis() - 1)));
        assert_eq!(
            claimed.clone().claim(Work::Derive, second(9)),
            Err(StepError::NotReady {
                day,
                ready_at: until
            })
        );

        // A claim that lapsed holds nothing, and its late answer is not the next claim's.
        let late = Err(StepError::NotClaimed { day, until });
        assert!(!claimed.is_claimed(until));
        assert_eq!(
            claimed.clone().store_cut(until, cut("Big task"), until),
            late
        );
        let claimed_again = claimed.claim(Work::Derive, until).unwrap();
        assert_eq!(
            claimed_again.store_cut(until, cut("Big task"), second(9)),
            late
        );
    }

    #[test]
    fn a_page_is_judged_only_by_passages_of_its_own_body_under_the_versions_served() {
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();
        let until = end(&claimed);
        let day = claimed.day();

        assert_eq!(
            claimed.clone().store_cut(until, cut("Small task"), second(9)),
            Err(StepError::BodyMoved { day })
        );
        assert_eq!(
            claimed.clone().judge(until, true, &versions("served"), second(9)),
            Err(StepError::NotCut { day })
        );

        let page = claimed.store_cut(until, cut("Big task"), second(9)).unwrap();
        assert_eq!(
            page.clone().judge(until, true, &versions("newer"), second(9)),
            Err(StepError::NotCut { day })
        );
        assert!(page.is_segmented(&SegmentVersion::served()));
        assert!(!page.is_segmented(&SegmentVersion::new("newer")));

        let small = page.clone().save(&typed("Small task"), second(9)).unwrap();
        let claimed_again = small.claim(Work::Derive, second(69)).unwrap();
        assert!(!claimed_again.is_segmented(&SegmentVersion::served()));
        assert_eq!(
            claimed_again.clone().judge(end(&claimed_again), true, &versions("served"), second(70)),
            Err(StepError::NotCut { day })
        );

        let judged = page.judge(until, true, &versions("served"), second(9)).unwrap();
        assert_eq!(
            judged.derivation(),
            Derivation::Settled(Settlement::Derived)
        );
        assert_eq!(judged.derived(), Some(&versions("served")));
        assert_eq!(
            judged.claim(Work::Derive, hour(9)),
            Err(StepError::NothingOwed { day })
        );
    }

    #[test]
    fn a_claim_given_up_leaves_the_page_due_for_the_same_reason() {
        let page = saved("Big task", second(0));
        let claimed = page.clone().claim(Work::CutAlone, second(8)).unwrap();

        let released = claimed.release(second(9));

        assert_eq!(
            released.derivation(),
            due(second(9), DueCause::Saved { opened_bytes: 8 })
        );
        assert_eq!(page.clone().release(second(9)), page);
    }

    #[test]
    fn each_refusal_leaves_the_page_where_it_belongs() {
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();
        let after = |refusal: Refusal| {
            let page = claimed
                .clone()
                .refuse(end(&claimed), refusal, &versions("served"), second(10))
                .unwrap();
            let judged_count = page.judged().times().len();
            (
                page.derivation(),
                [page.attempts(), page.unanswered().count()],
                judged_count,
            )
        };

        let cause = DueCause::Saved { opened_bytes: 8 };
        let in_six_hours = due(second(10 + 6 * 3_600), cause);
        let at_once = due(second(10), cause);
        assert_eq!(
            after(Refusal::Declined),
            (Derivation::Settled(Settlement::Declined), [0, 0], 1)
        );
        assert_eq!(after(Refusal::Unusable), (in_six_hours, [1, 0], 1));
        assert_eq!(after(Refusal::ProviderFailed), (in_six_hours, [0, 1], 1));
        assert_eq!(after(Refusal::EmbedderFailed), (in_six_hours, [0, 1], 1));
        assert_eq!(after(Refusal::ResultGone), (in_six_hours, [0, 1], 1));
        assert_eq!(after(Refusal::NoAnswer), (in_six_hours, [0, 1], 1));
        assert_eq!(after(Refusal::SubjectExhausted), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::AccountBusy), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::ServiceUnavailable), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::PassExpired), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::PassRefused), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::Unexpected), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::EchoesOff), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::AccountGone), (at_once, [0, 0], 0));
        assert_eq!(after(Refusal::Stopping), (at_once, [0, 0], 0));
    }

    #[test]
    fn a_page_waits_longer_for_each_call_without_an_answer_and_never_rests() {
        let mut page = saved("Big task", second(0));
        let mut waits = Vec::new();
        for refusal in [
            Refusal::NoAnswer,
            Refusal::ProviderFailed,
            Refusal::ResultGone,
            Refusal::EmbedderFailed,
            Refusal::NoAnswer,
        ] {
            // A call that was never made tells nothing about the page.
            let now = page.ready_at().unwrap();
            page = refused(refused(page, Refusal::AccountBusy, now), refusal, now);
            waits.push((page.ready_at().unwrap().millis() - now.millis()) / 3_600_000);
        }

        assert_eq!(waits, [6, 24, 7 * 24, 7 * 24, 7 * 24]);
        assert_eq!((page.unanswered().count(), page.attempts()), (5, 0));
    }

    #[test]
    fn a_page_whose_claim_is_lost_goes_again_at_once_and_then_waits_as_one_without_an_answer() {
        let mut page = saved("Big task", second(0));
        let mut waits = Vec::new();
        for _ in 0..5 {
            let now = page.ready_at().unwrap();
            page = page.claim(Work::CutAlone, now).unwrap().lose(now);
            waits.push((page.ready_at().unwrap().millis() - now.millis()) / 3_600_000);
        }

        assert_eq!(waits, [0, 6, 24, 7 * 24, 7 * 24]);
        assert_eq!((page.unanswered().count(), page.attempts()), (5, 0));
        assert_eq!(page.clone().lose(hour(9)), page);
    }

    #[test]
    fn any_answer_and_a_save_of_the_body_start_the_waits_over() {
        let silent = refused(saved("Big task", second(0)), Refusal::NoAnswer, second(8));
        assert_eq!(silent.unanswered().count(), 1);

        let claimed = silent.clone().claim(Work::Derive, hour(7)).unwrap();
        let until = end(&claimed);
        let cut_page = claimed.store_cut(until, cut("Big task"), hour(7)).unwrap();
        assert_eq!(cut_page.unanswered().count(), 0);

        assert_eq!(judged(silent.clone(), "Big task").unanswered().count(), 0);
        for answer in [Refusal::Declined, Refusal::Unusable] {
            assert_eq!(
                refused(silent.clone(), answer, hour(7)).unanswered().count(),
                0
            );
        }

        let spoken = Document::new("Big task".to_owned(), Source::Spoken);
        assert_eq!(
            silent.clone().save(&spoken, hour(1)).unwrap().unanswered().count(),
            1
        );
        assert_eq!(
            silent.save(&typed("Small task"), hour(1)).unwrap().unanswered().count(),
            0
        );
    }

    #[test]
    fn a_page_waits_for_an_answer_since_its_first_call_without_one_until_nothing_is_owed_for_it() {
        let since = |page: &EchoPage| page.unanswered().since();
        let page = saved("Big task", second(0));
        for told_at_once in [Refusal::AccountBusy, Refusal::PassRefused] {
            assert_eq!(since(&refused(page.clone(), told_at_once, hour(1))), None);
        }

        let busy = refused(page, Refusal::ServiceUnavailable, hour(1));
        let silent = refused(busy.clone(), Refusal::NoAnswer, hour(2));
        let edited = silent.clone().save(&typed("Small task"), hour(3)).unwrap();
        let lost = edited.clone().claim(Work::Derive, hour(4)).unwrap().lose(hour(5));
        assert_eq!(busy.unanswered(), UnansweredCalls::new(0, Some(hour(1))));
        assert_eq!(silent.unanswered(), UnansweredCalls::new(1, Some(hour(1))));
        assert_eq!(edited.unanswered(), UnansweredCalls::new(0, Some(hour(1))));
        assert_eq!(lost.unanswered(), UnansweredCalls::new(1, Some(hour(1))));

        let deleted = lost.clone().save(&typed(""), hour(6)).unwrap();
        for ended in [
            deleted,
            judged(silent.clone(), "Big task"),
            refused(silent, Refusal::Declined, hour(9)),
        ] {
            assert_eq!(since(&ended), None);
        }
    }

    #[test]
    fn what_changes_elsewhere_does_not_shorten_the_wait_of_an_unanswered_page() {
        let settled = judged(saved("Big task", hour(0)), "Big task");
        let reopened = settled.history_changed(hour(10)).unwrap();
        let once = refused(reopened, Refusal::NoAnswer, hour(16));
        let twice = refused(once, Refusal::NoAnswer, hour(22));

        let by_history = twice.clone().history_changed(hour(23)).unwrap();
        let by_match = twice.match_changed(hour(23)).unwrap();

        assert_eq!(
            by_history.derivation(),
            due(hour(46), DueCause::HistoryChanged)
        );
        assert_eq!(by_match.derivation(), due(hour(46), DueCause::MatchChanged));
    }

    #[test]
    fn a_page_without_writing_is_owed_nothing_whatever_changes() {
        let first = saved(" ", hour(0));
        let silent = refused(saved("Big task", hour(0)), Refusal::NoAnswer, hour(1));
        let cleared = silent.save(&typed(""), hour(2)).unwrap();
        let settled = judged(saved("Big task", hour(0)), "Big task");
        let cleared_later = settled.save(&typed("\n"), hour(2)).unwrap();

        for page in [first, cleared, cleared_later.clone()] {
            assert_eq!(page.derivation(), Derivation::Settled(Settlement::Derived));
            assert_eq!((page.cut(), page.unanswered().count()), (None, 0));
            assert_eq!(page.clone().match_changed(hour(3)), None);
            assert_eq!(page.clone().history_changed(hour(3)), None);
            assert_eq!(page.version_moved(&versions("newer"), hour(3)), None);
        }

        // The old words again are a page to be cut again, for their passages went with the writing.
        let written_again = cleared_later.save(&typed("Big task"), hour(4)).unwrap();
        assert_eq!(
            written_again.cause(),
            Some(DueCause::Saved { opened_bytes: 8 })
        );
        assert!(!written_again.is_segmented(&SegmentVersion::served()));
    }

    #[test]
    fn a_claim_under_way_takes_no_answer_once_its_page_is_left_without_writing() {
        let claimed = saved("Big task", second(0)).claim(Work::Derive, second(8)).unwrap();
        let until = end(&claimed);
        let late = Err(StepError::NotClaimed {
            day: claimed.day(),
            until,
        });
        let cut_page = claimed.clone().store_cut(until, cut("Big task"), second(9)).unwrap();

        let cleared = claimed.save(&typed(""), second(10)).unwrap();
        let cleared_when_cut = cut_page.save(&typed(""), second(10)).unwrap();

        for page in [cleared, cleared_when_cut] {
            let versions = versions("served");
            let own_cut = CutFrom::new(
                page.content().body(),
                SegmentVersion::served(),
                EmbedVersion::new("served"),
            );
            assert_eq!(page.clone().store_cut(until, own_cut, second(11)), late);
            assert_eq!(page.clone().judge(until, true, &versions, second(11)), late);
            for refusal in [Refusal::NoAnswer, Refusal::Declined] {
                let refused = page.clone().refuse(until, refusal, &versions, second(11));
                assert_eq!(refused, late);
            }
        }
    }

    #[test]
    fn a_refused_cut_gives_back_no_judgement() {
        let judged_once = judged(saved("Big task", second(0)), "Big task");
        let reopened = judged_once.match_changed(hour(1)).unwrap();
        let claimed = reopened.claim(Work::CutAlone, hour(1)).unwrap();
        let until = end(&claimed);

        let refused =
            claimed.refuse(until, Refusal::AccountBusy, &versions("served"), hour(1)).unwrap();

        assert_eq!(refused.judged().times(), [second(8)]);
    }

    #[test]
    fn a_page_that_fails_six_times_in_a_row_rests_until_it_or_a_version_moves() {
        let mut page = saved("Big task", second(0));
        let mut waits = Vec::new();
        for _ in 0..6 {
            let now = page.ready_at().unwrap();
            let claimed = page.claim(Work::Derive, now).unwrap();
            let until = end(&claimed);
            page = claimed.refuse(until, Refusal::Unusable, &versions("served"), now).unwrap();
            waits.push(
                page.ready_at().map(|ready_at| (ready_at.millis() - now.millis()) / 3_600_000),
            );
        }

        assert_eq!(waits, [Some(6), Some(6), Some(6), Some(6), Some(6), None]);
        assert_eq!(
            (page.derivation(), page.attempts()),
            (Derivation::Resting, 6)
        );

        assert_eq!(
            page.clone().version_moved(&versions("served"), hour(50)),
            None
        );
        assert_eq!(page.clone().match_changed(hour(50)), None);
        assert_eq!(page.clone().history_changed(hour(50)), None);

        let by_version = page.clone().version_moved(&versions("newer"), hour(50)).unwrap();
        let by_save = page.save(&typed("Small task"), hour(50)).unwrap();
        assert_eq!(
            (by_version.ready_at(), by_version.attempts()),
            (Some(hour(50)), 0)
        );
        assert_eq!(
            (by_save.cause(), by_save.attempts()),
            (Some(DueCause::Saved { opened_bytes: 10 }), 0)
        );

        let versions = versions("served");
        let claimed = by_save.claim(Work::Derive, hour(51)).unwrap();
        let until = end(&claimed);
        let failed_once = claimed.refuse(until, Refusal::Unusable, &versions, hour(51)).unwrap();
        assert_eq!(failed_once.attempts(), 1);
        assert_eq!(judged(failed_once, "Small task").attempts(), 0);
    }

    #[test]
    fn a_page_is_judged_four_times_a_day_and_then_waits_for_room() {
        let mut page = saved("Big task", hour(0));
        for body in ["one", "two", "three", "four"] {
            page = judged(page.save(&typed(body), hour(1)).unwrap(), body);
        }
        let first_judged = page.judged().times()[0];
        let has_room_at = first_judged.plus_millis(EpochMillis::DAY_MILLIS);

        let waiting = page.save(&typed("five"), hour(2)).unwrap();
        assert_eq!(waiting.ready_at(), Some(has_room_at));

        // The day moves with its judgements, so the fifth waits for the second to be a day old, and so on.
        let judged_again = judged(waiting, "five");
        assert_eq!(judged_again.judged().times().len(), 4);
        assert_eq!(judged_again.judged().times()[3], has_room_at);
    }

    #[test]
    fn a_claim_that_lapsed_has_used_up_its_judgement() {
        let mut page = saved("Big task", hour(0));
        for body in ["one", "two", "three"] {
            page = judged(page.save(&typed(body), hour(1)).unwrap(), body);
        }
        let first_judged = page.judged().times()[0];
        let lost =
            page.save(&typed("four"), hour(1)).unwrap().claim(Work::Derive, hour(2)).unwrap();

        let has_room_at = first_judged.plus_millis(EpochMillis::DAY_MILLIS);
        assert!(!lost.is_claimed(hour(3)));
        assert_eq!(lost.ready_at(), Some(has_room_at));
        assert_eq!(lost.release(hour(3)).ready_at(), Some(has_room_at));
    }

    #[test]
    fn a_neighbour_s_change_reopens_a_page_whose_echoes_point_at_it() {
        let waiting = saved("Big task", hour(0));
        let claimed = waiting.clone().claim(Work::Derive, hour(1)).unwrap();
        let settled = judged(waiting.clone(), "Big task");
        let declined = claimed
            .clone()
            .refuse(
                end(&claimed),
                Refusal::Declined,
                &versions("served"),
                hour(1),
            )
            .unwrap();

        let looked_at_again = due(hour(9), DueCause::MatchChanged);
        let reopened = settled.clone().match_changed(hour(9)).unwrap();
        assert_eq!(reopened.derivation(), looked_at_again);

        let put_off = settled.clone().history_changed(hour(9)).unwrap();
        assert_eq!(
            put_off.match_changed(hour(9)).unwrap().derivation(),
            looked_at_again
        );

        // One due by its version keeps its turn, after the cuts.
        let outdated = settled.version_moved(&versions("newer"), hour(9)).unwrap();
        for page in [waiting, claimed, declined, reopened, outdated] {
            assert_eq!(page.match_changed(hour(9)), None);
        }
    }

    #[test]
    fn a_change_of_an_earlier_day_reopens_a_page_after_six_quiet_hours() {
        let waiting = saved("Big task", hour(0));
        let claimed = waiting.clone().claim(Work::Derive, hour(1)).unwrap();
        let settled = judged(waiting.clone(), "Big task");
        let outdated = settled.clone().version_moved(&versions("newer"), hour(9)).unwrap();

        let reopened = settled.clone().history_changed(hour(10)).unwrap();
        assert_eq!(
            reopened.derivation(),
            due(hour(16), DueCause::HistoryChanged)
        );
        let put_off = reopened.history_changed(hour(12)).unwrap();
        assert_eq!(
            put_off.derivation(),
            due(hour(18), DueCause::HistoryChanged)
        );

        let matched = settled.match_changed(hour(9)).unwrap();
        for page in [waiting, claimed, outdated, matched] {
            assert_eq!(page.history_changed(hour(10)), None);
        }
    }

    #[test]
    fn a_version_reopens_every_page_that_ended_under_another() {
        let waiting = saved("Big task", hour(0));
        let claimed = waiting.clone().claim(Work::Derive, hour(1)).unwrap();
        let settled = judged(waiting.clone(), "Big task");
        let declined = claimed
            .clone()
            .refuse(
                end(&claimed),
                Refusal::Declined,
                &versions("served"),
                hour(1),
            )
            .unwrap();

        let outdated = due(hour(9), DueCause::VersionMoved);
        for page in [settled.clone(), declined] {
            let reopened = page.version_moved(&versions("newer"), hour(9)).unwrap();
            assert_eq!(reopened.derivation(), outdated);
        }

        assert_eq!(settled.version_moved(&versions("served"), hour(9)), None);
        for page in [waiting, claimed] {
            assert_eq!(page.version_moved(&versions("newer"), hour(9)), None);
        }
    }

    #[test]
    fn nothing_that_tells_what_a_page_says_is_printed() {
        let page = saved("Big task", second(0));

        assert_eq!(format!("{:?}", page.content().body()), "BodyHash(..)");
    }

    #[test]
    fn a_page_is_fresh_for_a_day_and_for_two_once_a_call_for_it_got_no_answer() {
        let page = saved("Big task", hour(10));
        let silent = refused(page.clone(), Refusal::NoAnswer, hour(11));
        let last_moment = |end: EpochMillis| EpochMillis::new(end.millis() - 1);

        assert!(page.is_saved_lately(last_moment(hour(34))));
        assert!(!page.is_saved_lately(hour(34)));
        assert!(!silent.is_saved_lately(hour(34)));

        assert!(page.is_fresh(last_moment(hour(34))));
        assert!(!page.is_fresh(hour(34)));
        assert!(silent.is_fresh(last_moment(hour(58))));
        assert!(!silent.is_fresh(hour(58)));
    }
}
