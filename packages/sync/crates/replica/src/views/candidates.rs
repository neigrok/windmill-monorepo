use std::collections::BTreeSet;
use std::slice;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;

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

// Which confirmed rows of a type a reader asks for by a key of its own, beside those of the records the queue draws: none, or the last of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmedBy<'q> {
    Nothing,
    LastPlaces { field: &'q str, limit: usize },
}

impl ConfirmedBy<'_> {
    // The rows asked for in a row set; none where the reader asks for none.
    pub fn rows(self, row_set: &RowSet, type_name: &str) -> Option<Selection> {
        match self {
            Self::Nothing => None,
            Self::LastPlaces { field, limit } => {
                let list = SearchKey::list(row_set, type_name, field);
                let places = KeySet::list(Table::ConfirmedRow, list, None);
                Some(Selection::first(places, limit, Direction::Descending))
            }
        }
    }
}

// The records of one type that a reader folds without the type's other rows. A view holds a record otherwise than its row confirmed it only where an entry of the queue draws it, and the queue's index names every record an entry draws, so the records the queue draws in the scope, with the confirmed rows a key of the reader's met, are all that its answer can hold. A key names candidates: each is folded by its name, and the reader decides.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidates {
    // The rows the reader's key met stand first, in the order of its walk.
    source: ViewSource,
    queue: Queue,
    met: usize,
}

impl Candidates {
    // What a slice holds of them in one replica, the queue read as an ending leaves it; none where it lacks a body. Two levels: the scope's cursor, with the range of the queue's index that names every record of the type an entry draws; then the rows the reader asks for, the rows of the records the queue draws in the scope, and each entry's other half. The records are read off the index, which names each with the scope it lives in, so their rows are asked before any entry is whole.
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
        let drawing = Selection::new(KeySet::drawing_type(handle, type_name));
        let met_at = reader.met_at(&drawing);
        let queue = Queue::read(reader, registry, slice::from_ref(drawing.key_set()), ending)?;

        // A scope without a cursor was never pulled: it holds no confirmed row, and its records are what is queued for it alone.
        let row_set = match cursor {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?.row_set()),
            Found::Absent => None,
            Found::Lacking => return Ok(None),
        };
        let Some(met_at) = met_at else {
            return Ok(None);
        };

        let mut drawn = BTreeSet::new();
        for met_at in met_at {
            let (name, lives_in) = OutboxEntry::met_drawing(met_at)?;
            if &lives_in == scope {
                drawn.insert(name);
            }
        }

        // The reader's rows and the drawn records' are asked together, beside the other halves the queue asked: one load brings all.
        let asked = row_set.as_ref().and_then(|row_set| confirmed_by.rows(row_set, type_name));
        let met = match &asked {
            Some(asked) => reader.select(asked),
            None => Some(&[][..]),
        };
        let met = met.map(|met| met.iter().map(|row| ConfirmedRow::read(row, &[], registry)));
        let met = met.map(Iterator::collect::<Result<Vec<ConfirmedRow>, BodyError>>).transpose()?;

        Self::read_rows(
            reader,
            registry,
            scope,
            row_set.as_ref(),
            met,
            &drawn,
            queue,
        )
    }

    // The same of a parent's children, none where the slice lacks a body. A record is one by a row that names the parent, or by an entry that does and so touches the parent. Whatever else is queued for either is found by its name, so nothing is read of the type's other records, of which a queue that was never sent may hold years. Three levels: the scope's cursor and the entries that touch the parent; the rows that name it; the entries that draw each of those records.
    pub(crate) fn read_children(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        type_name: &str,
        parent: &RecordName,
    ) -> Result<Option<Self>, BodyError> {
        let cursor = reader.find(&CursorRec::key(handle, scope));
        let touching = KeySet::touching(handle, parent.type_name(), parent.id());
        let touching = Queue::read(reader, registry, &touching, &Ending::none())?;
        let row_set = match cursor {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?.row_set()),
            Found::Absent => None,
            Found::Lacking => return Ok(None),
        };

        let children = row_set
            .as_ref()
            .map(|row_set| Selection::new(KeySet::children(row_set, type_name, parent.id())));
        let met = match &children {
            Some(children) => reader.select(children),
            None => Some(&[][..]),
        };
        let (Some(met), Some(touching)) = (met, touching) else {
            return Ok(None);
        };
        let met = met.iter().map(|row| ConfirmedRow::read(row, &[], registry));
        let met = met.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;

        let effects = touching.entries().iter().flat_map(OutboxEntry::effects);
        let effects = effects.filter(|(drawn_in, _)| *drawn_in == scope);
        let names = effects.map(|(_, delta)| delta.name());
        let drawn: BTreeSet<RecordName> =
            names.filter(|name| name.type_name() == type_name).cloned().collect();

        let met_names = met.iter().map(|row| RecordName::new(row.type_name(), row.id().clone()));
        let named = ViewPart::Named(met_names.chain(drawn.iter().cloned()).collect());
        let writings = named.writings(registry, handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;

        Self::read_rows(
            reader,
            registry,
            scope,
            row_set.as_ref(),
            Some(met),
            &drawn,
            queue,
        )
    }

    // The rows a reader's key met, with those of the records the queue draws beside them. None where the slice lacks any of it, once all that is lacked was asked.
    fn read_rows(
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        scope: &ScopeRef,
        row_set: Option<&RowSet>,
        met: Option<Vec<ConfirmedRow>>,
        drawn: &BTreeSet<RecordName>,
        queue: Option<Queue>,
    ) -> Result<Option<Self>, BodyError> {
        let met_rows = met.iter().flatten();
        let met_names: BTreeSet<RecordName> =
            met_rows.map(|row| RecordName::new(row.type_name(), row.id().clone())).collect();

        let beside = drawn.difference(&met_names);
        let beside = beside.filter_map(|name| {
            let key = ConfirmedRow::key(row_set?, name.type_name(), name.id());
            Some(reader.find(&key))
        });
        let beside: Vec<Found<'_>> = beside.collect();

        let (Some(mut rows), Some(queue), false) = (met, queue, beside.contains(&Found::Lacking))
        else {
            return Ok(None);
        };
        let met = rows.len();
        for found in beside {
            match found {
                Found::Body(row) => rows.push(ConfirmedRow::read(row, &[], registry)?),
                Found::Absent | Found::Lacking => {}
            }
        }

        let source = ViewSource::new(scope.clone(), ViewPart::Named(&met_names | drawn), rows);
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
