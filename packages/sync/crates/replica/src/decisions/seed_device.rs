use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, Object};

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::model::device::Device;
use crate::outcome::Decided;
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::SliceReader;

// The proof's way to a given state: a canonical device written whole, into a store that holds nothing. The device is as large as its replicas, so it stands apart from the request.
#[derive(Clone, Debug)]
pub struct SeedDevice {
    device: Box<Device>,
}

impl SeedDevice {
    pub const NAME: &'static str = "seedDevice";

    pub fn new(device: Device) -> Self {
        Self {
            device: Box::new(device),
        }
    }

    // The arguments of the proof's step: a device and nothing else. One no store can hold is the call's fault, with why.
    pub fn decode(registry: &Registry, args: &Json) -> Result<Self, FrameFault> {
        let device = match args.as_object().map(Object::members) {
            Some([(name, device)]) if &**name == "device" => device,
            Some(_) | None => return Err(FrameFault::shape("args", "a device and nothing else")),
        };

        let device = Device::decode(device, registry).map_err(FrameFault::Device)?;
        Ok(Self::new(device))
    }

    pub(crate) fn decide(
        &self,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // The first record of every table, asked at once: a store that answers none of them holds nothing.
        let firsts =
            Table::ALL.map(|table| Selection::first(KeySet::table(table), 1, Direction::Ascending));
        let Some(firsts) = reader.select_all(&firsts) else {
            return Err(Stopped::Lacking);
        };

        let mut tables = Table::ALL.into_iter().zip(firsts);
        if let Some((table, _)) = tables.find(|(_, first)| !first.is_empty()) {
            return Err(Stopped::Refused(Refusal::StoreNotEmpty { table }));
        }

        self.device.seed(batch);
        Ok(Decided::new())
    }
}
