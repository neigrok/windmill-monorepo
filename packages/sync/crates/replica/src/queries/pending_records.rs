use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::slice::SliceReader;
use crate::views::view::ViewPart;

// The names of the records of a scope that the active replica's queue still draws, which is what `records` calls pending. It reads the queue and no row, so it costs what waits and not what the scope holds.
#[derive(Debug)]
pub struct PendingRecordsQuery {
    scope: ScopeRef,
}

impl PendingRecordsQuery {
    pub const NAME: &'static str = "pendingRecords";

    pub fn new(scope: ScopeRef) -> Self {
        Self { scope }
    }

    // Its arguments: the scope.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["scope"]));
        let members = members.ok_or(FrameFault::shape("args", "a scope and nothing else"))?;

        let scope = members.get("scope").and_then(Json::as_str);
        let scope = scope.and_then(|scope| ScopeRef::new(scope).ok());
        let scope = scope.ok_or(FrameFault::shape("args.scope", "a scope"))?;

        Ok(Self::new(scope))
    }
}

impl TypedQuery for PendingRecordsQuery {
    type Answer = BTreeSet<RecordName>;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Queue)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica holds no queue.
        let Some(active) = replicas.active() else {
            return Ok(BTreeSet::new());
        };

        let part = ViewPart::Whole;
        let writings = part.writings(registry, active.handle(), &self.scope);
        let Some(queue) = Queue::read(reader, registry, &writings, &Ending::none())? else {
            return Err(Stopped::Lacking);
        };

        Ok(part.pending(registry, &self.scope, &queue))
    }
}
