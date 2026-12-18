use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, StateObject};
use sync_memory::store::MemoryProductStorage;
use sync_server::errors::StoreFault;
use sync_server::ports::product::Change;

use crate::projection::ProbeProjection;
use crate::tables::{Branch, Finding, ProbeTables, ProbeWrite};

// The probe's tables as the memory store holds them: one copy-on-write table of three books, and the
// findings projected from the rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryProbeTables {
    receipts: BTreeMap<ScopeKey, BTreeMap<Box<str>, Box<str>>>,
    copies: BTreeMap<ScopeKey, BTreeMap<Box<str>, Box<str>>>,
    branches: BTreeMap<ScopeKey, BTreeMap<Box<str>, Branch>>,
    findings: BTreeMap<ScopeKey, ScopeFindings>,
}

// One scope's findings by type and record, and the indexes its commands walk: the open runs, those
// that say when they started by that time, and the records a type holds at each value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScopeFindings {
    by_record: BTreeMap<(Box<str>, RecordId), Finding>,
    open_runs: BTreeSet<RecordId>,
    started: BTreeSet<(EpochMs, RecordId)>,
    by_value: BTreeMap<(Box<str>, Canonical), BTreeSet<RecordId>>,
}

impl ScopeFindings {
    // The record leaves the places its earlier finding held, and takes those of its new one.
    pub fn put(&mut self, type_name: &str, id: &RecordId, finding: Option<&Finding>) {
        let record = (Box::from(type_name), id.clone());
        match self.by_record.remove(&record) {
            Some(Finding::OpenRun { started_at }) => {
                self.open_runs.remove(id);
                if let Some(at) = started_at {
                    self.started.remove(&(at, id.clone()));
                }
            }
            Some(Finding::Value(value)) => {
                let at_value = (Box::from(type_name), value);
                let holders = self.by_value.entry(at_value.clone()).or_default();
                holders.remove(id);
                if holders.is_empty() {
                    self.by_value.remove(&at_value);
                }
            }
            None => {}
        }

        let Some(finding) = finding else {
            return;
        };
        match finding {
            Finding::OpenRun { started_at } => {
                self.open_runs.insert(id.clone());
                if let Some(at) = started_at {
                    self.started.insert((*at, id.clone()));
                }
            }
            Finding::Value(value) => {
                let at_value = (Box::from(type_name), value.clone());
                self.by_value.entry(at_value).or_default().insert(id.clone());
            }
        }
        self.by_record.insert(record, finding.clone());
    }

    pub fn is_empty(&self) -> bool {
        self.by_record.is_empty()
    }

    pub fn open_run(&self) -> Option<&RecordId> {
        self.open_runs.first()
    }

    pub fn runs_started_by(&self, at: EpochMs) -> BTreeSet<&RecordId> {
        self.started.iter().take_while(|(started, _)| *started <= at).map(|(_, id)| id).collect()
    }

    pub fn holder(&self, type_name: &str, value: &Canonical) -> Option<&RecordId> {
        self.by_value.get(&(Box::from(type_name), value.clone()))?.first()
    }
}

impl MemoryProbeTables {
    pub fn receipt(&self, scope: &ScopeKey, called: &str) -> Option<&str> {
        let resolved = self.receipts.get(scope)?.get(called)?;
        Some(resolved)
    }

    pub fn copy(&self, scope: &ScopeKey, dst: &str) -> Option<&str> {
        let src = self.copies.get(scope)?.get(dst)?;
        Some(src)
    }

    pub fn branch(&self, scope: &ScopeKey, child: &str) -> Option<&Branch> {
        self.branches.get(scope)?.get(child)
    }

    pub fn findings(&self, scope: &ScopeKey) -> Option<&ScopeFindings> {
        self.findings.get(scope)
    }

    // Every row as the write that puts it, book by book.
    pub fn writes(&self) -> Vec<ProbeWrite> {
        let receipts = self.receipts.iter().flat_map(|(scope, receipts)| {
            receipts.iter().map(|(called, resolved)| ProbeWrite::Receipt {
                scope: scope.clone(),
                called: called.clone(),
                resolved: resolved.clone(),
            })
        });

        let copies = self.copies.iter().flat_map(|(scope, copies)| {
            copies.iter().map(|(dst, src)| ProbeWrite::Copy {
                scope: scope.clone(),
                dst: dst.clone(),
                src: src.clone(),
            })
        });

        let branches = self.branches.iter().flat_map(|(scope, branches)| {
            branches.iter().map(|(child, branch)| ProbeWrite::Branch {
                scope: scope.clone(),
                child: child.clone(),
                branch: branch.clone(),
            })
        });

        let findings = self.findings.iter().flat_map(|(scope, findings)| {
            findings.by_record.iter().map(|((type_name, id), finding)| ProbeWrite::Finding {
                scope: scope.clone(),
                type_name: type_name.clone(),
                id: id.clone(),
                finding: Some(finding.clone()),
            })
        });

        receipts.chain(copies).chain(branches).chain(findings).collect()
    }

    pub fn apply(&mut self, writes: &[ProbeWrite]) {
        for write in writes {
            match write {
                ProbeWrite::Receipt {
                    scope,
                    called,
                    resolved,
                } => {
                    let receipts = self.receipts.entry(scope.clone()).or_default();
                    receipts.insert(called.clone(), resolved.clone());
                }
                ProbeWrite::Copy { scope, dst, src } => {
                    let copies = self.copies.entry(scope.clone()).or_default();
                    copies.insert(dst.clone(), src.clone());
                }
                ProbeWrite::Branch {
                    scope,
                    child,
                    branch,
                } => {
                    let branches = self.branches.entry(scope.clone()).or_default();
                    branches.insert(child.clone(), branch.clone());
                }
                ProbeWrite::Finding {
                    scope,
                    type_name,
                    id,
                    finding,
                } => {
                    let findings = self.findings.entry(scope.clone()).or_default();
                    findings.put(type_name, id, finding.as_ref());
                    if findings.is_empty() {
                        self.findings.remove(scope);
                    }
                }
            }
        }
    }

    pub fn purge(&mut self, scopes: &[ScopeKey]) {
        for scope in scopes {
            self.receipts.remove(scope);
            self.copies.remove(scope);
            self.branches.remove(scope);
            self.findings.remove(scope);
        }
    }

    pub fn forget(&mut self, account: &AccountId) {
        let named: BTreeSet<ScopeKey> = self
            .receipts
            .keys()
            .chain(self.copies.keys())
            .chain(self.branches.keys())
            .chain(self.findings.keys())
            .filter(|scope| scope.place().account() == Some(account))
            .cloned()
            .collect();
        let named: Vec<ScopeKey> = named.into_iter().collect();
        self.purge(&named);
    }
}

// A book of the probe's tables, named as a server state's product section names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeBook {
    Receipts,
    Copies,
    Branches,
}

impl ProbeBook {
    pub const ALL: [Self; 3] = [Self::Receipts, Self::Copies, Self::Branches];

    pub fn name(self) -> &'static str {
        match self {
            Self::Receipts => "receipts",
            Self::Copies => "copies",
            Self::Branches => "branches",
        }
    }
}

impl ProductSection for MemoryProbeTables {
    // Each book by scope: a receipt names the run, a copy its source, a branch `{parent, title}`. The
    // findings are no part of the section: they are projected from the rows, as an admission's are.
    fn seeded(
        section: StateObject<'_>,
        registry: &Registry,
        rows: &[Change],
    ) -> Result<Self, StateError> {
        let section = section.only(&ProbeBook::ALL.map(ProbeBook::name))?;
        let projection = ProbeProjection::new(registry)
            .map_err(|error| section.fault(StateFault::Product(error.to_string().into())))?;

        let mut writes = Vec::new();
        for book in ProbeBook::ALL {
            let scopes = section.section(book.name())?;
            for (key, rows) in scopes.entries() {
                let rows = StateObject::new(&scopes.at(key), rows)?;
                let scope =
                    ScopeKey::parse(key).map_err(|error| rows.fault(StateFault::Id(error)))?;

                for (id, row) in rows.entries() {
                    let place = rows.at(id);
                    let scope = scope.clone();
                    let write = match book {
                        ProbeBook::Receipts => {
                            let Some(resolved) = row.as_str() else {
                                return Err(StateError::not_a(&place, "a run id", row));
                            };
                            let called = id.clone();
                            let resolved = resolved.into();
                            ProbeWrite::Receipt {
                                scope,
                                called,
                                resolved,
                            }
                        }
                        ProbeBook::Copies => {
                            let Some(src) = row.as_str() else {
                                return Err(StateError::not_a(&place, "a source id", row));
                            };
                            let dst = id.clone();
                            let src = src.into();
                            ProbeWrite::Copy { scope, dst, src }
                        }
                        ProbeBook::Branches => {
                            let branch =
                                StateObject::new(&place, row)?.only(&["parent", "title"])?;
                            let child = id.clone();
                            let branch =
                                Branch::new(branch.string("parent")?, branch.string("title")?);
                            ProbeWrite::Branch {
                                scope,
                                child,
                                branch,
                            }
                        }
                    };

                    writes.push(write);
                }
            }
        }

        let mut tables = Self::default();
        tables.apply(&writes);
        tables.apply(&projection.findings(rows));
        Ok(tables)
    }

    // Each book by scope, leaving out an empty one.
    fn section(&self) -> Object {
        let receipts = self.receipts.iter().map(|(scope, receipts)| {
            let rows = receipts
                .iter()
                .map(|(called, resolved)| (called.clone(), Json::String(resolved.clone())));
            (
                scope.as_str().into(),
                Json::Object(Object::new(rows.collect())),
            )
        });

        let copies = self.copies.iter().map(|(scope, copies)| {
            let rows = copies.iter().map(|(dst, src)| (dst.clone(), Json::String(src.clone())));
            (
                scope.as_str().into(),
                Json::Object(Object::new(rows.collect())),
            )
        });

        let branches = self.branches.iter().map(|(scope, branches)| {
            let rows = branches.iter().map(|(child, branch)| {
                let members = BTreeMap::from([
                    (Box::from("parent"), Json::String(branch.parent().into())),
                    (Box::from("title"), Json::String(branch.title().into())),
                ]);
                (child.clone(), Json::Object(Object::new(members)))
            });
            (
                scope.as_str().into(),
                Json::Object(Object::new(rows.collect())),
            )
        });

        let books = [
            (ProbeBook::Receipts, Object::new(receipts.collect())),
            (ProbeBook::Copies, Object::new(copies.collect())),
            (ProbeBook::Branches, Object::new(branches.collect())),
        ];
        let held = books.into_iter().filter(|(_, rows)| !rows.members().is_empty());
        Object::new(held.map(|(book, rows)| (Box::from(book.name()), Json::Object(rows))).collect())
    }
}

// A memory write's product storage reads the probe's table with its own writes; its commit installs it.
impl ProbeTables for MemoryProductStorage<MemoryProbeTables> {
    fn find_receipt(
        &mut self,
        scope: &ScopeKey,
        called: &str,
    ) -> impl Future<Output = Result<Option<Box<str>>, StoreFault>> + Send {
        let resolved = self.product().receipt(scope, called).map(Box::from);
        ready(Ok(resolved))
    }

    fn find_copy(
        &mut self,
        scope: &ScopeKey,
        dst: &str,
    ) -> impl Future<Output = Result<Option<Box<str>>, StoreFault>> + Send {
        let src = self.product().copy(scope, dst).map(Box::from);
        ready(Ok(src))
    }

    fn find_branch(
        &mut self,
        scope: &ScopeKey,
        child: &str,
    ) -> impl Future<Output = Result<Option<Branch>, StoreFault>> + Send {
        let branch = self.product().branch(scope, child).cloned();
        ready(Ok(branch))
    }

    fn find_open_run(
        &mut self,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<Option<RecordId>, StoreFault>> + Send {
        let open = self.product().findings(scope).and_then(ScopeFindings::open_run).cloned();
        ready(Ok(open))
    }

    fn find_runs_started_by(
        &mut self,
        scope: &ScopeKey,
        at: EpochMs,
    ) -> impl Future<Output = Result<Vec<RecordId>, StoreFault>> + Send {
        let started = self.product().findings(scope).map(|findings| findings.runs_started_by(at));
        ready(Ok(started.into_iter().flatten().cloned().collect()))
    }

    fn find_by_value(
        &mut self,
        scope: &ScopeKey,
        type_name: &str,
        value: &Canonical,
    ) -> impl Future<Output = Result<Option<RecordId>, StoreFault>> + Send {
        let findings = self.product().findings(scope);
        let holder = findings.and_then(|findings| findings.holder(type_name, value)).cloned();
        ready(Ok(holder))
    }

    // No write leaves the table shared, so a transaction that writes nothing still commits as is.
    fn write(
        &mut self,
        writes: &[ProbeWrite],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        if writes.is_empty() {
            return ready(Ok(()));
        }

        self.product_mut().apply(writes);
        ready(Ok(()))
    }

    fn purge(
        &mut self,
        scopes: &[ScopeKey],
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        if scopes.is_empty() {
            return ready(Ok(()));
        }

        self.product_mut().purge(scopes);
        ready(Ok(()))
    }

    fn forget(
        &mut self,
        account: &AccountId,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        self.product_mut().forget(account);
        ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::slice;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    use sync_core::errors::IdError;
    use sync_core::id::{AccountId, ProductName};
    use sync_memory::store::MemoryStore;
    use sync_memory::tables::{AccountTable, Tables};
    use sync_server::errors::{AdapterReport, TransientCause};
    use sync_server::ports::product::Projection;
    use sync_server::ports::store::{
        Batch, Epoch, ReadTransaction, ScopeHead, Store, WriteTransaction,
    };

    use super::*;
    use crate::binding::ProbeBinding;

    fn finished<F: Future>(future: F) -> F::Output {
        let mut context = Context::from_waker(Waker::noop());
        match pin!(future).poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => unreachable!("a memory store future is ready when made"),
        }
    }

    #[test]
    fn a_probe_write_commits_with_the_engines_writes_or_not_at_all() {
        let tables = Tables::new(
            Epoch::new("ep-1").unwrap(),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let binding = ProbeBinding::new().unwrap();
        let store = MemoryStore::new(Arc::clone(binding.registry()), tables);
        let projection = ProbeProjection::new(binding.registry()).unwrap();

        let account = AccountId::new("John Doe").unwrap();
        let created = ScopeHead::product(account, ProductName::new("probe").unwrap());
        let scope = created.key().clone();

        let receipt = ProbeWrite::Receipt {
            scope: scope.clone(),
            called: "run00001".into(),
            resolved: "run00002".into(),
        };
        let copy = ProbeWrite::Copy {
            scope: scope.clone(),
            dst: "b_00000002".into(),
            src: "b_00000001".into(),
        };

        let mut first = finished(store.maintain()).unwrap();
        let mut second = finished(store.maintain()).unwrap();
        let mut idle = finished(store.maintain()).unwrap();

        finished(projection.write(vec![receipt.clone()], first.product_storage())).unwrap();
        finished(projection.write(Vec::new(), idle.product_storage())).unwrap();
        finished(second.product_storage().write(&[copy])).unwrap();

        let first_reads =
            finished(first.product_storage().find_receipt(&scope, "run00001")).unwrap();
        let second_reads =
            finished(second.product_storage().find_receipt(&scope, "run00001")).unwrap();

        let mut batch = Batch::new();
        batch.put_scope(created.clone());
        let first_commit = finished(first.commit(batch));
        let second_commit = finished(second.commit(Batch::new()));
        let idle_commit = finished(idle.commit(Batch::new()));

        let mut read = finished(store.read()).unwrap();
        let heads = finished(read.find_scopes(slice::from_ref(&scope))).unwrap();

        let lost = AdapterReport::new("memory", "a transaction begun at commit 0 met commit 1");
        let mut committed = MemoryProbeTables::default();
        committed.apply(&[receipt]);
        assert_eq!(first_reads.as_deref(), Some("run00002"));
        assert_eq!(second_reads, None);
        assert_eq!(first_commit, Ok(()));
        assert_eq!(
            second_commit,
            Err(StoreFault::Transient(TransientCause::Serialization(lost)))
        );
        assert_eq!(idle_commit, Ok(()));
        assert_eq!(heads, [created]);
        assert_eq!(read.product(), &committed);
    }

    #[test]
    fn a_probe_section_is_refused_where_it_breaks() {
        let sections = [
            r#"{"boards": {}}"#,
            r#"{"receipts": {"acct:John Doe": {}}}"#,
            r#"{"receipts": {"acct:John Doe/probe": {"run00001": 1}}}"#,
            r#"{"branches": {"acct:John Doe/probe": {"b_00000002": {"parent": "b_00000001"}}}}"#,
        ];

        let binding = ProbeBinding::new().unwrap();
        let refusals: Vec<StateError> = sections
            .map(|section| {
                let section = Json::parse(section.as_bytes()).unwrap();
                let section = StateObject::new("state.product", &section).unwrap();
                MemoryProbeTables::seeded(section, binding.registry(), &[]).err().unwrap()
            })
            .into_iter()
            .collect();

        assert_eq!(
            refusals,
            [
                StateError::new("state.product", StateFault::UnknownMember("boards".into())),
                StateError::new(
                    "state.product.receipts.acct:John Doe",
                    StateFault::Id(IdError::ScopeKey("acct:John Doe".into()))
                ),
                StateError::not_a(
                    "state.product.receipts.acct:John Doe/probe.run00001",
                    "a run id",
                    &Json::parse(b"1").unwrap()
                ),
                StateError::new(
                    "state.product.branches.acct:John Doe/probe.b_00000002",
                    StateFault::MissingMember("title".into())
                ),
            ]
        );
    }
}
