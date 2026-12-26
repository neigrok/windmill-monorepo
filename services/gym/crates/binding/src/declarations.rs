use std::sync::Arc;

use product_gym::PRODUCT;
use product_gym::ids::AccountId as DomainAccount;
use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordId, RecordKey, ScopeKey};
use sync_server::errors::StoreFault;
use sync_server::ports::product::{ProductType, TypeTable};

use crate::errors::BindError;

// The registry's types, as gym names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GymType {
    Routine,
    RoutineCreation,
    Movement,
    MovementOverride,
    Workout,
    Set,
    Note,
    WeighIn,
    Preferences,
    RoutineProposal,
    WorkoutProposal,
    Thread,
    Message,
}

impl ProductType for GymType {
    const ALL: &'static [GymType] = &[
        GymType::Routine,
        GymType::RoutineCreation,
        GymType::Movement,
        GymType::MovementOverride,
        GymType::Workout,
        GymType::Set,
        GymType::Note,
        GymType::WeighIn,
        GymType::Preferences,
        GymType::RoutineProposal,
        GymType::WorkoutProposal,
        GymType::Thread,
        GymType::Message,
    ];

    fn name(self) -> &'static str {
        match self {
            GymType::Routine => "routine",
            GymType::RoutineCreation => "routineCreation",
            GymType::Movement => "exercise",
            GymType::MovementOverride => "exerciseName",
            GymType::Workout => "session",
            GymType::Set => "set",
            GymType::Note => "note",
            GymType::WeighIn => "weighin",
            GymType::Preferences => "prefs",
            GymType::RoutineProposal => "proposal",
            GymType::WorkoutProposal => "workoutProposal",
            GymType::Thread => "thread",
            GymType::Message => "message",
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            GymType::Routine => &[
                "name",
                "position",
                "entries",
                "createdDoor",
                "revision",
                "createdEntries",
            ],
            GymType::RoutineCreation => &["snapshot"],
            GymType::Movement => &["name", "pattern", "equipment", "stepKg", "aliases"],
            GymType::MovementOverride => &["name", "equipment", "loadCount", "aliases"],
            GymType::Workout => &[
                "routineId",
                "historyRoutineId",
                "plan",
                "planRevision",
                "routineRevision",
                "startedAt",
                "finishedAt",
                "closedBy",
                "displayName",
            ],
            GymType::Set => &[
                "sessionId",
                "exerciseId",
                "setNumber",
                "weightKg",
                "reps",
                "note",
                "completedAt",
            ],
            GymType::Note => &["title", "body", "ord", "updatedAt"],
            GymType::WeighIn => &["kg", "recordedAt"],
            GymType::Preferences => &[
                "units",
                "restSeconds",
                "restSound",
                "confirmHaptic",
                "confirmSound",
            ],
            GymType::RoutineProposal => &[
                "routineId",
                "baseRevision",
                "baseName",
                "changeCount",
                "intent",
                "proposedName",
                "summary",
                "changes",
                "door",
                "connection",
                "agent",
                "threadId",
                "state",
                "supersededBy",
                "settledAt",
            ],
            GymType::WorkoutProposal => &[
                "sessionId",
                "baseRevision",
                "changeCount",
                "summary",
                "changes",
                "door",
                "connection",
                "agent",
                "threadId",
                "state",
                "supersededBy",
                "settledAt",
            ],
            GymType::Thread => &["title"],
            GymType::Message => &[
                "threadId",
                "role",
                "replica",
                "text",
                "state",
                "truncated",
                "receipt",
                "calls",
                "pictures",
                "at",
            ],
        }
    }
}

// How the store finds the records a link names: by a ref through its index, or as children under their parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRead {
    ByRef,
    Children,
}

impl LinkRead {
    pub fn words(self) -> &'static str {
        match self {
            LinkRead::ByRef => "a ref off the parent, naming",
            LinkRead::Children => "the parent, naming",
        }
    }
}

// The links gym finds records by, each one the store holds an index for, so no write walks the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GymLink {
    SetWorkout,
    MessageThread,
    WorkoutRoutine,
    RoutineProposalRoutine,
    RoutineProposalThread,
    WorkoutProposalWorkout,
    WorkoutProposalThread,
}

impl GymLink {
    pub const ALL: [GymLink; 7] = [
        GymLink::SetWorkout,
        GymLink::MessageThread,
        GymLink::WorkoutRoutine,
        GymLink::RoutineProposalRoutine,
        GymLink::RoutineProposalThread,
        GymLink::WorkoutProposalWorkout,
        GymLink::WorkoutProposalThread,
    ];

    pub fn gym_type(self) -> GymType {
        match self {
            GymLink::SetWorkout => GymType::Set,
            GymLink::MessageThread => GymType::Message,
            GymLink::WorkoutRoutine => GymType::Workout,
            GymLink::RoutineProposalRoutine | GymLink::RoutineProposalThread => {
                GymType::RoutineProposal
            }
            GymLink::WorkoutProposalWorkout | GymLink::WorkoutProposalThread => {
                GymType::WorkoutProposal
            }
        }
    }

    pub fn field(self) -> &'static str {
        match self {
            GymLink::SetWorkout | GymLink::WorkoutProposalWorkout => "sessionId",
            GymLink::WorkoutRoutine | GymLink::RoutineProposalRoutine => "routineId",
            GymLink::MessageThread
            | GymLink::RoutineProposalThread
            | GymLink::WorkoutProposalThread => "threadId",
        }
    }

    pub fn target(self) -> GymType {
        match self {
            GymLink::SetWorkout | GymLink::WorkoutProposalWorkout => GymType::Workout,
            GymLink::WorkoutRoutine | GymLink::RoutineProposalRoutine => GymType::Routine,
            GymLink::MessageThread
            | GymLink::RoutineProposalThread
            | GymLink::WorkoutProposalThread => GymType::Thread,
        }
    }

    pub fn read(self) -> LinkRead {
        match self {
            GymLink::SetWorkout | GymLink::MessageThread => LinkRead::Children,
            GymLink::WorkoutRoutine
            | GymLink::RoutineProposalRoutine
            | GymLink::RoutineProposalThread
            | GymLink::WorkoutProposalWorkout
            | GymLink::WorkoutProposalThread => LinkRead::ByRef,
        }
    }
}

// The registry's declarations by gym's own names, every one resolved once: an unknown name on either side does not bind.
pub struct Declarations {
    types: TypeTable<GymType>,
}

impl Declarations {
    pub fn new(registry: Arc<Registry>) -> Result<Self, BindError> {
        let types = TypeTable::new(PRODUCT, registry)?;
        let declarations = Self { types };

        for link in GymLink::ALL {
            let field = declarations.field(link.gym_type(), link.field());
            let is_parent = link.read() == LinkRead::Children;
            let target = declarations.type_decl(link.target()).id();
            if field.parent() != is_parent || field.target() != Some(target) {
                return Err(BindError::Link(link));
            }
        }

        Ok(declarations)
    }

    // The registry every declaration was resolved under.
    pub fn registry(&self) -> &Registry {
        self.types.registry()
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry().fingerprint()
    }

    pub fn type_decl(&self, gym_type: GymType) -> &Arc<TypeDecl> {
        self.types.type_decl(gym_type)
    }

    pub fn field(&self, gym_type: GymType, name: &'static str) -> &FieldDecl {
        self.types.field(gym_type, name)
    }

    pub fn gym_type(&self, type_decl: &TypeDecl) -> GymType {
        self.types.product_type(type_decl.id())
    }

    pub fn key(&self, gym_type: GymType, id: &str) -> RecordKey {
        RecordKey::new(self.type_decl(gym_type).id(), RecordId::named(id))
    }

    // The account the engine knows by the id a credential carries.
    pub fn engine_account(account: &DomainAccount) -> Result<AccountId, StoreFault> {
        AccountId::new(account.as_str()).map_err(|error| StoreFault::adapter(PRODUCT, &error))
    }

    // The one scope an account's gym records live in.
    pub fn account_scope(&self, account: &AccountId) -> ScopeKey {
        self.types.account_scope(account)
    }
}
