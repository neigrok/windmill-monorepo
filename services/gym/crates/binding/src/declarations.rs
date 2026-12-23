use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::fields::FieldDecl;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ProductName, RecordId, RecordKey, ScopeKey, ScopePlace, TypeId};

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

impl GymType {
    pub const ALL: [GymType; 13] = [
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

    pub fn name(self) -> &'static str {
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

    // Every field of the type, each resolved when the declarations are.
    pub fn fields(self) -> &'static [&'static str] {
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
    registry: Arc<Registry>,
    types: BTreeMap<GymType, Arc<TypeDecl>>,
    by_id: BTreeMap<TypeId, GymType>,
    product: ProductName,
}

impl Declarations {
    pub fn new(registry: Arc<Registry>) -> Result<Self, BindError> {
        for decl in registry.types() {
            let named = GymType::ALL.into_iter().find(|known| known.name() == decl.name());
            let Some(gym_type) = named else {
                return Err(BindError::UndecodedType(decl.name().into()));
            };
            for field in decl.fields() {
                if !gym_type.fields().contains(&field.name()) {
                    return Err(BindError::UndecodedField {
                        type_name: gym_type.name(),
                        field: field.name().into(),
                    });
                }
            }
        }

        let mut types = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        for gym_type in GymType::ALL {
            let type_name = gym_type.name();
            let decl = registry.type_decl(type_name).ok_or(BindError::NoType(type_name))?;
            for &field in gym_type.fields() {
                if decl.field(field).is_none() {
                    return Err(BindError::NoField { type_name, field });
                }
            }
            by_id.insert(decl.id(), gym_type);
            types.insert(gym_type, Arc::clone(decl));
        }

        let Ok(product) = ProductName::new("gym") else {
            unreachable!("gym is a product name");
        };
        let declarations = Self {
            registry,
            types,
            by_id,
            product,
        };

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
        &self.registry
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.registry.fingerprint()
    }

    pub fn type_decl(&self, gym_type: GymType) -> &Arc<TypeDecl> {
        let Some(decl) = self.types.get(&gym_type) else {
            unreachable!("every type was resolved with the declarations");
        };
        decl
    }

    pub fn field(&self, gym_type: GymType, name: &'static str) -> &FieldDecl {
        let Some(field) = self.type_decl(gym_type).field(name) else {
            unreachable!("every field gym names was resolved with the declarations");
        };
        field
    }

    pub fn gym_type(&self, type_decl: &TypeDecl) -> GymType {
        let Some(gym_type) = self.by_id.get(&type_decl.id()) else {
            unreachable!("the engine holds the types of the registry gym was bound with");
        };
        *gym_type
    }

    pub fn key(&self, gym_type: GymType, id: &str) -> RecordKey {
        RecordKey::new(self.type_decl(gym_type).id(), RecordId::named(id))
    }

    // The one scope an account's gym records live in.
    pub fn account_scope(&self, account: &AccountId) -> ScopeKey {
        ScopeKey::named(&ScopePlace::Product {
            account: account.clone(),
            product: self.product.clone(),
        })
    }
}
