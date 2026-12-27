use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::value::Instance;
use crate::model::head::Head;
use crate::model::replica_meta::{Binding, Replicas};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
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

    // Its one argument: the binding as the query for it answered it, null where it answered none. It takes the instance, whose actor stamps the write, and the clocks read once for the write.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let members = args.as_object().filter(|members| members.holds_only(&["binding"]));
        let members = members.ok_or(FrameFault::shape("args", "a binding and nothing else"))?;

        let planned = Binding::planned(members.get("binding"))?;
        let moment = given.take_moment()?;

        Ok(Self::new(planned, moment, instance))
    }
}

impl TypedQuery for HeadQuery {
    type Answer = Head;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // The clock and the numbers a write goes on from move with every commit.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };

        let actor = self.instance.actor().get();
        let head = Head::new(&replicas, self.planned.as_ref(), actor, &self.moment);
        head.map_err(Stopped::Refused)
    }
}
