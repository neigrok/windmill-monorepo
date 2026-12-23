use std::sync::Arc;

use binding::binding::{BoundJournal, JournalBinding};
use binding::projection::JournalProjection;
use binding::rules::JournalRules;
use sync_conformance::families::admit::AdmitProduct;
use sync_core::json::Json;
use sync_memory::errors::{StateError, StateFault};
use sync_memory::state::ServerState;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{NoCommands, NothingElsewhere};
use sync_server::ports::store::Store;

use crate::section::JournalSection;

// Journal as the admit family admits a vector: bound afresh over a store's tables.
pub struct JournalAdmission<F> {
    tables: F,
}

impl<F> JournalAdmission<F> {
    pub fn new(tables: F) -> Self {
        Self { tables }
    }
}

impl<P, S, F: Fn() -> (P, S)>
    AdmitProduct<JournalRules, NoCommands, NoInverses, NothingElsewhere, JournalProjection<P, S>>
    for JournalAdmission<F>
{
    type Section = JournalSection;

    fn binding(&self) -> Result<BoundJournal<P, S>, StateError> {
        let (pages, spans) = (self.tables)();
        let binding = JournalBinding::new().and_then(|journal| journal.into_binding(pages, spans));
        binding.map_err(|error| {
            StateError::new("registry", StateFault::Product(error.to_string().into()))
        })
    }

    // Echoes knows each page as the rows left have it, or the state is an error.
    fn state_left(&self, after: &ServerState<JournalSection>) -> Result<Json, StateError> {
        let state = after.to_json()?;

        let registry = Arc::clone(after.store().registry());
        let rebuilt =
            ServerState::<JournalSection>::seeded(&state, registry)?.store().snapshot()?;
        let held = after.store().snapshot()?;
        if rebuilt.product().contents() != held.product().contents() {
            let reason = format!("holds {:?}, not {:?}", held.product(), rebuilt.product());
            return Err(StateError::new(
                "journal.echo_pages",
                StateFault::Product(reason.into()),
            ));
        }
        Ok(state)
    }
}
