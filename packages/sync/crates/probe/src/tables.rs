use std::future::Future;

use sync_core::id::ScopeKey;
use sync_server::errors::StoreFault;

// The probe's storage, which each store's write transaction implements: receipts, copies, branches.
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

    fn write(
        &mut self,
        writes: &[ProbeWrite],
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

// One row a probe command or the projection writes into the probe's tables.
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
}
