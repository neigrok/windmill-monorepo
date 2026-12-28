use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::device_meta::DeviceMeta;
use crate::model::open_sign_out::{HolderName, OpenSignOut};
use crate::outcome::{Decided, DecidedAnswer};
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// The open sign-out ends with its account signed in, by the person's word or because the instance that began it is gone, which names that one alone. What it released stays released, and the sender goes on.
#[derive(Clone, Debug)]
pub struct CancelSignOut {
    // The instance whose sign-out it is; none for whichever is open.
    holder: Option<HolderName>,
}

impl CancelSignOut {
    pub const NAME: &'static str = "cancelSignOut";

    pub fn new(holder: Option<HolderName>) -> Self {
        Self { holder }
    }

    // The arguments of the corpus's step: the holder, where the cancel is of its sign-out alone.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["holder"]));
        let no_members = "who holds the sign-out, or no argument";
        let members = members.ok_or(FrameFault::shape("args", no_members))?;

        let holder = match members.get("holder").map(Json::as_str) {
            Some(Some(holder)) => Some(HolderName::new(holder)),
            Some(None) => return Err(FrameFault::shape("args.holder", "a holder's name")),
            None => None,
        };
        Ok(Self::new(holder))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?.ok_or(Stopped::Lacking)?;

        let open = device.sign_out().map(OpenSignOut::holder);
        let ends = open.is_some_and(|open| self.holder.as_ref().is_none_or(|named| named == open));
        if ends {
            batch.put(&device.with_sign_out(None));
        }

        Ok(Decided::new().with_answer(DecidedAnswer::Done(ends)))
    }
}
