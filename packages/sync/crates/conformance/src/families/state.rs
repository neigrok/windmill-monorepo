use std::path::{Path, PathBuf};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_memory::state::{KeptSection, ServerState};
use sync_postgres::store::PgStore;
use sync_probe::memory::MemoryProbeTables;

use crate::corpus::{CorpusFile, Document};
use crate::errors::CorpusError;
use crate::names::{CorpusPath, EntryName};
use crate::postgres::PgServerState;
use crate::probe::{CONTRACT, load_probe_registry, load_registry};

// The product whose registry reads a file's states: its directory's, kept as written, or the probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateProduct {
    Probe,
    Kept(PathBuf),
}

impl StateProduct {
    pub fn new(path: &CorpusPath) -> Self {
        let Some((directory, _)) = path.as_str().split_once('/') else {
            return Self::Probe;
        };

        let registry = Path::new(CONTRACT).join(format!("{directory}.registry.json"));
        if !registry.is_file() {
            return Self::Probe;
        }

        Self::Kept(registry)
    }

    pub fn registry(&self) -> Result<Arc<Registry>, CorpusError> {
        let registry = match self {
            Self::Probe => load_probe_registry()?,
            Self::Kept(path) => load_registry(path)?,
        };

        Ok(Arc::new(registry))
    }

    // The state seeded and written back, or the refusal the store answers instead.
    pub fn round_trip(&self, registry: &Arc<Registry>, state: &Json) -> String {
        let dumped = match self {
            Self::Probe => ServerState::<MemoryProbeTables>::seeded(state, Arc::clone(registry))
                .and_then(|seeded| seeded.dump()),
            Self::Kept(_) => ServerState::<KeptSection>::seeded(state, Arc::clone(registry))
                .and_then(|seeded| seeded.dump()),
        };

        match dumped {
            Ok(dumped) => dumped.as_str().to_string(),
            Err(error) => format!("refused: {error}"),
        }
    }

    // The state seeded into an empty PostgreSQL store and dumped back, or the refusal instead.
    pub async fn round_trip_postgres(
        &self,
        registry: &Arc<Registry>,
        store: &PgStore,
        state: &Json,
    ) -> String {
        let registry = Arc::clone(registry);
        let dumped = match self {
            Self::Probe => {
                PgServerState::<MemoryProbeTables>::round_trip(state, registry, store).await
            }
            Self::Kept(_) => PgServerState::<KeptSection>::round_trip(state, registry, store).await,
        };

        match dumped {
            Ok(dumped) => dumped.as_str().to_string(),
            Err(error) => format!("refused: {error}"),
        }
    }
}

// A state a corpus file writes at one entry: a vector's input or expectation, or a script line's.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenState<'j> {
    entry: EntryName,
    state: &'j Json,
}

impl<'j> WrittenState<'j> {
    pub fn new(entry: &str, state: &'j Json) -> Self {
        Self {
            entry: EntryName::new(entry),
            state,
        }
    }

    // A server state is an object with an epoch and a clock; any other state is a replica's.
    pub fn is_server_state(&self) -> bool {
        self.state.get("epoch").is_some() && self.state.get("clock").is_some()
    }

    pub fn entry(&self) -> &EntryName {
        &self.entry
    }

    pub fn state(&self) -> &'j Json {
        self.state
    }
}

// One server state of a corpus file, as written and as a store wrote it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTrip {
    entry: EntryName,
    expected: String,
    answered: String,
}

impl RoundTrip {
    pub fn new(entry: EntryName, expected: String, answered: String) -> Self {
        Self {
            entry,
            expected,
            answered,
        }
    }

    pub fn entry(&self) -> &EntryName {
        &self.entry
    }

    pub fn expected(&self) -> &str {
        &self.expected
    }

    pub fn answered(&self) -> &str {
        &self.answered
    }

    pub fn holds(&self) -> bool {
        self.expected == self.answered
    }
}

// Every server state a file writes, as the memory store writes it back.
pub fn round_trips(file: &CorpusFile) -> Result<Vec<RoundTrip>, CorpusError> {
    let server_states = server_states(file);
    if server_states.is_empty() {
        return Ok(Vec::new());
    }

    let product = StateProduct::new(file.path());
    let registry = product.registry()?;

    let round_trips = server_states.into_iter().map(|written| {
        let expected = Canonical::new(written.state()).as_str().to_string();
        let answered = product.round_trip(&registry, written.state());
        RoundTrip::new(written.entry().clone(), expected, answered)
    });
    Ok(round_trips.collect())
}

// Every server state a file writes: an object with an epoch and a clock, at any vector or line.
pub fn server_states(file: &CorpusFile) -> Vec<WrittenState<'_>> {
    let mut written = Vec::new();
    match file.document() {
        Document::Vectors(vectors) => {
            for vector in vectors {
                let name = vector.name().as_str();
                if let Some(state) = vector.input().get("state") {
                    written.push(WrittenState::new(&format!("{name} input.state"), state));
                }
                if let Some(state) = vector.expect().get("state") {
                    written.push(WrittenState::new(&format!("{name} expect.state"), state));
                }
            }
        }
        Document::Script(lines) => {
            for (index, line) in lines.iter().enumerate() {
                let line_number = index + 1;
                if let Some(state) = line.get("server") {
                    written.push(WrittenState::new(
                        &format!("line {line_number} server"),
                        state,
                    ));
                }
                if let Some(state) = line.get("state") {
                    written.push(WrittenState::new(
                        &format!("line {line_number} state"),
                        state,
                    ));
                }
            }
        }
        Document::Constants(_) => {}
    }

    written.into_iter().filter(WrittenState::is_server_state).collect()
}
