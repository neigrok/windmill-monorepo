use sync_core::json::Json;

use crate::corpus::{CorpusFile, Document};
use crate::errors::CorpusError;
use crate::names::EntryName;

// A state a corpus file writes at one entry: input, expectation or script line.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenState<'j> {
    entry: EntryName,
    state: &'j Json,
}

impl<'j> WrittenState<'j> {
    pub fn new(entry: EntryName, state: &'j Json) -> Self {
        Self { entry, state }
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

// Every server state a file writes, an object with an epoch and a clock.
pub fn server_states(file: &CorpusFile) -> Result<Vec<WrittenState<'_>>, CorpusError> {
    let mut written = Vec::new();
    match file.document() {
        Document::Vectors(vectors) => {
            for vector in vectors {
                let name = vector.name().as_str();
                if let Some(state) = vector.input().get("state") {
                    let entry = EntryName::new(&format!("{name} input.state"));
                    written.push(WrittenState::new(entry, state));
                }
                if let Some(state) = vector.expect().get("state") {
                    let entry = EntryName::new(&format!("{name} expect.state"));
                    written.push(WrittenState::new(entry, state));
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
                    written.push(WrittenState::new(entry, state));
                }
            }
        }
        Document::Constants(_) => {}
    }

    Ok(written.into_iter().filter(WrittenState::is_server_state).collect())
}
