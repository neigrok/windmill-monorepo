use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::queries::arguments::ScopePart;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;
use crate::views::named_records::NamedRecords;

// The records of a scope of the active replica, all of them, those of one type or those named, each as it is drawn, as it is stored and as its row confirmed it: what a product's function reads of a record by its type and id, and of a whole scope where it asks when the server received each. One reading holds the three, so a function that asks for a record as stored and as drawn is answered of one store.
#[derive(Debug)]
pub struct RecordsQuery {
    of: ScopePart,
}

impl RecordsQuery {
    pub const NAME: &'static str = "records";

    pub fn new(of: ScopePart) -> Self {
        Self { of }
    }

    // Its arguments are a view's: the scope, with the names of records, one type, or neither.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let read = ["names", "scope", "type"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a scope, and the names of records or one type",
        ))?;

        Ok(Self::new(ScopePart::decode(registry, members)?))
    }
}

impl TypedQuery for RecordsQuery {
    type Answer = NamedRecords;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        self.of.basis().with(BasisPart::Queue)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let (source, queue) = self.of.read(registry, reader)?;

        let records = NamedRecords::new(registry, source, &queue);
        Ok(records)
    }
}
