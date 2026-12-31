use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;

use crate::errors::{BodyError, KeyError, Stopped};
use crate::model::confirmed_row::ConfirmedRow;
use crate::model::cursor_rec::CursorRec;
use crate::model::device_row::DeviceRow;
use crate::model::outbox_entry::OutboxEntry;
use crate::model::unread::Unread;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::{Key, Range, Table};
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// The keying of a store that another registry keyed, a newer build's or an older one's, or a build that gave its keys another form: every record whose search keys or counts come from the registry is put again as this one reads it, a slice at a time. No body changes, so nothing is pulled again and nothing queued is lost.
#[derive(Debug)]
pub struct Keying {
    // The last key of the slice before; none where the keying begins.
    through: Option<Key>,
}

impl Keying {
    // The tables whose search keys come from the registry, in the order they are walked, each with how many of its bodies a slice holds: a device row may be a photo.
    const WALKED: [(Table, usize); 3] = [
        (Table::ConfirmedRow, 1000),
        (Table::OutboxEntry, 200),
        (Table::DeviceRow, 16),
    ];

    pub fn new(through: Option<Key>) -> Self {
        Self { through }
    }

    // Whether a key is one a slice may end at.
    pub fn ends_at(key: &Key) -> bool {
        Self::WALKED.into_iter().any(|(table, _)| table == key.table())
    }

    // The next slice: what is left of the table the last one ended in and the tables after it, as far as the first that fills its slice. Answers the key it ends at, and none once nothing is left.
    pub(crate) fn put_again(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Option<Key>, Stopped> {
        let begins_in = self.through.as_ref().map(Key::table);
        let left = Self::WALKED
            .into_iter()
            .skip_while(|(table, _)| begins_in.is_some_and(|begins_in| *table != begins_in));

        for (table, slice) in left {
            let every_body = Range::new(&[]);
            let range = match self.through.as_ref().filter(|through| through.table() == table) {
                Some(through) => every_body.with_after(&through.parts()),
                None => every_body,
            };
            let next =
                Selection::first(KeySet::key_range(table, range), slice, Direction::Ascending);

            let Some(bodies) = reader.select(&next) else {
                return Err(Stopped::Lacking);
            };

            match table {
                // A row is counted under the caps of this registry in the record of the cursor whose row set it is of, confirmed or staged. The first slice of rows is read with every count at none.
                Table::ConfirmedRow => {
                    let cursors = Selection::new(KeySet::table(Table::CursorRec));
                    let Some(cursors) = reader.select(&cursors) else {
                        return Err(Stopped::Lacking);
                    };
                    let cursors = cursors.iter().map(|body| CursorRec::read(body, &[], registry));
                    let cursors = cursors.filter_map(Result::ok);
                    let mut cursors: Vec<CursorRec> = match &self.through {
                        Some(_) => cursors.collect(),
                        None => cursors.map(CursorRec::uncounted).collect(),
                    };

                    // One this registry does not read stands in no list and counts for nothing, and is kept for what its scope's reset makes of it.
                    for body in bodies {
                        let row = match ConfirmedRow::read(body, &[], registry) {
                            Ok(row) => row,
                            Err(error) => {
                                batch.put_again(&Unread::kept(body, error)?);
                                continue;
                            }
                        };
                        batch.put_again(&row);
                        cursors = cursors.into_iter().map(|cursor| cursor.counting(&row)).collect();
                    }

                    for cursor in &cursors {
                        batch.put(cursor);
                    }
                }
                // An entry is two bodies, and a slice may end between them: each entry it meets is put whole.
                Table::OutboxEntry => {
                    let pairs = bodies.iter().map(|body| OutboxEntry::pair(body.key()));
                    let pairs = pairs.collect::<Result<Vec<[Key; 2]>, KeyError>>();
                    let halves = pairs.map_err(BodyError::from)?.into_iter().flatten();
                    let met = [KeySet::keys(halves.collect::<BTreeSet<Key>>())];
                    let Some(queue) = Queue::read(reader, registry, &met, &Ending::none())? else {
                        return Err(Stopped::Lacking);
                    };

                    for entry in queue.entries() {
                        batch.put_again(entry);
                    }
                }
                Table::DeviceRow => {
                    // One whose bytes are no value is kept as it is stored, and stands in no list: a person's other rows open without it.
                    for body in bodies {
                        match DeviceRow::read(body, &[], registry) {
                            Ok(row) => batch.put_again(&row),
                            Err(error) => batch.put_again(&Unread::kept(body, error)?),
                        }
                    }
                }
                Table::DeviceMeta
                | Table::ReplicaMeta
                | Table::SpentId
                | Table::CursorRec
                | Table::KnownScope
                | Table::Notice
                | Table::ReversibleAct
                | Table::InverseRequest
                | Table::CancellationReceipt => {
                    unreachable!("no table is walked whose keys the registry has no part in")
                }
            }

            if let Some(last) = bodies.last().filter(|_| bodies.len() == slice) {
                return Ok(Some(last.key().clone()));
            }
        }

        Ok(None)
    }
}
