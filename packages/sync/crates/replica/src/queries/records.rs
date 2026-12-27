use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::queries::arguments::ScopeNames;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::named_records::NamedRecords;
use crate::views::view::{ViewPart, ViewSource};

// The records named in a scope of the active replica, each as it is drawn, as it is stored and as its row confirmed it: what a product's function reads of a record by its type and id. One reading holds the three, so a function that asks for a record as stored and as drawn is answered of one store.
#[derive(Debug)]
pub struct RecordsQuery {
    named: ScopeNames,
}

impl RecordsQuery {
    pub const NAME: &'static str = "records";

    pub fn new(named: ScopeNames) -> Self {
        Self { named }
    }

    // Its arguments: the scope, and the names of the records, each a type and an id as a view's `visible` names one.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["names", "scope"]));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a scope and the names of records",
        ))?;

        let named = ScopeNames::decode(members)?;
        Ok(Self::new(named))
    }
}

impl TypedQuery for RecordsQuery {
    type Answer = NamedRecords;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        self.named.basis().with(BasisPart::Queue)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let scope = self.named.scope();
        let named = ViewPart::Named(self.named.names().clone());
        // A store of no active replica holds no record under any name.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(scope.clone(), named, Vec::new());
            let records = NamedRecords::new(registry, nothing, &Queue::new(Vec::new()));
            return Ok(records);
        };
        let handle = active.handle();

        // The rows named and what is queued for them are asked together, as a view of them asks: one load brings both.
        let source = ViewSource::read(reader, registry, handle, scope, &named)?;
        let writings = named.writings(handle, scope);
        let queue = Queue::read(reader, registry, &writings, &Ending::none())?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = NamedRecords::new(registry, source, &queue);
        Ok(records)
    }
}
