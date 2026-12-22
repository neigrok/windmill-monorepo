use std::io::BufRead;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::limits::{TOOL_SLICE_BYTES, TOOL_SLICE_ROWS};
use sync_server::errors::StoreFault;
use sync_server::ports::store::{Account, Batch, Epoch, WriteTransaction};

use crate::claims::PgClaims;
use crate::import::checks::{ImportChecks, ImportWrite};
use crate::import::errors::ImportError;
use crate::import::form::{ImportLines, ImportTotals};
use crate::store::PgWrite;
use crate::visibility::VisibilityRules;

// Fills a store from another's, whole or not at all, under a new epoch; no replica, result or request comes with it.
pub struct ImportStore {
    server_now: EpochMs,
}

impl ImportStore {
    pub fn new(server_now: EpochMs) -> Self {
        Self { server_now }
    }

    // Checked by the filled store's registry; returns the transaction with the engine's part written, or rolls it back.
    pub async fn run(
        &self,
        mut write: PgWrite,
        input: &mut (dyn BufRead + Send),
    ) -> Result<(PgWrite, Imported), ImportError> {
        match self.fill(&mut write, input).await {
            Ok(imported) => Ok((write, imported)),
            Err(error) => {
                let _ = write.rollback().await;
                Err(error)
            }
        }
    }

    // Reads the input once, writing each slice while nothing is wrong, and after a first fault reads on for the rest.
    async fn fill(
        &self,
        write: &mut PgWrite,
        input: &mut (dyn BufRead + Send),
    ) -> Result<Imported, ImportError> {
        if !PgClaims::new(write.connection()).take_for_transaction().await? {
            return Err(ImportError::Claimed);
        }
        if write.scopes().holds_any().await? {
            return Err(ImportError::Occupied);
        }
        let registry = Arc::clone(write.registry());
        let epoch = write.meta().renew(&VisibilityRules::new(&registry)).await?;
        let closed = write.read_own().find_closed_accounts().await?;

        let mut lines = ImportLines::new(input);
        let mut checks = ImportChecks::new(&registry, self.server_now, closed);
        let mut slice = ImportSlice::new();
        while !checks.is_full()
            && let Some(line) = lines.read().map_err(ImportError::Input)?
        {
            let Some(entry) = checks.read(&line) else {
                continue;
            };
            if checks.has_faults() {
                continue;
            }

            slice.push(entry, line.bytes());
            if slice.is_full() {
                slice.write(write).await?;
                slice = ImportSlice::new();
            }
        }

        let totals = checks.finish().map_err(ImportError::Refused)?;
        slice.write(write).await?;
        Ok(Imported { epoch, totals })
    }
}

// What a filled store holds, under its epoch.
#[derive(Debug, PartialEq)]
pub struct Imported {
    epoch: Epoch,
    totals: ImportTotals,
}

impl Imported {
    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    pub fn totals(&self) -> ImportTotals {
        self.totals
    }
}

// Entries written at once, each table by one statement.
struct ImportSlice {
    accounts: Vec<Account>,
    batch: Batch,
    entries: usize,
    bytes: usize,
}

impl ImportSlice {
    fn new() -> Self {
        Self {
            accounts: Vec::new(),
            batch: Batch::new(),
            entries: 0,
            bytes: 0,
        }
    }

    fn push(&mut self, entry: ImportWrite, bytes: usize) {
        self.entries += 1;
        self.bytes += bytes;

        match entry {
            ImportWrite::Account(account) => self.accounts.push(account),
            ImportWrite::Scope(head) => self.batch.put_scope(head),
            ImportWrite::Row(row) => self.batch.put_row(*row),
            ImportWrite::Revision(revision) => self.batch.keep_revision(revision),
        }
    }

    fn is_full(&self) -> bool {
        self.entries >= TOOL_SLICE_ROWS || self.bytes >= TOOL_SLICE_BYTES.get()
    }

    async fn write(self, write: &mut PgWrite) -> Result<(), StoreFault> {
        write.accounts().put(&self.accounts).await?;
        write.apply(self.batch).await
    }
}
