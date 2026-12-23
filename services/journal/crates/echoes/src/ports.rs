use std::collections::HashSet;
use std::fmt;
use std::future::Future;

use pages::clock::EpochMillis;
use pages::day::Day;

use crate::answers::Refusal;
use crate::batch::EchoBatch;
use crate::echo_account::EchoAccount;
use crate::echo_page::EchoPage;
use crate::errors::BatchError;
use crate::ids::AccountId;
use crate::passages::IdentityHash;
use crate::reconcile::StoredPassage;
use crate::retrieval::{EmbeddedPassage, Embedding};
use crate::selection::Dismissal;
use crate::verdicts::{CuratorQuestion, Verdict};
use crate::versions::{EmbedVersion, PipelineVersions};

// The platform's word that one call may be made for one account. It is used for that call and never kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Pass(Box<str>);

impl Pass {
    pub fn new(text: &str) -> Pass {
        Pass(text.into())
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
    pub fn new(id: &str) -> CallId {
        CallId(id.into())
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

// The ports of Echoes' tables, each read through the handle `H` its caller holds.

pub trait EchoAccountRepository<H>: Send + Sync {
    type Fault: Send;

    fn find(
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
}

pub trait EchoPageRepository<H>: Send + Sync {
    type Fault: Send;

    fn find(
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
    fn find_all(
        &self,
        handle: &mut H,
        account: &AccountId,
        days: &[Day],
    ) -> impl Future<Output = Result<Vec<EchoPage>, Self::Fault>> + Send;

    // Every claim there is, for a start to release.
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
    fn find_on(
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
    fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        triggers: &[IdentityHash],
    ) -> impl Future<Output = Result<HashSet<Dismissal>, Self::Fault>> + Send;
}

pub trait BatchWriter<H>: Send + Sync {
    type Fault: Send;

    // Whole or not at all: each echo's two pages locked, in day order, the rows at the versions loaded, and the reopenings last.
    fn write(
        &self,
        handle: &mut H,
        batch: &EchoBatch,
    ) -> impl Future<Output = Result<(), BatchError<Self::Fault>>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_a_pass_nor_the_name_of_a_call_is_printed() {
        assert_eq!(format!("{:?}", Pass::new("signed")), "Pass(6 bytes)");
        assert_eq!(format!("{:?}", CallId::new("call-1")), "CallId(..)");
    }
}
