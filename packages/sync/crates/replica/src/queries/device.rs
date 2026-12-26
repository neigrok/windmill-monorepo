use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::device::Device;
use crate::outcome::Answer;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// The whole store as the corpus's canonical device: the proof's way to what a store holds.
#[derive(Debug)]
pub struct DeviceQuery;

impl DeviceQuery {
    pub const NAME: &'static str = "device";

    // It takes no argument.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self)
    }

    // Every table is asked at once, so one load brings the store.
    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let tables = Table::ALL.map(|table| Selection::new(KeySet::table(table)));
        let Some(tables) = reader.select_all(&tables) else {
            return Err(Stopped::Lacking);
        };

        let device = Device::read(&tables.concat(), registry)?;
        Ok(Answer::Device(Box::new(device)))
    }
}
