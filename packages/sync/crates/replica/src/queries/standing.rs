use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::account_change::standing::StoreStanding;
use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::Replicas;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;

// Where the store stands in an account change, which a host of several stores asks of each before every step of one.
#[derive(Debug)]
pub struct StandingQuery;

impl StandingQuery {
    pub const NAME: &'static str = "standing";

    // It takes no argument.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self)
    }
}

impl TypedQuery for StandingQuery {
    type Answer = StoreStanding;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };

        let standing = StoreStanding::stored(&device, &replicas);
        standing.ok_or(Stopped::Refused(Refusal::NotWritable))
    }
}
