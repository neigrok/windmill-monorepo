use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

use crate::errors::BodyError;
use crate::model::cursor_rec::CursorRec;
use crate::queue::ending::Ending;
use crate::store::entity::Entity;
use crate::store::key::{Handle, KeyPart, SearchKey};
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::candidates::{Candidates, ConfirmedBy};
use crate::views::view::{View, ViewKind, ViewSource};

// A type a gesture may grow in a scope: its cap, and how many of its records the gesture adds at most.
#[derive(Clone, Copy, Debug)]
pub struct CappedType<'g> {
    scope: &'g ScopeRef,
    type_name: &'g str,
    cap: u64,
    adds: u64,
}

impl<'g> CappedType<'g> {
    pub fn new(scope: &'g ScopeRef, type_name: &'g str, cap: u64, adds: u64) -> Self {
        Self {
            scope,
            type_name,
            cap,
            adds,
        }
    }
}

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

    // What a slice holds of it, the queue read as an ending leaves it, for a gesture that adds no more than so many; none where it lacks a body. Two levels, the first of which is the scope's cursor and the range of the queue's index that names every record of the type an entry touches. Each of those is at most one the scope shows and its rows do not: where even so many leave the gesture room under the cap, that is the count, and no entry is read. Only near its cap is a type counted right, by the entries and the rows of the records they touch.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        of_type: &CappedType<'_>,
        ending: &Ending,
    ) -> Result<Option<Self>, BodyError> {
        let CappedType {
            scope,
            type_name,
            cap,
            adds,
        } = *of_type;

        // A scope without a cursor was never pulled: it holds no confirmed row to count.
        let cursor = reader.find(&CursorRec::key(handle, scope));
        let touching = Selection::new(KeySet::touching_type(handle, type_name));
        let met_at = reader.met_at(&touching);
        let confirmed = match cursor {
            Found::Body(cursor) => {
                CursorRec::read(cursor, &[], registry)?.current().count(type_name)
            }
            Found::Absent => 0,
            Found::Lacking => return Ok(None),
        };
        let Some(met_at) = met_at else {
            return Ok(None);
        };

        // The walk meets a record at one search key for all the entries that touch it, one after another.
        let lives_in = KeyPart::text(&scope.to_string());
        let mut touched: Vec<&SearchKey> =
            met_at.iter().filter(|met_at| met_at.parts().last() == Some(&lives_in)).collect();
        touched.dedup();
        let at_most = confirmed.saturating_add(u64::try_from(touched.len()).unwrap_or(u64::MAX));
        if at_most.saturating_add(adds) <= cap {
            return Ok(Some(Self(at_most)));
        }

        let nothing = ConfirmedBy::Nothing;
        let queued = Candidates::read(reader, registry, handle, scope, type_name, nothing, ending)?;
        Ok(queued.map(|queued| {
            let stored = queued.view(registry, ViewKind::Stored);
            Self::new(confirmed, queued.source(), &stored)
        }))
    }

    pub fn count(self) -> u64 {
        self.0
    }
}
