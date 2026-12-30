use sync_core::declarations::registry::Registry;

use crate::errors::Stopped;
use crate::queries::arguments::ScopePart;
use crate::queries::basis::Basis;
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;
use crate::views::received_records::ReceivedRecords;

// What a server gave of the records of a scope of the active replica, all of them, those of one type or those named, and which of them the queue still draws. It draws none of them, so whoever holds them as they are drawn asks this beside it, and an entry that is only sent or answered moves nothing of it.
#[derive(Debug)]
pub struct ReceivedQuery {
    of: ScopePart,
}

impl ReceivedQuery {
    pub const NAME: &'static str = "received";

    pub fn new(of: ScopePart) -> Self {
        Self { of }
    }
}

impl TypedQuery for ReceivedQuery {
    type Answer = ReceivedRecords;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // A decision names a record as an entry that draws it comes or goes, and as its row is confirmed.
    fn basis(&self) -> Basis {
        self.of.basis()
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let (source, queue) = self.of.read(registry, reader)?;

        let received = ReceivedRecords::new(registry, source, &queue);
        Ok(received)
    }
}
