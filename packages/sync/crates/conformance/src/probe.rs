use std::fs;
use std::path::{Path, PathBuf};

use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::CorpusError;

pub const PROBE_REGISTRY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/probe.registry.json"
);

pub const CONTRACT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../api-contract/sync");

// The registry whose types the identity, join and digest vectors name.
pub fn load_probe_registry() -> Result<Registry, CorpusError> {
    load_registry(Path::new(PROBE_REGISTRY))
}

pub fn load_registry(path: &Path) -> Result<Registry, CorpusError> {
    let bytes = fs::read(path).map_err(|error| CorpusError::Unreadable {
        path: PathBuf::from(path),
        kind: error.kind(),
    })?;
    let document = Json::parse(&bytes).map_err(|error| CorpusError::RegistryNotJson {
        path: PathBuf::from(path),
        error,
    })?;

    Registry::load(&document).map_err(|error| CorpusError::RegistryRefused {
        path: PathBuf::from(path),
        error,
    })
}
