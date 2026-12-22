use std::error::Error;
use std::fmt;

use domain::errors::{
    AccountError, CommandRefusal, FolderError, Refusal as DomainRefusal, RoadmapError,
};
use domain::ids::TreeId;
use sync_core::declarations::registry::Registry;
use sync_core::errors::JsonError;
use sync_core::errors::RegistryError;
use sync_core::json::Json;
use sync_server::errors::ProductCodeError;
use sync_server::errors::{AdapterReport, BindingError, FaultCause, RuleError, StoreFault};
use sync_server::ports::store::RowAddress;
use sync_server::refusal::{ProductCode, Refusal, RefusalCode};

// Why roadmap does not bind to a registry: the registry is not one roadmap reads, or names what it does not run.
#[derive(Debug)]
pub enum BindError {
    NotJson(JsonError),
    Registry(RegistryError),
    NoType(&'static str),
    NoField {
        type_name: &'static str,
        field: &'static str,
    },
    UndecodedType(Box<str>),
    UndecodedField {
        type_name: &'static str,
        field: Box<str>,
    },
    RefParent {
        type_name: &'static str,
        field: &'static str,
    },
    RefUndeclared {
        type_name: &'static str,
        field: &'static str,
    },
    RefKind {
        type_name: &'static str,
        field: &'static str,
        kind: &'static str,
    },
    RefTarget {
        type_name: &'static str,
        field: &'static str,
        expected: &'static str,
        named: &'static str,
    },
    NotParent {
        type_name: &'static str,
        field: &'static str,
    },
    Binding(BindingError),
    Code(ProductCodeError),
}

impl fmt::Display for BindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the registry is not JSON: {error}"),
            Self::Registry(error) => write!(formatter, "the registry does not load: {error}"),
            Self::NoType(type_name) => {
                write!(
                    formatter,
                    "the registry declares no type {type_name:?}, which roadmap reads"
                )
            }
            Self::NoField { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} declares no field {field:?}, which roadmap reads"
            ),
            Self::UndecodedType(type_name) => write!(
                formatter,
                "the registry declares a type {type_name:?}, which roadmap does not decode"
            ),
            Self::UndecodedField { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} declares a field {field:?}, which roadmap does not decode"
            ),
            Self::RefParent { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} field {field:?} is its type's parent, which the store finds children by, and roadmap reads records by it as a ref"
            ),
            Self::RefUndeclared { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} field {field:?} declares no ref, and roadmap reads records by it as one"
            ),
            Self::RefKind {
                type_name,
                field,
                kind,
            } => write!(
                formatter,
                "the registry's {type_name:?} field {field:?} is a {kind} field, which holds no id, and roadmap reads records through it by id"
            ),
            Self::RefTarget {
                type_name,
                field,
                expected,
                named,
            } => write!(
                formatter,
                "the registry's {type_name:?} field {field:?} names {named:?}, and roadmap reads it as naming {expected:?}"
            ),
            Self::NotParent { type_name, field } => write!(
                formatter,
                "the registry's {type_name:?} field {field:?} is not its type's parent, and roadmap reads its records as children under it"
            ),
            Self::Binding(error) => write!(formatter, "{error}"),
            Self::Code(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for BindError {}

impl From<BindingError> for BindError {
    fn from(error: BindingError) -> Self {
        Self::Binding(error)
    }
}

impl From<ProductCodeError> for BindError {
    fn from(error: ProductCodeError) -> Self {
        Self::Code(error)
    }
}

// A stored or written value the domain does not take: the row it sits in, the field, and the value.
#[derive(Debug)]
pub struct CodecError {
    row: RowAddress,
    field: &'static str,
    value: Option<Json>,
}

impl CodecError {
    pub fn new(row: RowAddress, field: &'static str, value: Option<&Json>) -> Self {
        Self {
            row,
            field,
            value: value.cloned(),
        }
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scope = self.row.scope().as_str();
        let id = self.row.key().id().canonical().as_str();
        match &self.value {
            Some(value) => write!(
                formatter,
                "{scope} {id}: {} holds {}, which roadmap does not read",
                self.field,
                value.kind()
            ),
            None => write!(
                formatter,
                "{scope} {id}: {} is unset, which roadmap needs",
                self.field
            ),
        }
    }
}

impl Error for CodecError {}

impl From<CodecError> for StoreFault {
    fn from(error: CodecError) -> Self {
        let report = AdapterReport::new("roadmap", &error.to_string());
        StoreFault::Fault(FaultCause::Adapter(report))
    }
}

impl From<CodecError> for RuleError {
    fn from(error: CodecError) -> Self {
        RuleError::Store(StoreFault::from(error))
    }
}

// The wire codes roadmap answers its refusals by, each declared by the registry, resolved when it binds.
pub struct WireRefusals {
    not_a_root: ProductCode,
    depth_limit: ProductCode,
    step_opens_a_tree: ProductCode,
    turn_final: ProductCode,
}

impl WireRefusals {
    pub fn new(registry: &Registry) -> Result<Self, BindError> {
        Ok(Self {
            not_a_root: ProductCode::new(registry, "not-a-root")?,
            depth_limit: ProductCode::new(registry, "depth-limit")?,
            step_opens_a_tree: ProductCode::new(registry, "step-opens-a-tree")?,
            turn_final: ProductCode::new(registry, "turn-final")?,
        })
    }

    // The protocol's reason alone: the domain's words stay on the server.
    pub fn refusal(&self, refusal: &DomainRefusal) -> Refusal {
        match refusal {
            DomainRefusal::NotARoot { .. } => {
                Refusal::new(RefusalCode::Product(self.not_a_root.clone()))
            }
            DomainRefusal::DepthLimit { .. } => {
                Refusal::new(RefusalCode::Product(self.depth_limit.clone()))
            }
            DomainRefusal::StepOpensATree { .. } => {
                Refusal::new(RefusalCode::Product(self.step_opens_a_tree.clone()))
            }
            DomainRefusal::TurnFinal { .. } => {
                Refusal::new(RefusalCode::Product(self.turn_final.clone()))
            }
            DomainRefusal::Forbidden { .. } => Refusal::new(RefusalCode::Forbidden),
        }
    }

    pub fn command_refusal(&self, refusal: &CommandRefusal) -> Refusal {
        match refusal {
            CommandRefusal::Rule(refusal) => self.refusal(refusal),
            CommandRefusal::UnknownStep { .. } | CommandRefusal::UnknownKind { .. } => {
                Refusal::new(RefusalCode::UnknownRecord)
            }
            CommandRefusal::TreeIdTaken { .. } => Refusal::new(RefusalCode::IdTaken),
            CommandRefusal::RootMismatch { .. }
            | CommandRefusal::UncreatedTree { .. }
            | CommandRefusal::SubtreeMisplaced { .. } => Refusal::new(RefusalCode::Invalid),
        }
    }
}

// Why an account was not read for its listings.
#[derive(Debug)]
pub enum StoredAccountError {
    Store(StoreFault),
    Codec(CodecError),
    Roadmap(RoadmapError),
    Account(AccountError),
    Folders(FolderError),
}

impl fmt::Display for StoredAccountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoredAccountError::Store(fault) => write!(formatter, "{fault}"),
            StoredAccountError::Codec(error) => write!(formatter, "{error}"),
            StoredAccountError::Roadmap(error) => write!(formatter, "a stored roadmap: {error}"),
            StoredAccountError::Account(error) => write!(formatter, "a stored account: {error}"),
            StoredAccountError::Folders(error) => write!(formatter, "stored folders: {error}"),
        }
    }
}

impl Error for StoredAccountError {}

impl From<StoreFault> for StoredAccountError {
    fn from(fault: StoreFault) -> Self {
        StoredAccountError::Store(fault)
    }
}

impl From<CodecError> for StoredAccountError {
    fn from(error: CodecError) -> Self {
        StoredAccountError::Codec(error)
    }
}

impl From<RoadmapError> for StoredAccountError {
    fn from(error: RoadmapError) -> Self {
        StoredAccountError::Roadmap(error)
    }
}

impl From<FolderError> for StoredAccountError {
    fn from(error: FolderError) -> Self {
        StoredAccountError::Folders(error)
    }
}

impl From<AccountError> for StoredAccountError {
    fn from(error: AccountError) -> Self {
        StoredAccountError::Account(error)
    }
}

impl From<StoredAccountError> for StoreFault {
    fn from(error: StoredAccountError) -> Self {
        match error {
            StoredAccountError::Store(fault) => fault,
            StoredAccountError::Codec(error) => StoreFault::from(error),
            StoredAccountError::Roadmap(_)
            | StoredAccountError::Account(_)
            | StoredAccountError::Folders(_) => {
                let report = AdapterReport::new("roadmap", &error.to_string());
                StoreFault::Fault(FaultCause::Adapter(report))
            }
        }
    }
}

// A refusal as a call's stored answer holds it: its wire code and the values it names.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredRefusal {
    code: Box<str>,
    detail: Option<Json>,
}

impl StoredRefusal {
    pub fn new(code: &str, detail: Option<&Json>) -> Self {
        Self {
            code: code.into(),
            detail: detail.cloned(),
        }
    }

    pub fn is(&self, code: &RefusalCode) -> bool {
        &*self.code == code.name()
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    // The tree id the refusal's detail names under `name`.
    pub fn tree(&self, name: &str) -> Option<TreeId> {
        let named = self.detail.as_ref()?.get(name)?.as_str()?;
        TreeId::new(named).ok()
    }
}

impl fmt::Display for StoredRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the engine refused a write of the call: {}",
            self.code
        )
    }
}

impl Error for StoredRefusal {}

// Why a built call wrote nothing more: its own refusal, or the library's about its request.
#[derive(Clone, Debug, PartialEq)]
pub enum CallRefusal<F> {
    Own(F),
    RequestConflict,
    RequestRunning,
    TooLarge,
}

impl<F: fmt::Display> fmt::Display for CallRefusal<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Own(refusal) => write!(formatter, "{refusal}"),
            Self::RequestConflict => formatter.write_str(
                "the request id was sent before with other arguments: send this call under a new one",
            ),
            Self::RequestRunning => formatter
                .write_str("the same request is still running: send it again in a moment"),
            Self::TooLarge => formatter.write_str(
                "an admit of the call outgrew what the engine admits: the call wrote what stands before it",
            ),
        }
    }
}

impl<F: fmt::Debug + fmt::Display> Error for CallRefusal<F> {}

// Why the founding command refused a roadmap its plan allowed: the id the call proposes was taken since the read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapRefusal {
    IdTaken,
}

// Why the planting command refused a subtree, by the code it answered: its step opens a tree, sits too deep, or is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtreeRefusal {
    StepOpensATree,
    DepthLimit,
    StepGone,
}

impl SubtreeRefusal {
    pub const STEP_OPENS_A_TREE: &str = "step-opens-a-tree";
    pub const DEPTH_LIMIT: &str = "depth-limit";
    pub const STEP_GONE: &str = "step-gone";

    // The code the refusal is counted under, the command's own where it answered one.
    pub fn code(self) -> &'static str {
        match self {
            SubtreeRefusal::StepOpensATree => SubtreeRefusal::STEP_OPENS_A_TREE,
            SubtreeRefusal::DepthLimit => SubtreeRefusal::DEPTH_LIMIT,
            SubtreeRefusal::StepGone => SubtreeRefusal::STEP_GONE,
        }
    }
}

impl fmt::Display for SubtreeRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubtreeRefusal::StepOpensATree => {
                formatter.write_str("the step opens a tree, so it takes no subtree")
            }
            SubtreeRefusal::DepthLimit => {
                formatter.write_str("a subtree under the step would sit past the depth limit")
            }
            SubtreeRefusal::StepGone => formatter.write_str("the holder holds no such step"),
        }
    }
}

impl Error for SubtreeRefusal {}
