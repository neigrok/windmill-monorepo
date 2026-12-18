use std::error::Error;
use std::fmt;
use std::io;

use sync_core::digest::Digest;
use sync_core::id::{AccountId, ScopeKey};
use sync_postgres::import::errors::ImportError;
use sync_server::errors::StoreFault;

use crate::report::Step;

// Why a copy stopped, each worded from ids, counts and codes alone: its words reach the report, which holds no
// title, text, name or note, so no variant carries a record's value.
#[derive(Debug)]
pub enum CopyError {
    TargetHoldsScopes,
    TargetHoldsRows {
        table: &'static str,
        rows: u64,
    },
    Source {
        statement: &'static str,
        cause: String,
    },
    UnreadColumn {
        table: &'static str,
        scope: Box<str>,
        column: Box<str>,
    },
    UntabledType {
        type_name: Box<str>,
    },
    UnreadScope {
        key: Box<str>,
        column: &'static str,
    },
    UnreadOwner {
        owner: Box<str>,
        column: &'static str,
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
    UnreadOp {
        tree: Box<str>,
        seq: i64,
        verb: Box<str>,
    },
    ImportUnwritten(io::Error),
    Import(ImportError),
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
    ProjectedOtherwise {
        table: &'static str,
        put: usize,
        held: u64,
    },
    UnreadAnswers {
        cause: String,
    },
    NoAnswer {
        tree: Box<str>,
    },
    UnaskedAnswer {
        tree: Box<str>,
    },
    ServiceRefused {
        tree: Box<str>,
        cause: String,
    },
    TreesDiffer {
        trees: usize,
        differences: usize,
    },
    Report(io::Error),
}

impl CopyError {
    pub fn source(statement: &'static str, error: &sqlx::Error) -> CopyError {
        CopyError::Source {
            statement,
            cause: error.to_string(),
        }
    }

    // The step a copy stood at when it stopped.
    pub fn step(&self) -> Step {
        match self {
            Self::TargetHoldsScopes | Self::TargetHoldsRows { .. } => Step::Refuse,
            Self::Source { .. }
            | Self::UnreadColumn { .. }
            | Self::UntabledType { .. }
            | Self::UnreadScope { .. }
            | Self::UnreadOwner { .. }
            | Self::NoOwner { .. }
            | Self::UnreadAnswers { .. } => Step::Read,
            Self::Unproven { .. } => Step::Prove,
            Self::OverlayWithoutTree { .. }
            | Self::Unmapped { .. }
            | Self::UnreadOp { .. }
            | Self::ImportUnwritten(_) => Step::Map,
            Self::Import(_) | Self::Store(_) | Self::UnreadAccount { .. } => Step::Write,
            Self::AuditFound { .. }
            | Self::CountOther { .. }
            | Self::WrittenOtherwise { .. }
            | Self::HeadOtherwise { .. }
            | Self::ProjectedOtherwise { .. }
            | Self::NoAnswer { .. }
            | Self::UnaskedAnswer { .. }
            | Self::ServiceRefused { .. }
            | Self::TreesDiffer { .. } => Step::Verify,
            Self::Report(_) => Step::Commit,
        }
    }

    // The machine code the report names it by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetHoldsScopes => "target-holds-scopes",
            Self::TargetHoldsRows { .. } => "target-holds-rows",
            Self::Source { .. } => "source-fault",
            Self::UnreadColumn { .. } => "unread-column",
            Self::UntabledType { .. } => "untabled-type",
            Self::UnreadScope { .. } => "unread-scope",
            Self::UnreadOwner { .. } => "unread-owner",
            Self::NoOwner { .. } => "no-owner",
            Self::Unproven { .. } => "unproven",
            Self::OverlayWithoutTree { .. } => "overlay-without-tree",
            Self::Unmapped { .. } => "unmapped",
            Self::UnreadOp { .. } => "unread-op",
            Self::ImportUnwritten(_) => "import-unwritten",
            Self::Import(_) => "import-refused",
            Self::Store(_) => "store-fault",
            Self::UnreadAccount { .. } => "unread-account",
            Self::AuditFound { .. } => "audit-found",
            Self::CountOther { .. } => "count-other",
            Self::WrittenOtherwise { .. } => "written-otherwise",
            Self::HeadOtherwise { .. } => "head-otherwise",
            Self::ProjectedOtherwise { .. } => "projected-otherwise",
            Self::UnreadAnswers { .. } => "unread-answers",
            Self::NoAnswer { .. } => "no-answer",
            Self::UnaskedAnswer { .. } => "unasked-answer",
            Self::ServiceRefused { .. } => "service-refused",
            Self::TreesDiffer { .. } => "trees-differ",
            Self::Report(_) => "report-unwritten",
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
            Self::Source { statement, cause } => {
                write!(
                    formatter,
                    "the source's {statement} could not be read: {cause}"
                )
            }
            Self::UnreadColumn {
                table,
                scope,
                column,
            } => write!(
                formatter,
                "{table} of {scope} holds a {column} the C++ feed would not have read"
            ),
            Self::UntabledType { type_name } => write!(
                formatter,
                "the C++ registry declares {type_name}, which no table of the C++ server keeps"
            ),
            Self::UnreadScope { key, column } => {
                write!(formatter, "sync_scopes {key} holds a {column} no scope has")
            }
            Self::UnreadOwner { owner, column } => {
                write!(formatter, "users {owner} holds a {column} no account has")
            }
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
                "{} {type_name} {id}: the rails registry does not take its {place}",
                scope.as_str()
            ),
            Self::UnreadOp { tree, seq, verb } => write!(
                formatter,
                "tree_ops {tree} at seq {seq} holds a {verb} whose deed cannot be read"
            ),
            Self::ImportUnwritten(error) => {
                write!(
                    formatter,
                    "the mapped records could not be written as an import: {error}"
                )
            }
            Self::Import(error) => write!(formatter, "the import refused the copy: {error}"),
            Self::Store(fault) => write!(formatter, "the target faulted: {fault}"),
            Self::UnreadAccount { owner, cause } => write!(
                formatter,
                "{owner}'s roadmaps as written could not be read back: {cause}"
            ),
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
            Self::ProjectedOtherwise { table, put, held } => write!(
                formatter,
                "{table} holds {held} rows after the copy put {put}"
            ),
            Self::UnreadAnswers { cause } => {
                write!(
                    formatter,
                    "the C++ get_tree answers cannot be read: {cause}"
                )
            }
            Self::NoAnswer { tree } => write!(
                formatter,
                "the C++ get_tree answers hold none of {tree}, which the copy holds alive"
            ),
            Self::UnaskedAnswer { tree } => write!(
                formatter,
                "the C++ get_tree answers hold {tree}, which the copy holds no alive roadmap of"
            ),
            Self::ServiceRefused { tree, cause } => {
                write!(
                    formatter,
                    "the service's get_tree of {tree} was refused: {cause}"
                )
            }
            Self::TreesDiffer { trees, differences } => write!(
                formatter,
                "the service's get_tree differs from the C++ answer in {differences} fields of {trees} trees"
            ),
            Self::Report(error) => write!(formatter, "the report could not be written: {error}"),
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

// Why a copy could not start: an argument or variable it is run with, or a registry it embeds.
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
