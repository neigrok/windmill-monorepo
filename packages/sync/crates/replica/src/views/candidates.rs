use std::collections::BTreeSet;
use std::slice;

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordId, ScopeRef};

use crate::errors::BodyError;
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::CursorRec;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::references::RecordName;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::entity::Entity;
use crate::store::key::{Handle, RowSet, SearchKey, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{View, ViewKind, ViewPart, ViewSource};

// Which confirmed rows of a type a reader asks for by a key of its own, beside those the queue touches: none, the children of a parent, or the last of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmedBy<'q> {
    Nothing,
    Parent(&'q RecordId),
    LastPlaces { field: &'q str, limit: usize },
}

impl ConfirmedBy<'_> {
    // The rows asked for in a row set; none where the reader asks for none.
    pub fn rows(self, row_set: &RowSet, type_name: &str) -> Option<Selection> {
        match self {
            Self::Nothing => None,
            Self::Parent(parent) => {
                let children = KeySet::children(row_set, type_name, parent);
                Some(Selection::new(children))
            }
            Self::LastPlaces { field, limit } => {
                let list = SearchKey::list(row_set, type_name, field);
                let places = KeySet::list(Table::ConfirmedRow, list, None);
                Some(Selection::first(places, limit, Direction::Descending))
            }
        }
    }
}

// The records of one type that a reader folds without the type's other rows. A view holds a record otherwise than its row confirmed it only where an entry of the queue draws it, and the queue's index touches every record an entry draws, so the records the queue touches in the scope, with the confirmed rows a key of the reader's met, are all that its answer can hold. A key names candidates: each is folded by its name, and the reader decides.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidates {
    // The rows the reader's key met stand first, in the order of its walk.
    source: ViewSource,
    queue: Queue,
    met: usize,
}

impl Candidates {
    // What a slice holds of them in one replica, the queue read as an ending leaves it; none where it lacks a body. Two levels: the scope's cursor, with the range of the queue's index that names every record of the type an entry touches; then the rows the reader asks for, the rows of the records the queue touches in the scope, and each entry's other half. The records are read off the index, which names each with the scope it lives in, so their rows are asked before any entry is whole.
    pub(crate) fn read(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        confirmed_by: ConfirmedBy<'_>,
        ending: &Ending,
    ) -> Result<Option<Self>, BodyError> {
        let cursor = reader.find(&CursorRec::key(handle, scope));
        let touching = Selection::new(KeySet::touching_type(handle, type_name));
        let met_at = reader.met_at(&touching);
        let queue = Queue::read(
            reader,
            registry,
            slice::from_ref(touching.key_set()),
            ending,
        )?;

        // A scope without a cursor was never pulled: it holds no confirmed row, and its records are what is queued for it alone.
        let row_set = match cursor {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?.row_set()),
            Found::Absent => None,
            Found::Lacking => return Ok(None),
        };
        let Some(met_at) = met_at else {
            return Ok(None);
        };

        let mut touched = BTreeSet::new();
        for met_at in met_at {
            let (name, lives_in) = OutboxEntry::met_touching(met_at)?;
            if &lives_in == scope {
                touched.insert(name);
            }
        }

        // The reader's rows and the touched records' are asked together, beside the other halves the queue asked: one load brings all.
        let asked = row_set.as_ref().and_then(|row_set| confirmed_by.rows(row_set, type_name));
        let met = match &asked {
            Some(asked) => reader.select(asked),
            None => Some(&[][..]),
        };
        let touched_rows: Vec<Found<'_>> = touched
            .iter()
            .filter_map(|name| {
                Some(ConfirmedRow::key(
                    row_set.as_ref()?,
                    name.type_name(),
                    name.id(),
                ))
            })
            .map(|key| reader.find(&key))
            .collect();
        let (Some(met), Some(queue)) = (met, queue) else {
            return Ok(None);
        };

        let met = met.iter().map(|row| ConfirmedRow::read(row, &[], registry));
        let mut rows = met.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;
        let met = rows.len();
        let met_names: BTreeSet<RecordName> =
            rows.iter().map(|row| RecordName::new(row.type_name(), row.id().clone())).collect();

        for (name, found) in touched.iter().zip(touched_rows) {
            match found {
                Found::Body(row) if !met_names.contains(name) => {
                    rows.push(ConfirmedRow::read(row, &[], registry)?);
                }
                Found::Body(_) | Found::Absent => {}
                Found::Lacking => return Ok(None),
            }
        }

        let candidates = &met_names | &touched;
        let source = ViewSource::new(scope.clone(), ViewPart::Named(candidates), rows);
        Ok(Some(Self { source, queue, met }))
    }

    // The confirmed rows of all of them, before anything that is queued.
    pub fn source(&self) -> &ViewSource {
        &self.source
    }

    // The confirmed rows the reader's own key met, in the order of its walk.
    pub fn met(&self) -> &[ConfirmedRow] {
        &self.source.rows()[..self.met]
    }

    // One of the law's views of them: what the scope's whole view holds of each.
    pub fn view(&self, registry: &Registry, kind: ViewKind) -> View {
        View::new(registry, kind, &self.source, &self.queue)
    }
}
