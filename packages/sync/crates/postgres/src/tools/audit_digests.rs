use std::collections::BTreeMap;
use std::ops::DerefMut;
use std::sync::Arc;

use sqlx::PgConnection;
use sync_core::declarations::registry::Registry;
use sync_core::seq::Seq;
use sync_server::errors::StoreFault;
use sync_server::ports::store::RowWrite;

use crate::errors::{StoreFinding, StoreFindings, StoredRowFault};
use crate::rows::{PgRows, RowMark, SlicedRow};
use crate::scope_sums::ScopeSums;
use crate::scopes::PgScopes;
use crate::store::PgRead;

// Every scope's head held against what its rows come to, and every row read as the engine would read it: in
// one snapshot, so a store that is served meanwhile is audited as it stood at the start. A tool audits its own
// write before it commits, on the write's connection.
pub struct DigestAudit<C = sqlx::Transaction<'static, sqlx::Postgres>> {
    read: PgRead<C>,
    registry: Arc<Registry>,
    after_scope: i64,
    after_row: RowMark,
    scopes: usize,
    rows: usize,
    findings: StoreFindings,
}

impl<C: DerefMut<Target = PgConnection> + Send> DigestAudit<C> {
    pub fn new(read: PgRead<C>) -> Self {
        Self {
            registry: Arc::clone(read.registry()),
            read,
            after_scope: 0,
            after_row: RowMark::new(0, "", &[]),
            scopes: 0,
            rows: 0,
            findings: StoreFindings::new(),
        }
    }

    // The next slice of scopes with all their rows, until every scope is read: whether there was one.
    pub async fn next(&mut self) -> Result<bool, StoreFault> {
        let mut scopes = PgScopes::new(self.read.connection(), &self.registry);
        let heads = scopes.read_slice(self.after_scope).await?;
        let Some(last) = heads.last() else {
            return Ok(false);
        };
        self.after_scope = last.id();
        self.scopes += heads.len();

        let head_seqs: BTreeMap<i64, Seq> = heads
            .iter()
            .filter_map(|sliced| sliced.head().ok().map(|head| (sliced.id(), head.seq())))
            .collect();
        let mut summed: BTreeMap<i64, ScopeSums<'_>> = BTreeMap::new();
        loop {
            let mut rows = PgRows::new(self.read.connection(), &self.registry);
            let slice = rows.read_slice(&self.after_row, self.after_scope).await?;
            let Some(last) = slice.last() else {
                break;
            };
            self.after_row = last.mark().clone();
            self.rows += slice.len();

            for row in slice {
                let scope_id = row.mark().scope_id();
                let sums = summed.entry(scope_id).or_insert_with(|| ScopeSums::new(&self.registry));
                let head_seq = head_seqs.get(&scope_id).copied();
                if let Some(fault) = Self::sum_row(&row, head_seq, sums) {
                    self.findings.add(StoreFinding::Row {
                        scope: row.scope().to_owned(),
                        mark: row.mark().clone(),
                        fault,
                    });
                }
            }
        }

        for sliced in heads {
            let scope = sliced.key().to_owned();
            let sums = summed.remove(&sliced.id());
            let sums = sums.unwrap_or_else(|| ScopeSums::new(&self.registry));
            let head = match sliced.into_head() {
                Ok(head) => head,
                Err(fault) => {
                    self.findings.add(StoreFinding::Unreadable { scope, fault });
                    continue;
                }
            };
            for difference in sums.find_differences(&head) {
                let scope = scope.clone();
                self.findings.add(StoreFinding::Head { scope, difference });
            }
        }
        Ok(true)
    }

    // The row added to what its scope comes to, and why the engine would not have left it so, if it would
    // not: it reads its record, writes it again alike, and has counted its seq in the scope's head.
    pub fn sum_row(
        row: &SlicedRow<'_>,
        head_seq: Option<Seq>,
        sums: &mut ScopeSums<'_>,
    ) -> Option<StoredRowFault> {
        let read = row.stored().and_then(|stored| Ok((stored.stored()?, stored)));
        let (read, stored) = match read {
            Ok(read) => read,
            Err(fault) => {
                sums.add_unread(row.kept_hash());
                return Some(StoredRowFault::Unreadable(fault));
            }
        };
        sums.add(read.record(), row.kept_hash());

        let written = RowWrite::from_stored(stored.address().scope().clone(), &read);
        if *written.stored_row() != stored {
            return Some(StoredRowFault::Rewritten);
        }
        if let Some(column) = row.find_other_column(&written) {
            return Some(StoredRowFault::Derived { column });
        }
        let head_seq = head_seq.filter(|head_seq| read.seq() > *head_seq)?;
        Some(StoredRowFault::PastHead {
            seq: read.seq(),
            head_seq,
        })
    }

    pub fn scopes(&self) -> usize {
        self.scopes
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn findings(&self) -> &StoreFindings {
        &self.findings
    }
}
