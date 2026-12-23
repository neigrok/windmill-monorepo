// The account a journal belongs to, as the platform names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(Box<str>);

impl AccountId {
    pub fn new(id: &str) -> AccountId {
        AccountId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// A stored passage. Storage mints it, and the passage keeps it for as long as its text stands on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassageId(i64);

impl PassageId {
    pub fn new(id: i64) -> PassageId {
        PassageId(id)
    }

    pub fn value(self) -> i64 {
        self.0
    }
}

// An echo, by its two passages: the page's own and the older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EchoId {
    trigger: PassageId,
    matched: PassageId,
}

impl EchoId {
    pub fn new(trigger: PassageId, matched: PassageId) -> EchoId {
        EchoId { trigger, matched }
    }

    pub fn trigger(self) -> PassageId {
        self.trigger
    }

    pub fn matched(self) -> PassageId {
        self.matched
    }
}

// The version a row was stored at: the store moves it at every write, and a write names the one it loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    // Of a row not stored yet.
    pub const UNSTORED: Version = Version(0);

    pub fn new(value: u64) -> Version {
        Version(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}
