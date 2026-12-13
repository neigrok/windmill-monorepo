use crate::ledger::Node;
use crate::names::{CorpusPath, EntryName};
use crate::roles::Role;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    Unlisted {
        path: CorpusPath,
    },
    Vanished {
        path: CorpusPath,
    },
    Repeated {
        path: CorpusPath,
    },
    UnclearRole {
        path: CorpusPath,
        roles: Vec<Role>,
    },
    OutOfRole {
        path: CorpusPath,
        role: Role,
        standing_roles: Vec<Role>,
    },
    Unanswered {
        path: CorpusPath,
        entry: EntryName,
    },
    AnsweredTwice {
        path: CorpusPath,
        entry: EntryName,
    },
    NotInFile {
        path: CorpusPath,
        entry: EntryName,
    },
    Mismatch {
        path: CorpusPath,
        entry: EntryName,
        expected: String,
        answered: String,
    },
    PendingPasses {
        path: CorpusPath,
        entry: EntryName,
        node: Node,
    },
}
