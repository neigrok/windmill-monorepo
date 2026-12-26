use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::instance::value::Instance;
use crate::model::head::Head;
use crate::model::replica_meta::{Binding, Replicas};
use crate::outcome::Answer;
use crate::store::slice::SliceReader;

// The gate of a write, asked before a product's function runs: the head of the active replica under the binding the write was planned under, at the write's one moment.
#[derive(Debug)]
pub struct HeadQuery {
    planned: Option<Binding>,
    moment: ClockReading,
    instance: Instance,
}

impl HeadQuery {
    pub const NAME: &'static str = "head";

    pub fn new(planned: Option<Binding>, moment: ClockReading, instance: Instance) -> Self {
        Self {
            planned,
            moment,
            instance,
        }
    }

    // Its arguments: the binding as the query for it answered it, null where it answered none, and the clocks read once for the write. It takes the instance, whose actor stamps the write.
    pub fn decode(args: &Json, instance: Instance) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["binding", "moment"]));
        let members = members.ok_or(FrameFault::shape("args", "a binding and a moment"))?;

        // What `binding` answered is handed back as it was: null is the binding of a store where none stood, and a call that says none at all has not said what it was planned under.
        let no_binding = FrameFault::shape("args.binding", "a binding as it was answered");
        let planned = match members.get("binding") {
            Some(Json::Null) => None,
            Some(binding) => Some(Binding::decode(binding).ok_or(no_binding)?),
            None => return Err(no_binding),
        };

        let clocks = ["boot", "mono", "wall"];
        let moment = members.get("moment").filter(|moment| {
            moment.as_object().is_some_and(|clocks_read| clocks_read.holds_only(&clocks))
        });
        let moment = moment.and_then(ClockReading::parse);
        let moment = moment.ok_or(FrameFault::shape("args.moment", "the clocks' reading"))?;

        Ok(Self::new(planned, moment, instance))
    }

    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };

        let actor = *self.instance.actor();
        let head = Head::new(&replicas, self.planned.as_ref(), actor, &self.moment);
        head.map(Answer::Head).map_err(Stopped::Refused)
    }
}
