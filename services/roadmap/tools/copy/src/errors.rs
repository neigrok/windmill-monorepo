use std::error::Error;
use std::fmt;
use std::io;

use sync_core::digest::Digest;
use sync_core::id::{AccountId, ScopeKey};
use sync_postgres::import::errors::ImportError;
use sync_server::errors::StoreFault;

// Why a copy stopped, worded from ids, counts and codes, never a record's value.
#[derive(Debug)]
pub enum CopyError {
    TargetHoldsScopes,
    TargetHoldsRows {
        table: &'static str,
        rows: u64,
    },
    Source {
        table: &'static str,
        cause: String,
    },
    UnreadColumn {
        table: &'static str,
        key: Box<str>,
        column: Box<str>,
    },
    UntabledType {
        type_name: Box<str>,
    },
    NoOwner {
        scope: ScopeKey,
        owner: AccountId,
    },
    Unproven {
        scope: ScopeKey,
        stored: Digest,
        rebuilt: Digest,
    },
    OverlayWithoutTree {
        overlay: ScopeKey,
    },
    Unmapped {
        scope: ScopeKey,
        type_name: Box<str>,
        id: Box<str>,
        place: Box<str>,
    },
    HeadUnplaced {
        scope: ScopeKey,
        cause: String,
    },
    UnreadOp {
        tree: Box<str>,
        seq: i64,
        verb: Box<str>,
    },
    ImportUnwritten(io::Error),
    Import(ImportError),
    ImportedOtherwise {
        entries: &'static str,
        read: u64,
        imported: u64,
    },
    Store(StoreFault),
    UnreadAccount {
        owner: Box<str>,
        cause: String,
    },
    AuditFound {
        findings: usize,
    },
    CountOther {
        scope: ScopeKey,
        type_name: Box<str>,
        entries: &'static str,
        read: u64,
        written: u64,
    },
    WrittenOtherwise {
        scope: ScopeKey,
        type_name: Box<str>,
        id: Box<str>,
        field: Box<str>,
    },
    HeadOtherwise {
        scope: ScopeKey,
        field: &'static str,
    },
    OwnerOtherwise {
        owner: Box<str>,
        field: &'static str,
    },
    ProjectedOtherwise {
        table: &'static str,
        key: Box<str>,
        field: Box<str>,
    },
    UnreadAnswers {
        cause: String,
    },
    NoAnswer {
        read: CppRead,
        key: Box<str>,
    },
    UnaskedAnswer {
        read: CppRead,
        key: Box<str>,
    },
    ServiceRefused {
        read: CppRead,
        key: Box<str>,
        cause: String,
    },
    AnswersDiffer {
        read: CppRead,
        keys: usize,
        differences: usize,
    },
    NothingCompared {
        read: CppRead,
    },
    Report {
        outcome: &'static str,
        cause: io::Error,
    },
}

impl CopyError {
    pub fn source(table: &'static str, error: &sqlx::Error) -> CopyError {
        CopyError::Source {
            table,
            cause: error.to_string(),
        }
    }

    // The code the report names it by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetHoldsScopes => "target-holds-scopes",
            Self::TargetHoldsRows { .. } => "target-holds-rows",
            Self::Source { .. } => "source-fault",
            Self::UnreadColumn { .. } => "unread-column",
            Self::UntabledType { .. } => "untabled-type",
            Self::NoOwner { .. } => "no-owner",
            Self::Unproven { .. } => "unproven",
            Self::OverlayWithoutTree { .. } => "overlay-without-tree",
            Self::Unmapped { .. } => "unmapped",
            Self::HeadUnplaced { .. } => "head-unplaced",
            Self::UnreadOp { .. } => "unread-op",
            Self::ImportUnwritten(_) => "import-unwritten",
            Self::Import(_) => "import-refused",
            Self::ImportedOtherwise { .. } => "imported-otherwise",
            Self::Store(_) => "store-fault",
            Self::UnreadAccount { .. } => "unread-account",
            Self::AuditFound { .. } => "audit-found",
            Self::CountOther { .. } => "count-other",
            Self::WrittenOtherwise { .. } => "written-otherwise",
            Self::HeadOtherwise { .. } => "head-otherwise",
            Self::OwnerOtherwise { .. } => "owner-otherwise",
            Self::ProjectedOtherwise { .. } => "projected-otherwise",
            Self::UnreadAnswers { .. } => "unread-answers",
            Self::NoAnswer { .. } => "no-answer",
            Self::UnaskedAnswer { .. } => "unasked-answer",
            Self::ServiceRefused { .. } => "service-refused",
            Self::AnswersDiffer { read, .. } => read.differ_code(),
            Self::NothingCompared { .. } => "nothing-compared",
            Self::Report { .. } => "report-unwritten",
        }
    }
}

impl fmt::Display for CopyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TargetHoldsScopes => write!(
                formatter,
                "the target's sync schema holds a scope; a copy fills a store that holds none"
            ),
            Self::TargetHoldsRows { table, rows } => write!(
                formatter,
                "the target's {table} holds {rows} rows; a copy fills roadmap's tables while they hold none"
            ),
            Self::Source { table, cause } => {
                write!(formatter, "the source's {table} could not be read: {cause}")
            }
            Self::UnreadColumn { table, key, column } => {
                write!(
                    formatter,
                    "{table} {key} holds a {column} the copy cannot read"
                )
            }
            Self::UntabledType { type_name } => write!(
                formatter,
                "the C++ registry declares {type_name}, which no table of the C++ server keeps"
            ),
            Self::NoOwner { scope, owner } => write!(
                formatter,
                "{} belongs to {}, whom the source's users do not hold",
                scope.as_str(),
                owner.as_str()
            ),
            Self::Unproven {
                scope,
                stored,
                rebuilt,
            } => write!(
                formatter,
                "{}'s rows rebuilt come to digest {rebuilt}, not the {stored} the C++ server stored",
                scope.as_str()
            ),
            Self::OverlayWithoutTree { overlay } => write!(
                formatter,
                "{} is an overlay of a tree the source does not hold",
                overlay.as_str()
            ),
            Self::Unmapped {
                scope,
                type_name,
                id,
                place,
            } => write!(
                formatter,
                "{} {type_name} {id}: the rails registry neither declares nor retires its {place}",
                scope.as_str()
            ),
            Self::HeadUnplaced { scope, cause } => {
                write!(
                    formatter,
                    "{} has no head the rails registry can place: {cause}",
                    scope.as_str()
                )
            }
            Self::UnreadOp { tree, seq, verb } => {
                write!(
                    formatter,
                    "tree_ops {tree} at seq {seq} holds a {verb}, a verb the C++ server never read"
                )
            }
            Self::ImportUnwritten(error) => {
                write!(
                    formatter,
                    "the mapped records could not be written as an import: {error}"
                )
            }
            Self::Import(error) => write!(formatter, "the import refused the copy: {error}"),
            Self::ImportedOtherwise {
                entries,
                read,
                imported,
            } => write!(
                formatter,
                "the import took {imported} {entries}, where the source held {read}"
            ),
            Self::Store(fault) => write!(formatter, "the target faulted: {fault}"),
            Self::UnreadAccount { owner, cause } => {
                write!(
                    formatter,
                    "{owner}'s roadmaps as written could not be read back: {cause}"
                )
            }
            Self::AuditFound { findings } => write!(
                formatter,
                "the digest audit of the written store found {findings} findings"
            ),
            Self::CountOther {
                scope,
                type_name,
                entries,
                read,
                written,
            } => write!(
                formatter,
                "{} holds {written} {type_name} {entries} written, where the source held {read}",
                scope.as_str()
            ),
            Self::WrittenOtherwise {
                scope,
                type_name,
                id,
                field,
            } => write!(
                formatter,
                "{} {type_name} {id} was written with another {field} than the source held",
                scope.as_str()
            ),
            Self::HeadOtherwise { scope, field } => write!(
                formatter,
                "{}'s head was written with another {field} than the source held",
                scope.as_str()
            ),
            Self::OwnerOtherwise { owner, field } => write!(
                formatter,
                "account {owner} was written with another {field} than the source held"
            ),
            Self::ProjectedOtherwise { table, key, field } => write!(
                formatter,
                "{table} {key} was written with another {field} than the source's rows make"
            ),
            Self::UnreadAnswers { cause } => {
                write!(formatter, "the C++ answers cannot be read: {cause}")
            }
            Self::NoAnswer { read, key } => write!(
                formatter,
                "the C++ {} answers hold none for {key}, which the copy holds",
                read.name()
            ),
            Self::UnaskedAnswer { read, key } => write!(
                formatter,
                "the C++ {} answers hold one for {key}, which the copy does not hold",
                read.name()
            ),
            Self::ServiceRefused { read, key, cause } => {
                write!(
                    formatter,
                    "the service's {} of {key} was refused: {cause}",
                    read.name()
                )
            }
            Self::AnswersDiffer {
                read,
                keys,
                differences,
            } => write!(
                formatter,
                "the service's {} differs from the C++ server's for {keys} keys, at {differences} field paths",
                read.name()
            ),
            Self::NothingCompared { read } => write!(
                formatter,
                "the service's {} was compared with no C++ answer, so it proves nothing",
                read.name()
            ),
            Self::Report { outcome, cause } => write!(
                formatter,
                "the copy {outcome}, but its report could not be written: {cause}"
            ),
        }
    }
}

impl Error for CopyError {}

impl From<StoreFault> for CopyError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

impl From<ImportError> for CopyError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

// Which of the C++ server's reads an answer is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CppRead {
    GetTree,
    ListTrees,
    Activity,
    Gallery,
}

impl CppRead {
    pub fn name(self) -> &'static str {
        match self {
            CppRead::GetTree => "get_tree",
            CppRead::ListTrees => "list_trees",
            CppRead::Activity => "activity",
            CppRead::Gallery => "gallery",
        }
    }

    pub fn differ_code(self) -> &'static str {
        match self {
            CppRead::GetTree => "trees-differ",
            CppRead::ListTrees => "lists-differ",
            CppRead::Activity => "activity-differs",
            CppRead::Gallery => "gallery-differs",
        }
    }
}

// Why a copy could not start: an argument or variable it is run with, the clock, or a registry it embeds.
#[derive(Debug)]
pub enum StartError {
    Usage,
    NoValue {
        argument: Box<str>,
    },
    UnknownArgument {
        argument: Box<str>,
    },
    NoVariable {
        variable: &'static str,
    },
    UnreadUrl {
        variable: &'static str,
    },
    Clock,
    Registry {
        registry: &'static str,
        cause: String,
    },
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => write!(
                formatter,
                "usage: roadmap-copy --answers <dir> --report <path> --app-origin <origin> [--rehearse], \
                 with SOURCE_DATABASE_URL and DATABASE_URL set"
            ),
            Self::NoValue { argument } => write!(formatter, "{argument} takes a value"),
            Self::UnknownArgument { argument } => {
                write!(formatter, "{argument} is no argument of roadmap-copy")
            }
            Self::NoVariable { variable } => write!(formatter, "{variable} is not set"),
            Self::UnreadUrl { variable } => write!(formatter, "{variable} is no PostgreSQL URL"),
            Self::Clock => write!(formatter, "the system clock stands before 1970"),
            Self::Registry { registry, cause } => {
                write!(
                    formatter,
                    "the {registry} registry embedded cannot be loaded: {cause}"
                )
            }
        }
    }
}

impl Error for StartError {}
