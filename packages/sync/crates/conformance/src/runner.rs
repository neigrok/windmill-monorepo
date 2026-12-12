use sync_core::json::Json;

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::families;
use crate::names::VectorName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    Constants,
    Jcs,
}

impl Runner {
    pub fn run(self, file: &CorpusFile) -> Result<Run, CorpusError> {
        let answers = match self {
            Self::Constants => families::constants::answers(),
            Self::Jcs => families::jcs::answers(file)?,
        };

        Ok(Run::new(answers))
    }
}

pub struct Run {
    answers: Vec<(VectorName, Json)>,
}

impl Run {
    pub fn new(answers: Vec<(VectorName, Json)>) -> Self {
        Self { answers }
    }

    pub fn answers(&self) -> &[(VectorName, Json)] {
        &self.answers
    }
}
