use sqlx::PgConnection;
use sync_server::ports::store::{RowWrite, Store};

use crate::claims::PgClaims;
use crate::errors::{StoreFinding, StoreFindings, StoredRowFault, ToolError, store_fault};
use crate::meta::PgMeta;
use crate::rows::{PgRows, RowMark};
use crate::store::PgStore;
use crate::visibility::{StaleVisibility, VisibilityRules};

// Every row's `visible` flag, derived again by the registry's rules, by the one session that has the store.
pub struct RebuildVisibility<'s> {
    store: &'s PgStore,
    session: PgConnection,
}

impl<'s> RebuildVisibility<'s> {
    // Refused while a service or another tool has the store.
    pub async fn new(store: &'s PgStore) -> Result<Self, ToolError> {
        let mut session = store.pool().acquire().await.map_err(store_fault)?.detach();
        if !PgClaims::new(&mut session).take().await? {
            return Err(ToolError::Claimed);
        }

        Ok(Self { store, session })
    }

    // In slices, each committed by itself: none is written once the claim is lost. A stale type's old rule
    // leaves the record first and its new one enters it last, so a rebuild cut short lets no service in, of
    // either registry, until one has run to its end. What it comes to is counted into `rebuilt` as it goes, so
    // a rebuild cut short still tells how far it came.
    pub async fn run(mut self, rebuilt: &mut RebuiltVisibility) -> Result<(), ToolError> {
        let recorded = PgMeta::new(&mut self.session).lock_visibility().await?;
        let declared = VisibilityRules::new(self.store.registry());
        let held_types = PgRows::new(&mut self.session, self.store.registry())
            .find_held_types(&declared.type_names())
            .await?;
        let stale = declared.find_stale(&recorded, &held_types);
        let kept = recorded.without(&stale);
        rebuilt.add_stale(stale);

        PgMeta::new(&mut self.session).put_visibility(&kept).await?;
        self.derive_again(rebuilt).await?;
        PgMeta::new(&mut self.session).put_visibility(&declared.over(&kept)).await?;
        PgClaims::new(&mut self.session).give_up().await?;

        Ok(())
    }

    // A walk of the whole store, each flag written where it is wrong. A row that cannot be read has no flag
    // to derive, and no read of it succeeds either: it keeps the one it has, and the walk goes on.
    async fn derive_again(&mut self, rebuilt: &mut RebuiltVisibility) -> Result<(), ToolError> {
        let mut after = RowMark::new(0, "", &[]);
        loop {
            let mut rows = PgRows::new(&mut self.session, self.store.registry());
            let slice = rows.read_slice(&after, i64::MAX).await?;
            let Some(last) = slice.last() else {
                return Ok(());
            };
            after = last.mark().clone();
            rebuilt.add_read(slice.len());

            let mut flags = Vec::new();
            for row in slice {
                match row.stored().and_then(RowWrite::decoded) {
                    Ok(written) if written.visible() == row.visible() => {}
                    Ok(written) => flags.push((row.mark().clone(), written.visible())),
                    Err(fault) => rebuilt.add_unreadable(StoreFinding::Row {
                        scope: row.scope().to_owned(),
                        mark: row.mark().clone(),
                        fault: StoredRowFault::Unreadable(fault),
                    }),
                }
            }
            if flags.is_empty() {
                continue;
            }

            let mut rows = PgRows::new(&mut self.session, self.store.registry());
            let changed = rows.put_visible(&flags).await?;
            rebuilt.add_changed(changed);
        }
    }
}

// What a rebuild came to: the types whose rule had changed, the rows it read, how many flags were wrong,
// and the rows whose flag it could not derive.
#[derive(Debug, Default, PartialEq)]
pub struct RebuiltVisibility {
    stale: Vec<StaleVisibility>,
    rows: usize,
    changed: u64,
    unreadable: StoreFindings,
}

impl RebuiltVisibility {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_stale(&mut self, stale: Vec<StaleVisibility>) {
        self.stale.extend(stale);
    }

    pub fn add_read(&mut self, rows: usize) {
        self.rows += rows;
    }

    pub fn add_changed(&mut self, flags: u64) {
        self.changed += flags;
    }

    pub fn add_unreadable(&mut self, row: StoreFinding) {
        self.unreadable.add(row);
    }

    pub fn stale(&self) -> &[StaleVisibility] {
        &self.stale
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn changed(&self) -> u64 {
        self.changed
    }

    pub fn unreadable(&self) -> &StoreFindings {
        &self.unreadable
    }
}
