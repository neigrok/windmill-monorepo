use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::errors::BodyError;
use crate::model::cursor_rec::CursorRec;
use crate::model::references::RecordName;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::entity::Entity;
use crate::store::key::Handle;
use crate::store::selection::KeySet;
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// How many records of a capped type a scope shows in what is stored, which is what a cap is held against. The type's rows are not loaded for it: the scope's cursor counts the confirmed ones, and what is queued for the scope sets that count right. It is asked from a commit's first load on, since the queue is read in two loads and the rows after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredCount(u64);

impl StoredCount {
    // The count from what the cursor counts of the type's confirmed records and the records of the type the queue names, with their rows and as what is stored holds them: each such record counts as what is stored shows it, in place of how its row counted.
    pub fn new(confirmed: u64, queued: &ViewSource, stored: &View) -> Self {
        let counted_as_rows = queued.rows().iter().filter(|row| row.counted().is_some()).count();
        let shown = stored.records().iter().filter(|record| record.is_visible()).count();

        let others = confirmed.saturating_sub(u64::try_from(counted_as_rows).unwrap_or(u64::MAX));
        let count = others.saturating_add(u64::try_from(shown).unwrap_or(u64::MAX));
        Self(count)
    }

    // What a slice holds of it, the queue read as an ending leaves it; none where it lacks a body. Two levels: the scope's cursor and the entries that write the scope, then the rows of the records of the type those entries name. Each such record counts as what is stored shows it, in place of how its row counted.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        ending: &Ending,
    ) -> Result<Option<Self>, BodyError> {
        // A scope without a cursor was never pulled: it holds no confirmed row to count.
        let cursor = reader.find(&CursorRec::key(handle, scope));
        let writes_scope = [KeySet::touching_scope(handle, scope)];
        let scope_queue = Queue::read(reader, registry, &writes_scope, ending)?;
        let confirmed = match cursor {
            Found::Body(cursor) => {
                CursorRec::read(cursor, &[], registry)?.current().count(type_name)
            }
            Found::Absent => 0,
            Found::Lacking => return Ok(None),
        };
        let Some(scope_queue) = scope_queue else {
            return Ok(None);
        };

        let drawn_there = scope_queue.entries().iter().flat_map(|entry| entry.drawn(scope));
        let queued: BTreeSet<RecordName> = drawn_there
            .map(|(delta, _)| delta.name().clone())
            .filter(|name| name.type_name() == type_name)
            .collect();
        let queued = ViewPart::Named(queued);
        let Some(source) = ViewSource::read(reader, registry, handle, scope, &queued)? else {
            return Ok(None);
        };

        let stored = View::new(registry, ViewKind::Stored, &source, &scope_queue);
        Ok(Some(Self::new(confirmed, &source, &stored)))
    }

    pub fn count(self) -> u64 {
        self.0
    }
}
