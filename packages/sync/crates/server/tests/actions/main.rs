#![cfg(test)]

mod call;
mod hello;
mod pull;
mod recorded;

use std::error::Error;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::errors::JsonError;
use sync_core::id::AccountId;
use sync_core::json::Json;
use sync_memory::clock::MemoryClock;
use sync_memory::credentials::MemoryCredentials;
use sync_memory::state::ServerState;
use sync_memory::store::MemoryStore;
use sync_probe::memory::MemoryProbeTables;
use sync_server::envelope::Answer;
use sync_server::ports::principal::{Session, SessionId};

use crate::recorded::{Log, RecordedStore};

// The state seeded under the registry, its every read recorded in the log.
pub(crate) fn recorded_store(
    state: &str,
    registry: &Arc<Registry>,
    log: &Arc<Log>,
) -> Result<RecordedStore<MemoryStore<MemoryProbeTables>>, Box<dyn Error>> {
    let state = Json::parse(state.as_bytes())?;
    let seeded = ServerState::<MemoryProbeTables>::seeded(&state, Arc::clone(registry))?;
    let store = MemoryStore::new(seeded.store().snapshot()?);
    Ok(RecordedStore::new(store, Arc::clone(log)))
}

// John Doe's phone session, alive at every time these tests serve at.
pub(crate) fn johns_phone() -> Result<MemoryCredentials, Box<dyn Error>> {
    let now = EpochMs::new(1_000_000).ok_or("1 000 000 ms is a safe count")?;
    let expires_at = EpochMs::new(9_000_000).ok_or("9 000 000 ms is a safe count")?;
    let john = AccountId::new("John Doe")?;

    let session = Session::new(SessionId::new("s_john"), john, expires_at);
    let clock = Arc::new(MemoryClock::new(now));
    Ok(MemoryCredentials::new(clock).with_session("john-phone", session))
}

pub(crate) fn body(answer: &Answer) -> Result<Json, JsonError> {
    Json::parse(answer.body().as_str().as_bytes())
}
