use std::future::{Future, ready};
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordKey, ScopeKey};
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{
    Binding, Committed, Elsewhere, Locked, Projection, RevisionsKept,
};

use crate::codec::RecordCodec;
use crate::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use crate::conversations::EndedConversations;
use crate::errors::{BindError, WireRefusals};
use crate::reached::ReachedScopes;
use crate::rules::RoadmapRules;

// Roadmap bound to its rails registry: the rules, commands and inverses over one codec.
pub struct RoadmapBinding {
    binding: Binding<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection,
    >,
}

impl RoadmapBinding {
    pub const REGISTRY: &'static [u8] =
        include_bytes!("../../../../../packages/api-contract/roadmap/sync/roadmap.registry.json");

    // A step note merges against the latest head it replaced, as sync-server.md §5 has every binding choose.
    pub const REVISIONS_KEPT: RevisionsKept = RevisionsKept::Latest(1);

    pub fn new() -> Result<Self, BindError> {
        let document = Json::parse(Self::REGISTRY).map_err(BindError::NotJson)?;
        let registry = Arc::new(Registry::load(&document).map_err(BindError::Registry)?);

        let codec = Arc::new(RecordCodec::new(&registry)?);
        let reached = Arc::new(ReachedScopes::new(Arc::clone(&codec)));
        let refusals = Arc::new(WireRefusals::new(&registry)?);

        let rules = RoadmapRules::new(
            Arc::clone(&codec),
            Arc::clone(&reached),
            EndedConversations::new(Arc::clone(&codec)),
            Arc::clone(&refusals),
        );
        let commands = RoadmapCommands::new(
            &registry,
            Arc::clone(&codec),
            Arc::clone(&reached),
            Arc::clone(&refusals),
        )?;
        let inverses = RoadmapInverses::new(
            &registry,
            Arc::clone(&codec),
            Arc::clone(&reached),
            refusals,
        )?;

        let binding = Binding::new(
            registry,
            rules,
            commands,
            inverses,
            RoadmapElsewhere,
            RoadmapProjection,
            Self::REVISIONS_KEPT,
        );
        Ok(Self { binding })
    }

    pub fn registry(&self) -> &Arc<Registry> {
        self.binding.registry()
    }

    pub fn into_binding(
        self,
    ) -> Binding<RoadmapRules, RoadmapCommands, RoadmapInverses, RoadmapElsewhere, RoadmapProjection>
    {
        self.binding
    }
}

// Roadmap holds no global id outside its scopes.
pub struct RoadmapElsewhere;

impl<T> Elsewhere<T> for RoadmapElsewhere {
    fn held<L: Locked<T>>(
        &self,
        _keys: &[RecordKey],
        _locked: &mut L,
    ) -> impl Future<Output = Result<Vec<RecordKey>, StoreFault>> + Send {
        ready(Ok(Vec::new()))
    }
}

// Roadmap's read models come with its own tables (roadmap-service.md §6.3); until then a commit projects nothing.
pub struct RoadmapProjection;

impl<T: Send> Projection<T> for RoadmapProjection {
    type Writes = ();

    fn project(&self, _committed: &Committed) -> Self::Writes {}

    fn write(
        &self,
        _writes: Self::Writes,
        _storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }

    fn scopes_purged(
        &self,
        _scopes: &[ScopeKey],
        _storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }

    fn account_erased(
        &self,
        _account: &AccountId,
        _storage: &mut T,
    ) -> impl Future<Output = Result<(), StoreFault>> + Send {
        ready(Ok(()))
    }
}
