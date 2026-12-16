use std::future::Future;

use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_server::errors::StoreFault;

// The probe's storage, which each store's write transaction implements: what its commands keep of
// their calls, and what they find an alive record by.
pub trait ProbeTables: Send {
    fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> impl Future<Output = Result<Option<Box<str>>, StoreFault>> + Send;

    fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> impl Future<Output = Result<Option<Box<str>>, StoreFault>> + Send;

    fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> impl Future<Output = Result<Option<Branch>, StoreFault>> + Send;

    // The least open run of the scope.
    fn find_open_run(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<Option<RecordId>, StoreFault>> + Send;

    // The scope's open runs that started by this time, by id.
    fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> impl Future<Output = Result<Vec<RecordId>, StoreFault>> + Send;

    // The least alive record of the type found by this value: a board by its owner, a tag by its label.
    fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> impl Future<Output = Result<Option<RecordId>, StoreFault>> + Send;

    fn write(
        &mut self,
        writes: &[ProbeWrite],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Everything the tables keep of these scopes, deleted.
    fn purge(&mut self, scopes: &[ScopeKey])
    -> impl Future<Output = Result<(), StoreFault>> + Send;

    // Everything the tables keep of the scopes whose keys name the account, deleted: its product's, with
    // the boards that list its trees, and its overlays'.
    fn forget(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send;
}

// Where a branch came from: the board it branched off, and the title it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    parent: Box<str>,
    title: Box<str>,
}

impl Branch {
    pub fn new(parent: &str, title: &str) -> Self {
        Self {
            parent: parent.into(),
            title: title.into(),
        }
    }

    pub fn parent(&self) -> &str {
        &self.parent
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

// What a command finds an alive record by: an open run by when it started, a board by the step that
// owns it, a tag by its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    OpenRun { started_at: Option<EpochMs> },
    Value(Canonical),
}

// One row a probe command or the projection writes; a record without a finding leaves the findings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeWrite {
    Receipt {
        scope: ScopeKey,
        called: Box<str>,
        resolved: Box<str>,
    },
    Copy {
        scope: ScopeKey,
        dst: Box<str>,
        src: Box<str>,
    },
    Branch {
        scope: ScopeKey,
        child: Box<str>,
        branch: Branch,
    },
    Finding {
        scope: ScopeKey,
        type_name: Box<str>,
        id: RecordId,
        finding: Option<Finding>,
    },
}
