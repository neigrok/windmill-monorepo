use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::given::Given;
use crate::instance::value::Instance;
use crate::queries::basis::{Basis, BasisPart};
use crate::queries::typed_query::TypedQuery;
use crate::store::slice::SliceReader;
use crate::views::subscription_set::SubscriptionSet;

// The scopes the active replica is subscribed to, with what the instance's tabs hold open.
#[derive(Debug)]
pub struct SubscriptionsQuery {
    instance: Instance,
}

impl SubscriptionsQuery {
    pub const NAME: &'static str = "subscriptions";

    pub fn new(instance: Instance) -> Self {
        Self { instance }
    }

    // It takes the instance, and no argument of the corpus's step.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self::new(instance))
    }
}

impl TypedQuery for SubscriptionsQuery {
    type Answer = SubscriptionSet;

    fn name(&self) -> &'static str {
        Self::NAME
    }

    // Its scopes are held open in the instance, which no change tells of.
    fn basis(&self) -> Basis {
        Basis::default().with(BasisPart::Store)
    }

    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped> {
        let set = SubscriptionSet::read(reader, registry, self.instance.open())?;
        set.ok_or(Stopped::Lacking)
    }
}
