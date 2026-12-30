use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::{Binding, ReplicaMeta, Replicas};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;

// The law's active binding, read from the store: what a host publishes, and what a write is planned under.
#[derive(Debug)]
pub struct BindingQuery;

impl BindingQuery {
    pub const NAME: &'static str = "binding";

    // It takes no argument.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self)
    }
}

impl TypedQuery for BindingQuery {
    type Answer = Option<Binding>;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Binding)
    }

    // The active replica's binding; none in a store of no active replica, under which no write is planned.
    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };

        let binding = replicas.active().map(ReplicaMeta::binding);
        Ok(binding)
    }
}
