use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::device::Device;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::key::Table;
use crate::store::selection::{KeySet, Selection};
use crate::store::slice::SliceReader;

// The whole store as the corpus's canonical device: the proof's way to what a store holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceQuery {
    // A body its type does not read is answered as it is stored.
    Stored,
    // The reading ends at such a body, as an engine that loads its whole store meets each: a notice and a device row hide themselves alone.
    Decoded,
}

impl DeviceQuery {
    pub const NAME: &'static str = "device";

    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|members| members.holds_only(&["decoded"]));
        let members = members.ok_or(FrameFault::shape("args", "decoded or nothing"))?;

        match members.get("decoded") {
            None => Ok(Self::Stored),
            Some(Json::Bool(true)) => Ok(Self::Decoded),
            Some(_) => Err(FrameFault::shape("args.decoded", "true")),
        }
    }
}

impl TypedQuery for DeviceQuery {
    type Answer = Device;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    // Every table is asked at once, so one load brings the store.
    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let tables = Table::ALL.map(|table| Selection::new(KeySet::table(table)));
        let Some(tables) = reader.select_all(&tables) else {
            return Err(Stopped::Lacking);
        };

        let device = Device::read(&tables.concat(), registry)?;
        match (self, device.first_unread()) {
            (Self::Decoded, Some(error)) => Err(error.clone().into()),
            (Self::Decoded, None) | (Self::Stored, _) => Ok(device),
        }
    }
}
