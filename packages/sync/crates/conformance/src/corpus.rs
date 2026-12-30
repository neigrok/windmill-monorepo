use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use sync_core::json::{Json, Object};

use crate::errors::CorpusError;
use crate::names::{CorpusPath, EntryName};

pub const GOLDEN_CORPUS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/corpus"
);

// The vectors of one account change over several stores, beside the golden corpus and in its form.
pub const ACCOUNT_CHANGES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../api-contract/sync/account-changes"
);

pub struct Corpus {
    root: PathBuf,
}

impl Corpus {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn files(&self) -> Result<Vec<CorpusPath>, CorpusError> {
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
                let name =
                    entry.file_name().into_string().map_err(|name| CorpusError::NotUtf8Name {
                        directory: location.clone(),
                        name,
                    })?;

                // A hidden file, such as a .DS_Store, is no corpus file.
                if name.starts_with('.') {
                    continue;
                }

                let path = format!("{directory}{name}");
                let file_type = entry.file_type().map_err(unreadable)?;
                if file_type.is_dir() {
                    directories.push(format!("{path}/"));
                    continue;
                }

                // The README is the corpus's contract, read through readme().
                if path == "README.md" {
                    continue;
                }

                files.push(CorpusPath::new(&path));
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

    pub fn read(&self, path: &CorpusPath) -> Result<CorpusFile, CorpusError> {
        let location = self.root.join(path.as_str());
        let bytes = fs::read(&location).map_err(|error| CorpusError::Unreadable {
            path: location,
            kind: error.kind(),
        })?;

        let document = Document::new(path, &bytes)?;

        Ok(CorpusFile::new(path.clone(), document))
    }
}

pub struct CorpusFile {
    path: CorpusPath,
    document: Document,
}

impl CorpusFile {
    pub fn new(path: CorpusPath, document: Document) -> Self {
        Self { path, document }
    }

    pub fn path(&self) -> &CorpusPath {
        &self.path
    }

    // A vector of this file whose input the family cannot read, and why.
    pub fn malformed(&self, vector: &Vector, reason: &'static str) -> CorpusError {
        CorpusError::MalformedInput {
            path: self.path.clone(),
            vector: vector.name().clone(),
            reason,
        }
    }

    // A line of this script a runner cannot read, and why.
    pub fn malformed_line(&self, line: usize, reason: &'static str) -> CorpusError {
        CorpusError::MalformedLine {
            path: self.path.clone(),
            line,
            reason,
        }
    }

    pub fn vectors(&self) -> Result<&[Vector], CorpusError> {
        match &self.document {
            Document::Vectors(vectors) => Ok(vectors),
            Document::Constants(_) => Err(CorpusError::MalformedFile {
                path: self.path.clone(),
                reason: "holds constants, not vectors",
            }),
            Document::Script(_) => Err(CorpusError::MalformedFile {
                path: self.path.clone(),
                reason: "is a script of lines, not vectors",
            }),
        }
    }

    // A script's lines, each with its number from one.
    pub fn lines(&self) -> Result<impl Iterator<Item = (usize, &Json)>, CorpusError> {
        match &self.document {
            Document::Script(lines) => Ok((1..).zip(lines)),
            Document::Vectors(_) => Err(CorpusError::MalformedFile {
                path: self.path.clone(),
                reason: "holds vectors, not a script of lines",
            }),
            Document::Constants(_) => Err(CorpusError::MalformedFile {
                path: self.path.clone(),
                reason: "holds constants, not a script of lines",
            }),
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    // What each entry expects of a server: of a script, every response, every live frame, and the end state.
    pub fn expectations(&self) -> Result<BTreeMap<EntryName, &Json>, CorpusError> {
        match &self.document {
            Document::Vectors(vectors) => {
                Ok(vectors.iter().map(|vector| (vector.name().clone(), vector.expect())).collect())
            }
            Document::Constants(constants) => Ok(constants
                .members()
                .iter()
                .map(|(name, value)| (EntryName::new(name), value))
                .collect()),
            Document::Script(_) => Ok(self
                .lines()?
                .flat_map(|(line, entry)| {
                    let at_end = entry.get("end").and(entry.get("server"));
                    let expected = [
                        ("response", entry.get("response")),
                        ("frame", entry.get("frame")),
                        ("server", at_end),
                    ];
                    expected.into_iter().filter_map(move |(member, expected)| {
                        Some((EntryName::line(line, member), expected?))
                    })
                })
                .collect()),
        }
    }
}

pub enum Document {
    Vectors(Vec<Vector>),
    Constants(Object),
    Script(Box<[Json]>),
}

impl Document {
    pub fn new(path: &CorpusPath, bytes: &[u8]) -> Result<Self, CorpusError> {
        if path.as_str().ends_with(".jsonl") {
            let mut lines = Vec::new();

            for (index, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
                if line.is_empty() {
                    continue;
                }

                let value = Json::parse(line).map_err(|error| CorpusError::NotJsonLine {
                    path: path.clone(),
                    line: index + 1,
                    error,
                })?;
                lines.push(value);
            }

            return Ok(Self::Script(lines.into()));
        }

        let value = Json::parse(bytes).map_err(|error| CorpusError::NotJson {
            path: path.clone(),
            error,
        })?;

        match value {
            Json::Object(constants) => Ok(Self::Constants(constants)),
            Json::Array(items) => {
                let mut names = BTreeSet::new();
                let mut vectors = Vec::new();

                for (index, item) in items.iter().enumerate() {
                    let vector = Vector::new(path, index, item)?;
                    if !names.insert(vector.name().clone()) {
                        return Err(CorpusError::RepeatedVector {
                            path: path.clone(),
                            name: vector.name().clone(),
                        });
                    }

                    vectors.push(vector);
                }

                Ok(Self::Vectors(vectors))
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::String(_) => {
                Err(CorpusError::MalformedFile {
                    path: path.clone(),
                    reason: "is neither an array of vectors nor an object of constants",
                })
            }
        }
    }
}

pub struct Vector {
    name: EntryName,
    input: Json,
    expect: Json,
}

impl Vector {
    pub fn new(path: &CorpusPath, index: usize, item: &Json) -> Result<Self, CorpusError> {
        let malformed = |field| CorpusError::MalformedVector {
            path: path.clone(),
            index,
            field,
        };

        let name = item.get("name").and_then(Json::as_str).ok_or_else(|| malformed("name"))?;
        let input = item.get("input").ok_or_else(|| malformed("input"))?;
        let expect = item.get("expect").ok_or_else(|| malformed("expect"))?;

        Ok(Self {
            name: EntryName::new(name),
            input: input.clone(),
            expect: expect.clone(),
        })
    }

    pub fn name(&self) -> &EntryName {
        &self.name
    }

    pub fn input(&self) -> &Json {
        &self.input
    }

    pub fn expect(&self) -> &Json {
        &self.expect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_file_names_each_vector_once() {
        let path = CorpusPath::new("family/file.json");

        let document = Document::new(
            &path,
            br#"[
                {"name": "first", "input": {}, "expect": {}},
                {"name": "first", "input": {}, "expect": {}}
            ]"#,
        );

        assert_eq!(
            document.err(),
            Some(CorpusError::RepeatedVector {
                path,
                name: EntryName::new("first"),
            })
        );
    }

    #[test]
    fn a_script_expects_each_response_each_frame_and_its_last_server_state_by_line() {
        let path = CorpusPath::new("family/file.jsonl");
        let document = Document::new(
            &path,
            br#"{"transcript": "one", "server": {"epoch": "Epoch one"}}
{"step": 1, "http": "push", "request": {}, "response": {"status": 200}}
{"step": 2, "device": "phone", "do": "commit", "returns": "g1"}
{"step": 3, "device": "phone", "frame": {"op": "change"}, "returns": "applied"}
{"step": 4, "server": "load", "state": {"epoch": "Epoch two"}}
{"end": true, "server": {"epoch": "Epoch two"}, "devices": {}}
"#,
        )
        .unwrap();
        let file = CorpusFile::new(path.clone(), document);

        let expectations = file.expectations().unwrap();
        let expectations: Vec<(&str, &str)> = expectations
            .iter()
            .map(|(entry, expected)| (entry.as_str(), expected.as_str().unwrap_or("an object")))
            .collect();
        let vectors = file.vectors().err();

        assert_eq!(
            expectations,
            [
                ("line 2 response", "an object"),
                ("line 4 frame", "an object"),
                ("line 6 server", "an object"),
            ]
        );
        assert_eq!(
            vectors,
            Some(CorpusError::MalformedFile {
                path,
                reason: "is a script of lines, not vectors",
            })
        );
    }
}
