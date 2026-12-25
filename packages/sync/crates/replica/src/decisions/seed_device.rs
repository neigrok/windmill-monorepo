use crate::errors::{Refusal, Stopped};
use crate::model::device::Device;
use crate::outcome::Decided;
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// The proof's way to a given state: a canonical device written whole, into a store that holds nothing. The device is as large as its replicas, so it stands apart from the request.
#[derive(Debug)]
pub struct SeedDevice {
    device: Box<Device>,
}

impl SeedDevice {
    pub const NAME: &'static str = "seedDevice";

    pub fn new(device: Device) -> Self {
        Self {
            device: Box::new(device),
        }
    }

    pub(crate) fn decide(
        &self,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // The first record of every table, asked at once: a store that answers none of them holds nothing.
        let firsts =
            Table::ALL.map(|table| Selection::first(KeySet::table(table), 1, Direction::Ascending));
        let Some(firsts) = reader.select_all(&firsts) else {
            return Err(Stopped::Lacking);
        };

        let mut tables = Table::ALL.into_iter().zip(firsts);
        if let Some((table, _)) = tables.find(|(_, first)| !first.is_empty()) {
            return Err(Stopped::Refused(Refusal::StoreNotEmpty { table }));
        }

        self.device.seed(batch);
        Ok(Decided::new())
    }
}
