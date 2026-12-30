use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::device_meta::{CleanupOwed, DeviceMeta};
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;

// What a finished sign-out left its host to clear, which a host asks as it starts: the process that finished one may have ended before it cleared anything.
#[derive(Debug)]
pub struct CleanupOwedQuery;

impl CleanupOwedQuery {
    pub const NAME: &'static str = "cleanupOwed";

    // It takes no argument.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self)
    }
}

impl TypedQuery for CleanupOwedQuery {
    type Answer = Option<CleanupOwed>;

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
        let device = DeviceMeta::find(reader, registry)?.ok_or(Stopped::Lacking)?;
        Ok(device.cleanup_owed().cloned())
    }
}
