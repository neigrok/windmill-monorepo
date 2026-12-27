use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::Replicas;
use crate::model::scope_records::SpentId;
use crate::queries::arguments::ScopeNames;
use crate::queries::basis::Basis;
use crate::queries::typed_query::TypedQuery;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};

// The spent ids among the names asked, in a scope of the active replica: the birth each record had, which a revive of it takes, and the seq of the dead row it came from where one was kept. A name that is not spent is left out, a record no view holds any longer among them.
#[derive(Debug)]
pub struct SpentQuery {
    named: ScopeNames,
}

impl SpentQuery {
    pub const NAME: &'static str = "spent";

    pub fn new(named: ScopeNames) -> Self {
        Self { named }
    }

    // Its arguments: the scope, and the names asked, each a type and an id.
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

impl TypedQuery for SpentQuery {
    type Answer = Vec<SpentId>;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        self.named.basis()
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        // A store of no active replica spent no id.
        let Some(active) = replicas.active() else {
            return Ok(Vec::new());
        };
        let handle = active.handle();

        // Every name is asked by its key before any is read, so one load brings them all.
        let scope = self.named.scope();
        let keys = self.named.names().iter();
        let keys = keys.map(|name| SpentId::key(handle, scope, name.type_name(), name.id()));
        let found: Vec<Found<'_>> = keys.map(|key| reader.find(&key)).collect();

        let mut spent = Vec::new();
        for found in found {
            match found {
                Found::Body(body) => spent.push(SpentId::read(body, &[], registry)?),
                Found::Absent => {}
                Found::Lacking => return Err(Stopped::Lacking),
            }
        }

        Ok(spent)
    }
}
