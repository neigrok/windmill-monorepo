use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopePart;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::named_records::NamedRecords;
use crate::views::view::ViewSource;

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
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let scope = self.of.scope();
        let part = self.of.view_part();
        // A store of no active replica holds no record.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(scope.clone(), part, Vec::new());
            let records = NamedRecords::new(registry, nothing, &Queue::new(Vec::new()));
            return Ok(records);
        };
        let handle = active.handle();

        // The rows and what is queued for them are asked together, as a view of them asks: one load brings both.
        let source = ViewSource::read(reader, registry, handle, scope, &part)?;
        let writings = part.writings(handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = NamedRecords::new(registry, source, &queue);
        Ok(records)
    }
}
