#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CorpusPath(String);

impl CorpusPath {
    pub fn new(path: &str) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntryName(String);

impl EntryName {
    pub fn new(name: &str) -> Self {
        Self(name.into())
    }

    // A member of a script's line, counted from one.
    pub fn line(line: usize, member: &str) -> Self {
        Self(format!("line {line} {member}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
