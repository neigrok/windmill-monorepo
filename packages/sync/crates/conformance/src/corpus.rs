use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

use sync_core::json::{Json, JsonError};

pub const GOLDEN_CORPUS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/corpus"
);

pub struct Corpus {
    root: PathBuf,
}

impl Corpus {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn files(&self) -> Result<Vec<String>, CorpusError> {
        let mut files = Vec::new();
        let mut directories = vec![String::new()];

        while let Some(directory) = directories.pop() {
            let location = self.root.join(&directory);
            let unreadable = |error: io::Error| CorpusError::Unreadable {
                path: location.clone(),
                kind: error.kind(),
            };

            for entry in fs::read_dir(&location).map_err(unreadable)? {
                let entry = entry.map_err(unreadable)?;
                let Ok(name) = entry.file_name().into_string() else {
                    return Err(CorpusError::NotUtf8Name { directory });
                };
                // A hidden file, such as a .DS_Store, is no corpus file.
                if name.starts_with('.') {
                    continue;
                }

                let path = format!("{directory}{name}");
                if entry.file_type().map_err(unreadable)?.is_dir() {
                    directories.push(format!("{path}/"));
                    continue;
                }
                if path != "README.md" {
                    files.push(path);
                }
            }
        }

        files.sort();
        Ok(files)
    }

    pub fn readme(&self) -> Result<String, CorpusError> {
        let location = self.root.join("README.md");

        fs::read_to_string(&location).map_err(|error| CorpusError::Unreadable {
            path: location,
            kind: error.kind(),
        })
    }

    pub fn read(&self, path: &str) -> Result<CorpusFile, CorpusError> {
        let location = self.root.join(path);
        let bytes = fs::read(&location).map_err(|error| CorpusError::Unreadable {
            path: location,
            kind: error.kind(),
        })?;

        if !path.ends_with(".jsonl") {
            let document = Json::parse(&bytes).map_err(|error| CorpusError::NotJson {
                path: path.into(),
                error,
            })?;
            return Ok(CorpusFile::new(path, document));
        }

        let mut lines = Vec::new();
        for (index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let value = Json::parse(line).map_err(|error| CorpusError::NotJson {
                path: format!("{path}:{}", index + 1),
                error,
            })?;
            lines.push(value);
        }

        Ok(CorpusFile::new(path, Json::Array(lines.into())))
    }
}

pub struct CorpusFile {
    path: String,
    document: Json,
}

impl CorpusFile {
    pub fn new(path: &str, document: Json) -> Self {
        Self {
            path: path.into(),
            document,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn vectors(&self) -> Result<Vec<Vector<'_>>, CorpusError> {
        let Some(items) = self.document.as_array() else {
            return Err(CorpusError::MalformedFile {
                path: self.path.clone(),
                reason: "is not an array of vectors",
            });
        };

        let mut names = BTreeSet::new();
        let mut vectors = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let malformed = |field| CorpusError::MalformedVector {
                path: self.path.clone(),
                index,
                field,
            };
            let name = item.get("name").and_then(Json::as_str).ok_or_else(|| malformed("name"))?;
            let input = item.get("input").ok_or_else(|| malformed("input"))?;
            let expect = item.get("expect").ok_or_else(|| malformed("expect"))?;

            if !names.insert(name) {
                return Err(CorpusError::RepeatedVector {
                    path: self.path.clone(),
                    name: name.into(),
                });
            }
            vectors.push(Vector {
                name,
                input,
                expect,
            });
        }

        Ok(vectors)
    }

    pub fn expectations(&self) -> Result<BTreeMap<&str, &Json>, CorpusError> {
        match &self.document {
            Json::Object(constants) => Ok(constants.iter().collect()),
            Json::Array(_) => {
                let vectors = self.vectors()?;
                Ok(vectors.iter().map(|vector| (vector.name(), vector.expect())).collect())
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => {
                Err(CorpusError::MalformedFile {
                    path: self.path.clone(),
                    reason: "is neither an array of vectors nor an object of constants",
                })
            }
        }
    }
}

pub struct Vector<'a> {
    name: &'a str,
    input: &'a Json,
    expect: &'a Json,
}

impl<'a> Vector<'a> {
    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn input(&self) -> &'a Json {
        self.input
    }

    pub fn expect(&self) -> &'a Json {
        self.expect
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CorpusError {
    Unreadable {
        path: PathBuf,
        kind: io::ErrorKind,
    },
    NotUtf8Name {
        directory: String,
    },
    NotJson {
        path: String,
        error: JsonError,
    },
    MalformedFile {
        path: String,
        reason: &'static str,
    },
    MalformedRoleRow {
        line: usize,
        row: String,
    },
    MalformedVector {
        path: String,
        index: usize,
        field: &'static str,
    },
    RepeatedVector {
        path: String,
        name: String,
    },
    MalformedInput {
        path: String,
        vector: String,
        reason: &'static str,
    },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, kind } => {
                write!(formatter, "cannot read {}: {kind}", path.display())
            }
            Self::NotUtf8Name { directory } => {
                write!(
                    formatter,
                    "a name in the corpus directory {directory:?} is not UTF-8"
                )
            }
            Self::NotJson { path, error } => write!(formatter, "{path} is not JSON: {error}"),
            Self::MalformedFile { path, reason } => write!(formatter, "{path} {reason}"),
            Self::MalformedRoleRow { line, row } => {
                write!(
                    formatter,
                    "README.md line {line} is no row of the role table: {row}"
                )
            }
            Self::MalformedVector { path, index, field } => {
                write!(formatter, "{path}: vector {index} lacks its {field}")
            }
            Self::RepeatedVector { path, name } => {
                write!(formatter, "{path}: the vector name {name:?} repeats")
            }
            Self::MalformedInput {
                path,
                vector,
                reason,
            } => {
                write!(formatter, "{path}: vector {vector:?}: {reason}")
            }
        }
    }
}

impl Error for CorpusError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_file_names_each_vector_once() {
        let document = Json::parse(
            br#"[
                {"name": "first", "input": {}, "expect": {}},
                {"name": "first", "input": {}, "expect": {}}
            ]"#,
        )
        .unwrap();
        let file = CorpusFile::new("family/file.json", document);

        let expectations = file.expectations();

        assert_eq!(
            expectations,
            Err(CorpusError::RepeatedVector {
                path: "family/file.json".into(),
                name: "first".into(),
            })
        );
    }
}
