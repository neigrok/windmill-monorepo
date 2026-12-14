use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sync_core::composition::Composition;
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

// The product whose registry reads a file's states: its directory's, kept as written, or the probe;
// a vector that names the contract's composition reads its states under it, kept as written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StateProduct {
    Probe,
    Kept(PathBuf),
    Composed,
}

impl StateProduct {
    const COMPOSITION: &str = "windmill";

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

    // The composition a vector's input names, or the file's product when it names none; a name
    // other than the contract's composition is no product.
    pub fn read_by(self, input: &Json) -> Result<Self, &'static str> {
        match input.get("composition").map(Json::as_str) {
            None => Ok(self),
            Some(Some(Self::COMPOSITION)) => Ok(Self::Composed),
            Some(_) => Err("composition is not 'windmill'"),
        }
    }

    pub fn registry(&self) -> Result<Arc<Registry>, CorpusError> {
        let registry = match self {
            Self::Probe => load_probe_registry()?,
            Self::Kept(path) => load_registry(path)?,
            Self::Composed => {
                let directory = Path::new(CONTRACT);
                let composition = Composition::load(directory).map_err(|error| {
                    CorpusError::CompositionRefused {
                        directory: PathBuf::from(directory),
                        error,
                    }
                })?;
                composition.registry().clone()
            }
        };

        Ok(Arc::new(registry))
    }

    // The state seeded and written back, or the refusal the store answers instead.
    pub fn round_trip(&self, registry: &Arc<Registry>, state: &Json) -> String {
        let dumped = match self {
            Self::Probe => ServerState::<MemoryProbeTables>::seeded(state, Arc::clone(registry))
                .and_then(|seeded| seeded.dump()),
            Self::Kept(_) | Self::Composed => {
                ServerState::<KeptSection>::seeded(state, Arc::clone(registry))
                    .and_then(|seeded| seeded.dump())
            }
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
            Self::Kept(_) | Self::Composed => {
                PgServerState::<KeptSection>::round_trip(state, registry, store).await
            }
        };

        match dumped {
            Ok(dumped) => dumped.as_str().to_string(),
            Err(error) => format!("refused: {error}"),
        }
    }
}

// A state a corpus file writes at one entry, a vector's input or expectation or a script line's, and
// the product that reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenState<'j> {
    entry: EntryName,
    state: &'j Json,
    product: StateProduct,
}

impl<'j> WrittenState<'j> {
    pub fn new(entry: &str, state: &'j Json, product: StateProduct) -> Self {
        Self {
            entry: EntryName::new(entry),
            state,
            product,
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

    pub fn product(&self) -> &StateProduct {
        &self.product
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
    let mut registries: BTreeMap<StateProduct, Arc<Registry>> = BTreeMap::new();
    let mut round_trips = Vec::new();
    for written in server_states(file)? {
        let registry = match registries.entry(written.product().clone()) {
            Entry::Occupied(loaded) => Arc::clone(loaded.get()),
            Entry::Vacant(absent) => Arc::clone(absent.insert(written.product().registry()?)),
        };

        let expected = Canonical::new(written.state()).as_str().to_string();
        let answered = written.product().round_trip(&registry, written.state());
        round_trips.push(RoundTrip::new(written.entry().clone(), expected, answered));
    }
    Ok(round_trips)
}

// Every server state a file writes, an object with an epoch and a clock at any vector or line, with
// the product that reads it.
pub fn server_states(file: &CorpusFile) -> Result<Vec<WrittenState<'_>>, CorpusError> {
    let product = StateProduct::new(file.path());

    let mut written = Vec::new();
    match file.document() {
        Document::Vectors(vectors) => {
            for vector in vectors {
                let name = vector.name().as_str();
                let read_by = product.clone().read_by(vector.input());
                let read_by = read_by.map_err(|reason| file.malformed(vector, reason))?;
                if let Some(state) = vector.input().get("state") {
                    let entry = format!("{name} input.state");
                    written.push(WrittenState::new(&entry, state, read_by.clone()));
                }
                if let Some(state) = vector.expect().get("state") {
                    let entry = format!("{name} expect.state");
                    written.push(WrittenState::new(&entry, state, read_by));
                }
            }
        }
        Document::Script(lines) => {
            for (index, line) in lines.iter().enumerate() {
                let line_number = index + 1;
                if let Some(state) = line.get("server") {
                    let entry = format!("line {line_number} server");
                    written.push(WrittenState::new(&entry, state, product.clone()));
                }
                if let Some(state) = line.get("state") {
                    let entry = format!("line {line_number} state");
                    written.push(WrittenState::new(&entry, state, product.clone()));
                }
            }
        }
        Document::Constants(_) => {}
    }

    Ok(written.into_iter().filter(WrittenState::is_server_state).collect())
}
