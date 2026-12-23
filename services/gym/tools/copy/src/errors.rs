use std::error::Error;
use std::fmt;
use std::io;

use binding::errors::{BindError, CodecError};
use sync_core::digest::Digest;
use sync_core::id::{AccountId, ScopeKey};
use sync_core::limits::TOOL_FINDINGS;
use sync_core::seq::Seq;
use sync_postgres::errors::MigrateError;
use sync_postgres::import::errors::ImportError;
use sync_server::errors::StoreFault;

use crate::counts::TypeCounts;

// One thing found wrong, named by its scope or account, its type, its id and the rule it breaks, never by a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding(String);

impl Finding {
    pub fn new(place: &str, rule: &str) -> Finding {
        Finding(format!("{place}: {rule}"))
    }

    pub fn record(scope: &ScopeKey, type_name: &str, id: &str, rule: &str) -> Finding {
        Finding(format!("{} {type_name} {id}: {rule}", scope.as_str()))
    }

    // A link by its id or its workout's, never by the token that opens it.
    pub fn link(account: &AccountId, kind: &str, id: &str, rule: &str) -> Finding {
        Finding(format!(
            "account {} {kind} {id:?}: {rule}",
            account.as_str()
        ))
    }
}

impl From<&CodecError> for Finding {
    fn from(error: &CodecError) -> Self {
        Finding(error.to_string())
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

// Why a copy stopped, worded from ids, counts and rules, never a record's value.
#[derive(Debug)]
pub enum CopyError {
    TargetUnmigrated(MigrateError),
    TargetUsed,
    NoPulls(io::Error),
    UnreadPulls {
        line: usize,
        member: &'static str,
    },
    CutPull {
        scope: ScopeKey,
    },
    Source(sqlx::Error),
    UnreadHead {
        key: Box<str>,
        column: &'static str,
    },
    NotPulled {
        scope: ScopeKey,
    },
    NotHeld {
        scope: ScopeKey,
    },
    Unproven {
        scope: ScopeKey,
        told: Digest,
        summed: Digest,
    },
    Moved {
        scope: ScopeKey,
        pulled: (Seq, Digest),
        held: (Seq, Digest),
    },
    CountOther {
        scope: ScopeKey,
        type_name: Box<str>,
        held: TypeCounts,
        pulled: TypeCounts,
    },
    PulledOtherwise(Vec<Finding>),
    Unmapped(Vec<Finding>),
    ImportUnwritten(io::Error),
    Import(ImportError),
    Store(StoreFault),
    WrittenOtherwise(Vec<Finding>),
    Report {
        outcome: &'static str,
        cause: io::Error,
    },
}

impl fmt::Display for CopyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TargetUnmigrated(cause) => {
                write!(
                    formatter,
                    "the target could not be made the service's: {cause}"
                )
            }
            Self::TargetUsed => write!(
                formatter,
                "the target was opened as the service's before; a copy fills a new database"
            ),
            Self::NoPulls(cause) => write!(formatter, "the pulls cannot be read: {cause}"),
            Self::UnreadPulls { line, member } => write!(
                formatter,
                "line {line} of the pulls is no answer of the C++ server: its {member} cannot be read"
            ),
            Self::CutPull { scope } => write!(
                formatter,
                "the pull of {} ends before its last page",
                scope.as_str()
            ),
            Self::Source(cause) => write!(formatter, "the source cannot be read: {cause}"),
            Self::UnreadHead { key, column } => {
                write!(
                    formatter,
                    "the source's {key} holds a {column} the copy cannot read"
                )
            }
            Self::NotPulled { scope } => write!(
                formatter,
                "the source holds {}, which was not pulled",
                scope.as_str()
            ),
            Self::NotHeld { scope } => write!(
                formatter,
                "{} was pulled, and the source does not hold it",
                scope.as_str()
            ),
            Self::Unproven {
                scope,
                told,
                summed,
            } => write!(
                formatter,
                "{}'s rows as pulled come to digest {summed}, not the {told} the C++ server told with them",
                scope.as_str()
            ),
            Self::Moved {
                scope,
                pulled,
                held,
            } => write!(
                formatter,
                "{} was pulled at seq {} with digest {}, and the source holds it at seq {} with digest {}",
                scope.as_str(),
                pulled.0.get(),
                pulled.1,
                held.0.get(),
                held.1
            ),
            Self::CountOther {
                scope,
                type_name,
                held,
                pulled,
            } => write!(
                formatter,
                "the source holds {} {type_name} rows and {} spent ids of {}, where the pull brought {} and {}",
                held.alive(),
                held.spent(),
                scope.as_str(),
                pulled.alive(),
                pulled.spent()
            ),
            Self::PulledOtherwise(findings) => {
                write!(
                    formatter,
                    "the pulls differ from the C++ server's tables in {} records",
                    findings.len()
                )?;
                Self::list(findings, formatter)
            }
            Self::Unmapped(findings) => {
                write!(
                    formatter,
                    "the service does not take {} records",
                    findings.len()
                )?;
                Self::list(findings, formatter)
            }
            Self::ImportUnwritten(cause) => {
                write!(
                    formatter,
                    "the records cannot be written as an import: {cause}"
                )
            }
            Self::Import(cause) => write!(formatter, "the import refused the copy: {cause}"),
            Self::Store(fault) => write!(formatter, "the target faulted: {fault}"),
            Self::WrittenOtherwise(findings) => {
                write!(
                    formatter,
                    "what was written differs from the source in {} places",
                    findings.len()
                )?;
                Self::list(findings, formatter)
            }
            Self::Report { outcome, cause } => write!(
                formatter,
                "the copy {outcome}, but its report could not be written: {cause}"
            ),
        }
    }
}

impl CopyError {
    // The code a report names it by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetUnmigrated(_) => "target-unmigrated",
            Self::TargetUsed => "target-used",
            Self::NoPulls(_) | Self::UnreadPulls { .. } | Self::CutPull { .. } => "unread-pulls",
            Self::Source(_) | Self::UnreadHead { .. } => "unread-source",
            Self::NotPulled { .. } => "not-pulled",
            Self::NotHeld { .. } => "not-held",
            Self::Unproven { .. } => "unproven",
            Self::Moved { .. } => "moved",
            Self::CountOther { .. } => "count-other",
            Self::PulledOtherwise(_) => "pulled-otherwise",
            Self::Unmapped(_) => "unmapped",
            Self::ImportUnwritten(_) => "import-unwritten",
            Self::Import(_) => "import-refused",
            Self::Store(_) => "store-fault",
            Self::WrittenOtherwise(_) => "written-otherwise",
            Self::Report { .. } => "report-unwritten",
        }
    }

    // The first findings, a line each.
    pub fn list(findings: &[Finding], formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for finding in findings.iter().take(TOOL_FINDINGS) {
            write!(formatter, "\n{finding}")?;
        }
        Ok(())
    }
}

impl Error for CopyError {}

impl From<sqlx::Error> for CopyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Source(error)
    }
}

impl From<MigrateError> for CopyError {
    fn from(error: MigrateError) -> Self {
        Self::TargetUnmigrated(error)
    }
}

impl From<ImportError> for CopyError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

impl From<StoreFault> for CopyError {
    fn from(fault: StoreFault) -> Self {
        Self::Store(fault)
    }
}

// Why a copy could not start: how it was called, the clock, or the registry it is built with.
#[derive(Debug)]
pub enum StartError {
    Usage,
    NoVariable(&'static str),
    UnreadUrl(&'static str),
    Clock,
    Registry(BindError),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => write!(
                formatter,
                "usage: gym-copy < <pulls> > <report>, with SOURCE_DATABASE_URL and DATABASE_URL set"
            ),
            Self::NoVariable(variable) => write!(formatter, "{variable} is not set"),
            Self::UnreadUrl(variable) => write!(formatter, "{variable} is no PostgreSQL URL"),
            Self::Clock => write!(formatter, "the system clock stands before 1970"),
            Self::Registry(cause) => {
                write!(formatter, "gym's registry cannot be loaded: {cause}")
            }
        }
    }
}

impl Error for StartError {}
