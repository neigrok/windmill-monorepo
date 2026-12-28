use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::device_meta::{CleanupOwed, CleanupToken, DeviceMeta};
use crate::outcome::{Decided, DecidedAnswer};
use crate::store::batch::Batch;
use crate::store::slice::SliceReader;

// The host cleared what a sign-out left it to clear, and says so by the token it gave that one: a later sign-out's cleanup stays owed.
#[derive(Clone, Debug)]
pub struct ClearCleanup {
    token: CleanupToken,
}

impl ClearCleanup {
    pub const NAME: &'static str = "clearCleanup";

    pub fn new(token: CleanupToken) -> Self {
        Self { token }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["token"]));
        let members = members.ok_or(FrameFault::shape("args", "a token, and nothing else"))?;

        let token = members.get("token").and_then(Json::as_str);
        let token = token.ok_or(FrameFault::shape("args.token", "a cleanup's token"))?;
        Ok(Self::new(CleanupToken::new(token)))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?.ok_or(Stopped::Lacking)?;

        let cleared = device.cleanup_owed().map(CleanupOwed::token) == Some(&self.token);
        if cleared {
            batch.put(&device.with_cleanup_owed(None));
        }

        Ok(Decided::new().with_answer(DecidedAnswer::Done(cleared)))
    }
}
