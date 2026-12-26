use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::{FrameFault, Stopped};
use crate::model::replica_meta::ReplicaMeta;
use crate::outcome::Answer;
use crate::store::slice::SliceReader;

// The law's active binding, read from the store: what a host publishes, and what a write is planned under.
#[derive(Debug)]
pub struct BindingQuery;

impl BindingQuery {
    pub const NAME: &'static str = "binding";

    // It takes no argument.
    pub fn decode(args: &Json) -> Result<Self, FrameFault> {
        if !args.as_object().is_some_and(|members| members.holds_only(&[])) {
            return Err(FrameFault::shape("args", "an object of no member"));
        }

        Ok(Self)
    }

    // The active replica's binding; none in a store of no active replica, under which no write is planned.
    pub(crate) fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Answer, Stopped> {
        let Some(metas) = ReplicaMeta::every(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let metas: Vec<&ReplicaMeta> = metas.iter().collect();

        let binding = ReplicaMeta::active(&metas).map(ReplicaMeta::binding);
        Ok(Answer::Binding(binding))
    }
}
