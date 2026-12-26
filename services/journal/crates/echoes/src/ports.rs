use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::ops::RangeInclusive;

use product_journal::clock::EpochMillis;
use product_journal::day::Day;

use crate::answers::Refusal;
use crate::batch::{EchoBatch, PageLocks};
use crate::echo_account::EchoAccount;
use crate::echo_page::EchoPage;
use crate::errors::BatchError;
use crate::ids::AccountId;
use crate::owed_work::Backlog;
use crate::passages::IdentityHash;
use crate::reconcile::StoredPassage;
use crate::retrieval::{EmbeddedPassage, Embedding};
use crate::selection::Dismissal;
use crate::standing::StandingEcho;
use crate::verdicts::{CuratorQuestion, Verdict};
use crate::versions::{EmbedVersion, PipelineVersions};

// The platform's word that one call may be made for one account. It is used for that call and never kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Pass(Box<str>);

impl Pass {
    // Refused where it is empty or no header could hold it: a call under it would fail unsent, and count as one without an answer.
    pub fn new(text: &str) -> Result<Pass, Refusal> {
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Refusal::PassRefused);
        }

        Ok(Pass(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Whoever reads a pass may spend it, so none is printed.
impl fmt::Debug for Pass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Pass({} bytes)", self.0.len())
    }
}

// Names one call to the AI service, which answers the same name twice and charges it once.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CallId(Box<str>);

impl CallId {
    // Sixteen bytes that nobody can guess, since the name alone leads to the answer.
    pub fn new(random: [u8; 16]) -> CallId {
        CallId(format!("{:032x}", u128::from_be_bytes(random)).into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// It leads to one person's call in the AI service's records, so none is printed.
impl fmt::Debug for CallId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CallId(..)")
    }
}

pub trait PassSigner: Send + Sync {
    // Signed for one Echoes call, or refused where the person's answer is not a yes.
    fn sign(&self, account: &AccountId) -> impl Future<Output = Result<Pass, Refusal>> + Send;
}

pub trait Segmenter: Send + Sync {
    // The numbers of the atoms at which an idea starts, asked with `Atoms::PROMPT` about `Atoms::numbered`.
    fn find_starts(
        &self,
        pass: &Pass,
        call: &CallId,
        numbered_atoms: &str,
    ) -> impl Future<Output = Result<Vec<i64>, Refusal>> + Send;
}

pub trait Embedder: Send + Sync {
    // The version it reports, which every vector it gives is stored under.
    fn version(&self) -> impl Future<Output = Result<EmbedVersion, Refusal>> + Send;

    // One vector for each text, in their order, or a refusal where it no longer reports this version.
    fn embed(
        &self,
        version: &EmbedVersion,
        texts: &[&str],
    ) -> impl Future<Output = Result<Vec<Embedding>, Refusal>> + Send;
}

pub trait Curator: Send + Sync {
    // What `CuratorQuestion::PROMPT` makes of the question, each verdict whole or left out.
    fn judge(
        &self,
        pass: &Pass,
        call: &CallId,
        question: &CuratorQuestion,
    ) -> impl Future<Output = Result<Vec<Verdict>, Refusal>> + Send;
}

// The ports of Echoes' tables, each read through the handle `H` its caller holds. One type may stand behind them all.

pub trait EchoAccountRepository<H>: Send + Sync {
    type Fault: Send;

    fn find_account(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<EchoAccount>, Self::Fault>> + Send;

    // Accounts whose Echoes is on, that are not held back and have a page ready, the one served longest ago first.
    fn find_waiting(
        &self,
        handle: &mut H,
        now: EpochMillis,
        offset: usize,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<EchoAccount>, Self::Fault>> + Send;

    // When a paid call was last answered, whoever's, or the first moment of all where none was.
    fn find_paid_at(
        &self,
        handle: &mut H,
    ) -> impl Future<Output = Result<EpochMillis, Self::Fault>> + Send;
}

pub trait EchoPageRepository<H>: Send + Sync {
    type Fault: Send;

    fn find_page(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> impl Future<Output = Result<Option<EchoPage>, Self::Fault>> + Send;

    // Enough of those owed for `DueAccount`: one claimed, and of the ready the newest for each cause, saved lately or not, fresh or not, cut or not, segmented or not.
    fn find_owed(
        &self,
        handle: &mut H,
        account: &AccountId,
        served: &PipelineVersions,
        now: EpochMillis,
    ) -> impl Future<Output = Result<Vec<EchoPage>, Self::Fault>> + Send;

    // The pages of these days, in any order. A day without one is left out.
    fn find_pages(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> impl Future<Output = Result<Vec<EchoPage>, Self::Fault>> + Send;

    // How many of the account's pages hold writing.
    fn count_written(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<usize, Self::Fault>> + Send;

    // What waits in each account that has a page ready, or one whose call got no answer.
    fn find_backlogs(
        &self,
        handle: &mut H,
        now: EpochMillis,
    ) -> impl Future<Output = Result<Vec<Backlog>, Self::Fault>> + Send;

    // Every claim there is, of whichever account.
    fn find_claimed(
        &self,
        handle: &mut H,
    ) -> impl Future<Output = Result<Vec<EchoPage>, Self::Fault>> + Send;

    // Accounts that saved a page since, and hold one with writing that ended under other versions.
    fn find_outdated_accounts(
        &self,
        handle: &mut H,
        served: &PipelineVersions,
        saved_since: EpochMillis,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<AccountId>, Self::Fault>> + Send;
}

pub trait PassageRepository<H>: Send + Sync {
    type Fault: Send;

    // The page's passages in the order it holds them.
    fn find_passages(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
    ) -> impl Future<Output = Result<Vec<StoredPassage>, Self::Fault>> + Send;

    // The account's newest passages placed by this embedder.
    fn find_newest(
        &self,
        handle: &mut H,
        account: &AccountId,
        embed: &EmbedVersion,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<EmbeddedPassage>, Self::Fault>> + Send;
}

pub trait EchoRepository<H>: Send + Sync {
    type Fault: Send;

    // The own echoes of the pages of these days, the newest page's first, those waved away among them.
    fn find_echoes(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: RangeInclusive<Day>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StandingEcho>, Self::Fault>> + Send;

    // The newest days whose pages have an echo of this one.
    fn find_days_pointing_at(
        &self,
        handle: &mut H,
        account: &AccountId,
        day: Day,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<Day>, Self::Fault>> + Send;
}

pub trait DismissalRepository<H>: Send + Sync {
    type Fault: Send;

    // Those whose trigger is one of these, which are the hashes of a page's own passages.
    fn find_dismissals(
        &self,
        handle: &mut H,
        account: &AccountId,
        triggers: &[IdentityHash],
    ) -> impl Future<Output = Result<HashSet<Dismissal>, Self::Fault>> + Send;
}

// All that is written of the six tables, by an admission as by a worker.
pub trait BatchWriter<H>: Send + Sync {
    type Fault: Send;

    // The pages there are of these, held until the caller's transaction ends. They are taken in one pass in the order of their days, or two writers would wait for each other.
    fn lock_pages(
        &self,
        handle: &mut H,
        account: &AccountId,
        locks: &PageLocks,
    ) -> impl Future<Output = Result<Vec<EchoPage>, Self::Fault>> + Send;

    // Whole or not at all, and refused where a row it saves is no more at the version it was loaded at. It holds `EchoBatch::locks` first and saves `EchoBatch::saved_pages`. What names a passage gone by then is left out.
    fn write(
        &self,
        handle: &mut H,
        batch: &EchoBatch,
    ) -> impl Future<Output = Result<(), BatchError<Self::Fault>>> + Send;

    // Every row of the account in every table, its pages held first as `lock_pages` holds them.
    fn erase(
        &self,
        handle: &mut H,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), Self::Fault>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    // The AI service takes a name of 22 to 64 letters, digits, `-` and `_`.
    #[test]
    fn a_call_is_named_by_all_of_its_random_bytes() {
        let mut random = [0; 16];
        random[15] = 10;

        assert_eq!(
            CallId::new(random).as_str(),
            "0000000000000000000000000000000a"
        );
    }

    #[test]
    fn a_pass_no_header_can_hold_is_a_refused_one() {
        for text in ["", "a\nb", "a b", "\u{e9}"] {
            assert_eq!(Pass::new(text), Err(Refusal::PassRefused), "{text:?}");
        }
    }

    #[test]
    fn neither_a_pass_nor_the_name_of_a_call_is_printed() {
        assert_eq!(
            format!("{:?}", Pass::new("signed").unwrap()),
            "Pass(6 bytes)"
        );
        assert_eq!(format!("{:?}", CallId::new([7; 16])), "CallId(..)");
    }
}
