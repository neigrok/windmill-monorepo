use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::outcome::Answer;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::named_records::NamedRecords;
use crate::views::view::{ViewPart, ViewSource};

// The records named in a scope of the active replica, each as it is drawn, as it is stored and as its row confirmed it: what a product's function reads of a record by its type and id. One reading holds the three, so a function that asks for a record as stored and as drawn is answered of one store.
#[derive(Debug)]
pub struct RecordsQuery {
    scope: ScopeRef,
    names: BTreeSet<RecordName>,
}

impl RecordsQuery {
    pub const NAME: &'static str = "records";

    pub fn new(scope: ScopeRef, names: BTreeSet<RecordName>) -> Self {
        Self { scope, names }
    }

    // Its arguments: the scope, and the names of the records, each a type and an id as a view's `visible` names one.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["names", "scope"]));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a scope and the names of records",
        ))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        let names = members.get("names").and_then(RecordName::decode_each_once);
        let names = names.ok_or(FrameFault::shape(
            "args.names",
            "each a type and an id, each once",
        ))?;

        Ok(Self::new(scope, names))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let named = ViewPart::Named(self.names.clone());
        // A store of no active replica holds no record under any name.
        let Some(active) = replicas.active() else {
            let nothing = ViewSource::new(self.scope.clone(), named, Vec::new());
            let records = NamedRecords::new(registry, nothing, &Queue::new(Vec::new()));
            return Ok(Answer::Records(Box::new(records)));
        };
        let handle = active.handle();

        // The rows named and what is queued for them are asked together, as a view of them asks: one load brings both.
        let source = ViewSource::read(reader, registry, handle, &self.scope, &named)?;
        let writings = named.writings(handle, &self.scope);
        let queue = Queue::read(reader, registry, &writings)?;
        let (Some(source), Some(queue)) = (source, queue) else {
            return Err(Stopped::Lacking);
        };

        let records = NamedRecords::new(registry, source, &queue);
        Ok(Answer::Records(Box::new(records)))
    }
}
