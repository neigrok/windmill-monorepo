use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Stopped};
use crate::followed::scopes::Followed;
use crate::given::Given;
use crate::instance::value::Instance;
use crate::model::replica_meta::Replicas;
use crate::model::unread_scopes::UnreadScopes;
use crate::outcome::{Decided, StoreChange, Telemetry};
use crate::store::batch::Batch;
use crate::store::key::Handle;
use crate::store::slice::SliceReader;

// The replica lets go of all it read of the scopes that hold a body it cannot read, as if it had never pulled them. The queue is not touched: what a person made and has not sent is drawn over nothing until the scopes are pulled anew, and sent.
#[derive(Clone, Debug)]
pub struct Forget {
    unread: UnreadScopes,
    instance: Instance,
    moment: ClockReading,
}

impl Forget {
    pub const NAME: &'static str = "forget";

    pub fn new(unread: UnreadScopes, instance: Instance, moment: ClockReading) -> Self {
        Self {
            unread,
            instance,
            moment,
        }
    }

    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let unread = UnreadScopes::decode(args)?;
        Ok(Self::new(
            unread,
            given.take_instance()?,
            given.take_moment()?,
        ))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let replicas = Replicas::read(reader, registry)?.ok_or(Stopped::Lacking)?;
        let active = replicas.active().map(|meta| meta.handle());

        let mut change = StoreChange::new();
        let mut puller = self.instance.puller().clone();
        let handles: BTreeSet<&Handle> =
            self.unread.scopes().iter().map(|(handle, _)| handle).collect();
        for handle in handles {
            let mut followed = Followed::new(registry, handle.clone());
            let scopes = self.unread.scopes().iter().filter(|(of, _)| of == handle);
            for (_, scope) in scopes {
                followed.forget(scope);
                followed.unlearn(scope);
                if active == Some(handle) {
                    puller = puller.emptied(scope, self.moment.mono());
                }
            }

            followed.offload(batch);
            if active == Some(handle) {
                change = followed.change(change);
            }
        }

        let tables = self.unread.tables().iter();
        let telemetry = tables.map(|table| Telemetry::Undecodable { table }).collect();
        let instance = self.instance.clone().with_puller(puller);
        Ok(Decided::new().with_change(change).with_instance(instance).with_telemetry(telemetry))
    }
}
