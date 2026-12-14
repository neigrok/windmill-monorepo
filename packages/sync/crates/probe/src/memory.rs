use std::collections::BTreeMap;
use std::future::{Future, ready};

use sync_core::id::ScopeKey;
use sync_core::json::{Json, Object};
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::{ProductSection, StateObject};
use sync_memory::store::MemoryWrite;
use sync_server::errors::StoreFault;

use crate::tables::{Branch, ProbeTables, ProbeWrite};

// The probe's tables as the memory store holds them: one copy-on-write table of three books.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryProbeTables {
    receipts: BTreeMap<ScopeKey, BTreeMap<Box<str>, Box<str>>>,
    copies: BTreeMap<ScopeKey, BTreeMap<Box<str>, Box<str>>>,
    branches: BTreeMap<ScopeKey, BTreeMap<Box<str>, Branch>>,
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

        receipts.chain(copies).chain(branches).collect()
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
            }
        }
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
    // Each book by scope: a receipt names the run, a copy its source, a branch `{parent, title}`.
    fn seeded(section: StateObject<'_>) -> Result<Self, StateError> {
        let section = section.only(&ProbeBook::ALL.map(ProbeBook::name))?;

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

// The memory transaction reads the probe's table with its own writes; its commit installs it.
impl ProbeTables for MemoryWrite<MemoryProbeTables> {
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
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::slice;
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
    use crate::projection::ProbeProjection;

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
            Epoch::new("ep-1"),
            AccountTable::default(),
            MemoryProbeTables::default(),
        );
        let store = MemoryStore::new(tables);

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

        let mut first = finished(store.write()).unwrap();
        let mut second = finished(store.write()).unwrap();
        let mut idle = finished(store.write()).unwrap();

        finished(ProbeProjection::new().write(vec![receipt.clone()], &mut first)).unwrap();
        finished(ProbeProjection::new().write(Vec::new(), &mut idle)).unwrap();
        finished(second.write(&[copy])).unwrap();

        let first_reads = finished(first.find_receipt(&scope, "run00001")).unwrap();
        let second_reads = finished(second.find_receipt(&scope, "run00001")).unwrap();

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

        let refusals: Vec<StateError> = sections
            .map(|section| {
                let section = Json::parse(section.as_bytes()).unwrap();
                let section = StateObject::new("state.product", &section).unwrap();
                MemoryProbeTables::seeded(section).err().unwrap()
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
