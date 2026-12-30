// How often a row was written. A batch inserts an entity at NEW and updates any other only where its version still stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(i64);

impl Version {
    pub const NEW: Self = Self(0);

    pub fn new(version: i64) -> Self {
        Self(version)
    }

    pub fn get(self) -> i64 {
        self.0
    }

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }

    pub fn is_new(self) -> bool {
        self == Self::NEW
    }
}
