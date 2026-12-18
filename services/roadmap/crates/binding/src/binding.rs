use std::future::{Future, ready};
use std::sync::Arc;

use domain::batch::Batch;
use domain::commit::Commit;
use domain::errors::BatchError;
use domain::ids::{AccountId as DomainAccount, GestureId as DomainGesture, TreeId, TreeSeq};
use domain::records::Touched;
use domain::repositories::{ActivityRepository, BatchWriter, ForkRepository};
use domain::time::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::id::{AccountId, RecordKey, ScopeKey, ScopePlace};
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{
    Binding, Committed, Elsewhere, Locked, Projection, RevisionsKept,
};

use crate::codec::{RecordCodec, RoadmapType};
use crate::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use crate::conversations::EndedConversations;
use crate::errors::{BindError, CodecError, WireRefusals};
use crate::reached::ReachedScopes;
use crate::rules::RoadmapRules;

// Roadmap bound to its rails registry: the rules, commands and inverses over one codec, and the projection of its
// read models once the tables they write are given.
pub struct RoadmapBinding {
    registry: Arc<Registry>,
    codec: Arc<RecordCodec>,
    rules: RoadmapRules,
    commands: RoadmapCommands,
    inverses: RoadmapInverses,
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

        Ok(Self {
            registry,
            codec,
            rules,
            commands,
            inverses,
        })
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    pub fn codec(&self) -> &Arc<RecordCodec> {
        &self.codec
    }

    pub fn into_binding<A, F, W>(
        self,
        activity: A,
        forks: F,
        writer: W,
    ) -> Binding<
        RoadmapRules,
        RoadmapCommands,
        RoadmapInverses,
        RoadmapElsewhere,
        RoadmapProjection<A, F, W>,
    > {
        let projection = RoadmapProjection::new(Arc::clone(&self.codec), activity, forks, writer);

        Binding::new(
            self.registry,
            self.rules,
            self.commands,
            self.inverses,
            RoadmapElsewhere,
            projection,
            Self::REVISIONS_KEPT,
        )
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

// Roadmap's read models: a commit decoded into the domain's `Commit`, whose writes of
// activity, forks and stale marks go into the admitting transaction through the tables given.
pub struct RoadmapProjection<A, F, W> {
    codec: Arc<RecordCodec>,
    activity: A,
    forks: F,
    writer: W,
}

impl<A, F, W> RoadmapProjection<A, F, W> {
    pub fn new(codec: Arc<RecordCodec>, activity: A, forks: F, writer: W) -> Self {
        Self {
            codec,
            activity,
            forks,
            writer,
        }
    }

    // The records the commit changed, as the domain reads them: the tree records of the caller's product scope,
    // each roadmap's meta, steps, kinds and edges, and the trees of the overlays it wrote.
    pub fn commit(&self, committed: &Committed) -> Result<Commit, CodecError> {
        let actor = DomainAccount::new(committed.caller().as_str());
        let gesture = committed.gesture().map(|gesture| DomainGesture::new(gesture.as_str()));
        let at = EpochMillis::new(committed.server_now().get());
        let mut commit = Commit::new(actor, gesture, at);

        for change in committed.changes() {
            let after = change.after();
            let before = change.before();
            let roadmap_type = self.codec.roadmap_type(after.type_decl());
            let address = self.codec.address(change.scope(), roadmap_type, after.id());

            match change.scope().place() {
                ScopePlace::Product { .. } => match roadmap_type {
                    RoadmapType::Tree => {
                        let before = before.map(|row| self.codec.tree(&address, row.record()));
                        let after = self.codec.tree(&address, after.record())?;
                        commit.add_tree(Touched::new(before.transpose()?, Some(after)));
                    }
                    RoadmapType::Folder
                    | RoadmapType::Meta
                    | RoadmapType::Node
                    | RoadmapType::Edge
                    | RoadmapType::Kind
                    | RoadmapType::Progress
                    | RoadmapType::Pointer
                    | RoadmapType::Subtask
                    | RoadmapType::StepLink
                    | RoadmapType::StepNote
                    | RoadmapType::CoachThread
                    | RoadmapType::CoachMessage
                    | RoadmapType::CoachProposal
                    | RoadmapType::CoachWriteFate => {}
                },
                ScopePlace::Tree(tree) => {
                    let tree = self.codec.domain_tree(&tree);
                    let roadmap = commit.roadmap(tree, TreeSeq::new(after.seq().get()));
                    match roadmap_type {
                        RoadmapType::Meta => {
                            let before = before.map(|row| self.codec.meta(&address, row.record()));
                            let after = self.codec.meta(&address, after.record())?;
                            roadmap.add_meta(Touched::new(before.transpose()?, Some(after)));
                        }
                        RoadmapType::Node => {
                            let before = before.map(|row| self.codec.step(&address, row.record()));
                            let after = self.codec.step(&address, after.record())?;
                            roadmap.add_step(Touched::new(before.transpose()?, Some(after)));
                        }
                        RoadmapType::Kind => {
                            let before = before.map(|row| self.codec.kind(&address, row.record()));
                            let after = self.codec.kind(&address, after.record())?;
                            roadmap.add_kind(Touched::new(before.transpose()?, Some(after)));
                        }
                        RoadmapType::Edge => {
                            let before = before.map(|row| self.codec.edge(&address, row.record()));
                            let after = self.codec.edge(&address, after.record())?;
                            roadmap.add_edge(Touched::new(before.transpose()?, Some(after)));
                        }
                        RoadmapType::Tree
                        | RoadmapType::Folder
                        | RoadmapType::Progress
                        | RoadmapType::Pointer
                        | RoadmapType::Subtask
                        | RoadmapType::StepLink
                        | RoadmapType::StepNote
                        | RoadmapType::CoachThread
                        | RoadmapType::CoachMessage
                        | RoadmapType::CoachProposal
                        | RoadmapType::CoachWriteFate => {}
                    }
                }
                ScopePlace::Overlay { tree, .. } => {
                    commit.add_overlay(self.codec.domain_tree(&tree))
                }
            }
        }

        Ok(commit)
    }
}

impl<T, A, F, W> Projection<T> for RoadmapProjection<A, F, W>
where
    T: Send,
    A: ActivityRepository<T, Fault = StoreFault>,
    F: ForkRepository<T, Fault = StoreFault>,
    W: BatchWriter<T, Fault = StoreFault>,
{
    type Writes = Result<Commit, CodecError>;

    fn project(&self, committed: &Committed) -> Self::Writes {
        self.commit(committed)
    }

    async fn write(&self, writes: Self::Writes, storage: &mut T) -> Result<(), StoreFault> {
        let commit = writes?;

        let stored_activity = match commit.gesture() {
            Some(gesture) => {
                let trees = commit.roadmap_trees();
                self.activity.find_by_gesture(storage, gesture, &trees).await?
            }
            None => Vec::new(),
        };
        let stored_forks = self.forks.find(storage, &commit.went()).await?;

        let batch = commit.batch(stored_activity, stored_forks);

        match self.writer.apply(storage, &batch).await {
            Ok(()) => Ok(()),
            Err(BatchError::Fault(fault)) => Err(fault),
            Err(BatchError::Conflict(conflict)) => {
                unreachable!(
                    "a commit's batch saves no refresh, so no version refuses it: {conflict}"
                )
            }
        }
    }

    async fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> Result<(), StoreFault> {
        let trees: Vec<TreeId> = scopes
            .iter()
            .filter_map(|scope| match scope.place() {
                ScopePlace::Tree(tree) => Some(self.codec.domain_tree(&tree)),
                ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => None,
            })
            .collect();
        if trees.is_empty() {
            return Ok(());
        }

        let mut batch = Batch::new();
        batch.purge(&trees);

        match self.writer.apply(storage, &batch).await {
            Ok(()) => Ok(()),
            Err(BatchError::Fault(fault)) => Err(fault),
            Err(BatchError::Conflict(conflict)) => {
                unreachable!("a purge saves no refresh, so no version refuses it: {conflict}")
            }
        }
    }

    async fn account_erased(&self, account: &AccountId, storage: &mut T) -> Result<(), StoreFault> {
        let mut batch = Batch::new();
        batch.erase(DomainAccount::new(account.as_str()));

        match self.writer.apply(storage, &batch).await {
            Ok(()) => Ok(()),
            Err(BatchError::Fault(fault)) => Err(fault),
            Err(BatchError::Conflict(conflict)) => {
                unreachable!("an erasure saves no refresh, so no version refuses it: {conflict}")
            }
        }
    }
}
