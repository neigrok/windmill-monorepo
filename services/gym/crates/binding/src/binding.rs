use std::collections::BTreeSet;
use std::sync::Arc;

use domain::ids::MovementId;
use domain::movement::Seeds;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, RecordKey};
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::clock::Entropy;
use sync_server::ports::inverse::NoInverses;
use sync_server::ports::product::{
    Binding, Elsewhere, HiddenOwners, Locked, ResolvedPart, RevisionsKept,
};

use crate::commands::dispatch::GymCommands;
use crate::declarations::{Declarations, GymType};
use crate::desk::GymDesk;
use crate::door::held_account::DoorDesk;
use crate::door::read_account::ReadDesk;
use crate::errors::{BindError, WireRefusals};
use crate::projection::GymProjection;
use crate::rules::GymRules;
use crate::seeds::SeedList;

// Gym's tables, each behind its port: the log's workouts and sets, the receipts, and the links to the log.
pub struct GymTables<W, S, C, G> {
    workouts: Arc<W>,
    sets: Arc<S>,
    receipts: Arc<C>,
    log_shares: Arc<G>,
}

impl<W, S, C, G> GymTables<W, S, C, G> {
    pub fn new(workouts: W, sets: S, receipts: C, log_shares: G) -> Self {
        Self {
            workouts: Arc::new(workouts),
            sets: Arc::new(sets),
            receipts: Arc::new(receipts),
            log_shares: Arc::new(log_shares),
        }
    }
}

// What the engine serves gym by, over the tables it was given.
pub type BoundGym<W, S, C, G> =
    Binding<GymRules, GymCommands<W, C>, NoInverses, GymElsewhere, GymProjection<W, S, C, G>>;

// Gym bound to its registry: the rules, the commands and the read models over one set of declarations.
pub struct GymBinding {
    registry: Arc<Registry>,
    declarations: Arc<Declarations>,
    seeds: Arc<Seeds>,
}

impl GymBinding {
    pub const REGISTRY: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/gym/sync/gym.registry.json");

    // Gym registers no text whose earlier revisions a person could want back.
    pub const REVISIONS_KEPT: RevisionsKept = RevisionsKept::Latest(1);

    pub fn new() -> Result<Self, BindError> {
        let seeds = SeedList::new()?.seeds()?;
        Self::with_seeds(seeds)
    }

    pub fn with_seeds(seeds: Seeds) -> Result<Self, BindError> {
        let document = Json::parse(Self::REGISTRY).map_err(BindError::NotJson)?;
        let registry = Arc::new(Registry::load(&document).map_err(BindError::Registry)?);
        let declarations = Arc::new(Declarations::new(Arc::clone(&registry))?);

        Ok(Self {
            registry,
            declarations,
            seeds: Arc::new(seeds),
        })
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    pub fn declarations(&self) -> &Arc<Declarations> {
        &self.declarations
    }

    // The desk a command is decided at.
    pub fn desk<W, S, C, G>(
        &self,
        tables: &GymTables<W, S, C, G>,
    ) -> Result<GymDesk<W, C>, BindError> {
        Ok(GymDesk::new(
            Arc::clone(&self.declarations),
            Arc::new(WireRefusals::new(&self.registry)?),
            Arc::clone(&self.seeds),
            Arc::clone(&tables.workouts),
            Arc::clone(&tables.receipts),
        ))
    }

    // The desk a door's write is decided at: a workout's link is its own table's, which goes with the workout.
    pub fn door_desk<W, S, C, K, G>(
        &self,
        tables: &GymTables<W, S, C, G>,
        shares: K,
        entropy: Arc<dyn Entropy>,
    ) -> Result<DoorDesk<W, S, C, K, G>, BindError> {
        Ok(DoorDesk::new(
            self.desk(tables)?,
            Arc::clone(&tables.sets),
            shares,
            Arc::clone(&tables.log_shares),
            entropy,
        ))
    }

    // The desk a door's reads are made at, over the same tables.
    pub fn read_desk<W, S, C, G>(&self, tables: &GymTables<W, S, C, G>) -> ReadDesk<W, S> {
        ReadDesk::new(
            Arc::clone(&self.declarations),
            Arc::clone(&self.seeds),
            Arc::clone(&tables.workouts),
            Arc::clone(&tables.sets),
        )
    }

    pub fn into_binding<W, S, C, G>(
        self,
        tables: GymTables<W, S, C, G>,
    ) -> Result<BoundGym<W, S, C, G>, BindError> {
        let refusals = Arc::new(WireRefusals::new(&self.registry)?);
        let rules = GymRules::new(
            Arc::clone(&self.declarations),
            refusals,
            Arc::clone(&self.seeds),
        );
        let commands = GymCommands::new(self.desk(&tables)?)?;
        let inverses = NoInverses::new(&self.registry)?;
        let elsewhere = GymElsewhere::new(Arc::clone(&self.declarations), self.seeds);
        let projection = GymProjection::new(
            self.declarations,
            tables.workouts,
            tables.sets,
            tables.receipts,
            tables.log_shares,
        );

        let binding = Binding::new(
            self.registry,
            rules,
            commands,
            inverses,
            elsewhere,
            projection,
            Self::REVISIONS_KEPT,
        )?;
        Ok(binding)
    }
}

// A seed movement's id is taken in every account, though no scope holds it.
pub struct GymElsewhere {
    declarations: Arc<Declarations>,
    seeds: Arc<Seeds>,
}

impl GymElsewhere {
    pub fn new(declarations: Arc<Declarations>, seeds: Arc<Seeds>) -> Self {
        Self {
            declarations,
            seeds,
        }
    }

    pub fn is_seed(&self, key: &RecordKey) -> bool {
        if key.type_id() != self.declarations.type_decl(GymType::Movement).id() {
            return false;
        }

        let id = key.id().to_json();
        let movement = id.as_str().and_then(|id| MovementId::new(id).ok());
        movement.is_some_and(|movement| self.seeds.find(&movement).is_some())
    }
}

impl ResolvedPart for GymElsewhere {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.declarations.registry_fingerprint())
    }
}

impl<T: Send> Elsewhere<T> for GymElsewhere {
    async fn held<L: Locked<T>>(
        &self,
        keys: &[RecordKey],
        _locked: &mut L,
    ) -> Result<Vec<RecordKey>, StoreFault> {
        Ok(keys.iter().filter(|key| self.is_seed(key)).cloned().collect())
    }

    async fn find_hidden_owners(
        &self,
        _account: &AccountId,
        _owners: &BTreeSet<AccountId>,
        _storage: &mut T,
    ) -> Result<HiddenOwners, StoreFault> {
        Ok(HiddenOwners::default())
    }
}
