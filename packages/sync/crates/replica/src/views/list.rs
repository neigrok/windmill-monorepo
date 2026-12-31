use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::errors::OrderKeyError;
use sync_core::id::{RecordId, ScopeRef};
use sync_core::order_key::{DrawnList, OrderKey, StoredList};

use crate::errors::BodyError;
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::CursorRec;
use crate::model::references::RecordName;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::entity::Entity;
use crate::store::key::{Handle, SearchKey, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{Records, View, ViewKind, ViewPart, ViewSource};

// A record dropped into a list of its scope, which is the records of its type in the order of a field: below a record of the list, or at the top. It is made of the records its gesture names, which tell whether the record it is dropped below stands, and its key is read of the store, which a list of thousands is not loaded for. Of the records in hand it keeps the one it is dropped below alone, as each view holds it: a gesture of many drops reads no record once for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListDrop<'g> {
    dropped: &'g RecordName,
    field: &'g str,
    below: Option<&'g RecordId>,
    stored: StoredList,
    drawn: DrawnList,
    above: Option<OrderKey>,
}

impl<'g> ListDrop<'g> {
    // How many confirmed places past the anchor the first round asks, and how many times as many each round after it.
    pub const FIRST_ROUND: usize = 4;
    pub const ROUND_GROWTH: usize = 4;

    // The drop among the records a gesture names, of which the record it is dropped below is one. A drop below a record that neither view holds in the list is none, and says so.
    pub fn new(
        records: &Records,
        dropped: &'g RecordName,
        field: &'g str,
        below: Option<&'g RecordId>,
    ) -> Result<Self, OrderKeyError> {
        let anchor = below.map(|below| RecordName::new(dropped.type_name(), below.clone()));
        let stored = anchor.iter().filter_map(|anchor| records.stored_member(anchor, field));
        let drawn = anchor.iter().filter_map(|anchor| records.drawn_member(anchor, field));
        let stored = StoredList::new(stored.collect());
        let drawn = DrawnList::new(drawn.collect());

        let above = match below {
            Some(below) => Some(OrderKey::anchored(&stored, &drawn, dropped.id(), below)?),
            None => None,
        };

        Ok(Self {
            dropped,
            field,
            below,
            stored,
            drawn,
            above,
        })
    }

    // The key the record is dropped at: between the record it is dropped below and the first member of the list in what is stored whose key is past that one's, or before the first of all at the top. None where the slice lacks a body. The queue is read as an ending leaves it: its places past the anchor are asked whole, the confirmed ones a few at a time, and each record met is folded by its name in what is stored, since a queued move or delete may have taken it from the place its row has. A range that was cut tells nothing past its last row's place, so a member found past there, or none, is asked again of a longer range.
    pub(crate) fn key(
        &self,
        reader: &mut SliceReader<'_>,
        registry: &Registry,
        handle: &Handle,
        scope: &ScopeRef,
        ending: &Ending,
    ) -> Result<Option<OrderKey>, BodyError> {
        let type_name = self.dropped.type_name();
        let above = self.above.as_ref();

        // A scope without a cursor was never pulled: its list is what is queued for it alone.
        let row_set = match reader.find(&CursorRec::key(handle, scope)) {
            Found::Body(cursor) => Some(CursorRec::read(cursor, &[], registry)?.row_set()),
            Found::Absent => None,
            Found::Lacking => return Ok(None),
        };

        let queued_list = SearchKey::queued_list(handle, scope, type_name, self.field);
        let queued_places = KeySet::list(Table::OutboxEntry, queued_list, above);
        let placing = Queue::read(reader, registry, &[queued_places], ending)?;
        let queued: Option<BTreeSet<RecordName>> = placing.as_ref().map(|placing| {
            let drawn_there = placing.entries().iter().flat_map(|entry| entry.drawn(scope));
            let of_the_list =
                drawn_there.filter(|(delta, _)| delta.name().type_name() == type_name);
            of_the_list.map(|(delta, _)| delta.name().clone()).collect()
        });

        let mut limit = Self::FIRST_ROUND;
        let successor = loop {
            let confirmed = match &row_set {
                Some(row_set) => {
                    let list = SearchKey::list(row_set, type_name, self.field);
                    let places = KeySet::list(Table::ConfirmedRow, list, above);
                    reader.select(&Selection::first(places, limit, Direction::Ascending))
                }
                None => Some(&[][..]),
            };
            // The queue's places and the first confirmed ones are asked together, so one load brings both.
            let (Some(queued), Some(confirmed)) = (&queued, confirmed) else {
                return Ok(None);
            };
            let rows = confirmed.iter().map(|row| ConfirmedRow::read(row, &[], registry));
            let rows = rows.collect::<Result<Vec<ConfirmedRow>, BodyError>>()?;

            let met = rows.iter().map(|row| RecordName::new(row.type_name(), row.id().clone()));
            let candidates = ViewPart::Named(met.chain(queued.iter().cloned()).collect());
            let source = ViewSource::read(reader, registry, handle, scope, &candidates)?;
            let writings = candidates.writings(registry, handle, scope);
            let queue = Queue::read(reader, registry, &writings, ending)?;
            let (Some(source), Some(queue)) = (source, queue) else {
                return Ok(None);
            };
            let stored = View::new(registry, ViewKind::Stored, &source, &queue);

            let members = stored.members(type_name, self.field).into_iter();
            let others = members.filter(|member| member.id() != self.dropped.id());
            let past = others.filter(|member| above.is_none_or(|above| member.key() > above));
            let first = past.min();

            // The place the last row of a cut range has in the list: no row the range left out has a lesser one.
            let cut = rows.len() >= limit;
            let last_place = rows.last().and_then(|row| {
                let mut places = row.row()?.record().lattices().places();
                places.find(|(placed, _)| placed.name() == self.field).map(|(_, key)| key)
            });
            let within_reach = match (&first, &last_place) {
                (Some(first), Some(last_place)) => first.key() <= last_place,
                (Some(_) | None, Some(_) | None) => false,
            };
            if !cut || within_reach {
                break first;
            }
            limit = limit.saturating_mul(Self::ROUND_GROWTH);
        };

        // The rule of a drop is the core's, asked over the record it is dropped below and the member found: both are of the list, and the store holds no member between them.
        let anchor = self.stored.members().iter().cloned();
        let stored = StoredList::new(anchor.chain(successor).collect());
        let Ok(key) = OrderKey::dropped(&stored, &self.drawn, self.dropped.id(), self.below) else {
            unreachable!("a drop below a record that stands in its list has a key");
        };
        Ok(Some(key))
    }
}
