use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;

use sync_core::errors::{CompositionError, JoinError, JsonError, RecordError, RegistryError};

use crate::names::{CorpusPath, EntryName};

#[derive(Clone, Debug, PartialEq)]
pub enum CorpusError {
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
    },
    NotUtf8Name {
        directory: PathBuf,
        name: OsString,
    },
    NotJson {
        path: CorpusPath,
        error: JsonError,
    },
    NotJsonLine {
        path: CorpusPath,
        line: usize,
        error: JsonError,
    },
    MalformedFile {
        path: CorpusPath,
        reason: &'static str,
    },
    MalformedRoleRow {
        line: usize,
        row: String,
    },
    MalformedVector {
        path: CorpusPath,
        index: usize,
        field: &'static str,
    },
    RepeatedVector {
        path: CorpusPath,
        name: EntryName,
    },
    MalformedInput {
        path: CorpusPath,
        vector: EntryName,
        reason: &'static str,
    },
    MalformedLine {
        path: CorpusPath,
        line: usize,
        reason: &'static str,
    },
    RefusedRegistry {
        path: CorpusPath,
        vector: EntryName,
        error: RegistryError,
    },
    RefusedRecord {
        path: CorpusPath,
        vector: EntryName,
        error: RecordError,
    },
    RefusedJoin {
        path: CorpusPath,
        vector: EntryName,
        error: JoinError,
    },
    AnswerNotJson {
        path: CorpusPath,
        vector: EntryName,
        error: JsonError,
    },
    RegistryNotJson {
        path: PathBuf,
        error: JsonError,
    },
    RegistryRefused {
        path: PathBuf,
        error: RegistryError,
    },
    CompositionRefused {
        directory: PathBuf,
        error: CompositionError,
    },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, kind } => {
                write!(formatter, "cannot read {}: {kind}", path.display())
            }
            Self::NotUtf8Name { directory, name } => {
                write!(
                    formatter,
                    "the name {name:?} in {} is not UTF-8",
                    directory.display()
                )
            }
            Self::NotJson { path, error } => {
                write!(formatter, "{} is not JSON: {error}", path.as_str())
            }
            Self::NotJsonLine { path, line, error } => {
                write!(
                    formatter,
                    "{} line {line} is not JSON: {error}",
                    path.as_str()
                )
            }
            Self::MalformedFile { path, reason } => {
                write!(formatter, "{} {reason}", path.as_str())
            }
            Self::MalformedRoleRow { line, row } => {
                write!(
                    formatter,
                    "README.md line {line} is no row of the role table: {row}"
                )
            }
            Self::MalformedVector { path, index, field } => {
                write!(
                    formatter,
                    "{}: vector {index} lacks its {field}",
                    path.as_str()
                )
            }
            Self::RepeatedVector { path, name } => {
                write!(
                    formatter,
                    "{}: the vector name {:?} repeats",
                    path.as_str(),
                    name.as_str()
                )
            }
            Self::MalformedInput {
                path,
                vector,
                reason,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: {reason}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::MalformedLine { path, line, reason } => {
                write!(formatter, "{} line {line}: {reason}", path.as_str())
            }
            Self::RefusedRegistry {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its registry is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RefusedRecord {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its record is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RefusedJoin {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: its join is refused: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::AnswerNotJson {
                path,
                vector,
                error,
            } => {
                write!(
                    formatter,
                    "{}: vector {:?}: the answer it encodes reads back as no JSON: {error}",
                    path.as_str(),
                    vector.as_str()
                )
            }
            Self::RegistryNotJson { path, error } => {
                write!(
                    formatter,
                    "the registry {} is not JSON: {error}",
                    path.display()
                )
            }
            Self::RegistryRefused { path, error } => {
                write!(
                    formatter,
                    "the registry {} is refused: {error}",
                    path.display()
                )
            }
            Self::CompositionRefused { directory, error } => {
                write!(
                    formatter,
                    "the composition in {} is refused: {error}",
                    directory.display()
                )
            }
        }
    }
}

impl Error for CorpusError {}
