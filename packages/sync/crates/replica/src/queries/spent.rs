use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ScopeRef;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::references::RecordName;
use crate::model::replica_meta::Replicas;
use crate::model::scope_records::SpentId;
use crate::outcome::Answer;
use crate::store::entity::Entity;
use crate::store::slice::{Found, SliceReader};

// The spent ids among the names asked, in a scope of the active replica: the birth each record had, which a revive of it takes, and the seq of the dead row it came from where one was kept. A name that is not spent is left out, a record no view holds any longer among them.
#[derive(Debug)]
pub struct SpentQuery {
    scope: ScopeRef,
    names: BTreeSet<RecordName>,
}

impl SpentQuery {
    pub const NAME: &'static str = "spent";

    pub fn new(scope: ScopeRef, names: BTreeSet<RecordName>) -> Self {
        Self { scope, names }
    }

    // Its arguments: the scope, and the names asked, each a type and an id.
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
        // A store of no active replica spent no id.
        let Some(active) = replicas.active() else {
            return Ok(Answer::Spent(Vec::new()));
        };
        let handle = active.handle();

        // Every name is asked by its key before any is read, so one load brings them all.
        let keys = self.names.iter();
        let keys = keys.map(|name| SpentId::key(handle, &self.scope, name.type_name(), name.id()));
        let found: Vec<Found<'_>> = keys.map(|key| reader.find(&key)).collect();

        let mut spent = Vec::new();
        for found in found {
            match found {
                Found::Body(body) => spent.push(SpentId::read(body, &[], registry)?),
                Found::Absent => {}
                Found::Lacking => return Err(Stopped::Lacking),
            }
        }

        Ok(Answer::Spent(spent))
    }
}
