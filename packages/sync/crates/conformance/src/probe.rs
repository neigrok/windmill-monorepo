use std::fs;
use std::path::PathBuf;

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::CorpusError;

pub const PROBE_REGISTRY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/probe.registry.json"
);

// The registry whose types the identity, join and digest vectors name.
pub fn load_probe_registry() -> Result<Registry, CorpusError> {
    let probe_path = PathBuf::from(PROBE_REGISTRY);
    let probe_bytes = fs::read(&probe_path).map_err(|error| CorpusError::Unreadable {
        path: probe_path.clone(),
        kind: error.kind(),
    })?;
    let probe = Json::parse(&probe_bytes).map_err(|error| CorpusError::ProbeNotJson {
        path: probe_path.clone(),
        error,
    })?;

    Registry::load(&probe).map_err(|error| CorpusError::ProbeRefused {
        path: probe_path,
        error,
    })
}
