use std::path::{Path, PathBuf};
use std::sync::Arc;

use sync_core::composition::Composition;
use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::corpus::{CorpusFile, Document};
use crate::errors::CorpusError;
use crate::names::{CorpusPath, EntryName};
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

    // The probe's tables alone are built here; another product's section is kept beside the store.
    pub fn has_tables(&self) -> bool {
        match self {
            Self::Probe => true,
            Self::Kept(_) | Self::Composed => false,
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
    pub fn new(entry: EntryName, state: &'j Json, product: StateProduct) -> Self {
        Self {
            entry,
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
                    let entry = EntryName::new(&format!("{name} input.state"));
                    written.push(WrittenState::new(entry, state, read_by.clone()));
                }
                if let Some(state) = vector.expect().get("state") {
                    let entry = EntryName::new(&format!("{name} expect.state"));
                    written.push(WrittenState::new(entry, state, read_by));
                }
            }
        }
        Document::Script(_) => {
            for (line, entry) in file.lines()? {
                for member in ["server", "state"] {
                    let Some(state) = entry.get(member) else {
                        continue;
                    };
                    let entry = EntryName::line(line, member);
                    written.push(WrittenState::new(entry, state, product.clone()));
                }
            }
        }
        Document::Constants(_) => {}
    }

    Ok(written.into_iter().filter(WrittenState::is_server_state).collect())
}
