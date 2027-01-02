use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use product_roadmap::batch::Batch;
use product_roadmap::commit::{Commit, TouchedRoadmap};
use product_roadmap::ids::{
    AccountId as DomainAccount, GestureId as DomainGesture, TreeId, TreeSeq,
};
use product_roadmap::records::Touched;
use product_roadmap::repositories::{ActivityRepository, BatchWriter, ForkRepository};
use product_roadmap::time::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{AccountId, ScopeKey, ScopePlace};
use sync_core::json::Json;
use sync_server::errors::StoreFault;
use sync_server::ports::product::{
    Binding, Change, Committed, NothingElsewhere, Projection, ResolvedPart, RevisionsKept,
};

use crate::codec::{RecordCodec, RoadmapType};
use crate::commands::dispatch::{RoadmapCommands, RoadmapInverses};
use crate::conversations::EndedConversations;
use crate::errors::{BindError, CodecError, WireRefusals};
use crate::reached::ReachedScopes;
use crate::rules::RoadmapRules;

// Roadmap bound to its rails registry: the rules, commands and inverses over one codec.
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

    // A step note merges against the latest head it replaced, a choice the library leaves to each binding.
    pub const REVISIONS_KEPT: RevisionsKept = RevisionsKept::Latest(1);

    pub fn new() -> Result<Self, BindError> {
        let document = Json::parse(Self::REGISTRY).map_err(BindError::NotJson)?;
        let registry = Arc::new(Registry::load(&document).map_err(BindError::Registry)?);

        let codec = Arc::new(RecordCodec::new(Arc::clone(&registry))?);
        let reached = Arc::new(ReachedScopes::new(Arc::clone(&codec)));
        let refusals = Arc::new(WireRefusals::new(&registry)?);

        let rules = RoadmapRules::new(
            Arc::clone(&codec),
            Arc::clone(&reached),
            EndedConversations::new(Arc::clone(&codec)),
            Arc::clone(&refusals),
        );
        let commands = RoadmapCommands::new(
            Arc::clone(&codec),
            Arc::clone(&reached),
            Arc::clone(&refusals),
        )?;
        let inverses = RoadmapInverses::new(Arc::clone(&codec), Arc::clone(&reached), refusals)?;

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

    // A projection resolved under another registry than the rails' is refused, naming it and both registries.
    pub fn into_binding<P: ResolvedPart>(
        self,
        projection: P,
    ) -> Result<
        Binding<RoadmapRules, RoadmapCommands, RoadmapInverses, NothingElsewhere, P>,
        BindError,
    > {
        let binding = Binding::new(
            self.registry,
            self.rules,
            self.commands,
            self.inverses,
            NothingElsewhere,
            projection,
            Self::REVISIONS_KEPT,
        )?;
        Ok(binding)
    }
}

// Roadmap's read models, written in the admitting transaction through the tables given.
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

    // The records the commit changed as the domain reads them, each tree scope at the latest seq it was written at.
    pub fn commit(&self, committed: &Committed) -> Result<Commit, CodecError> {
        let mut trees = Vec::new();
        let mut tree_scopes: BTreeMap<TreeId, Vec<&Change>> = BTreeMap::new();
        let mut overlays = BTreeSet::new();
        for change in committed.changes() {
            match change.scope().place() {
                ScopePlace::Product { .. } => {
                    let after = change.after();
                    let roadmap_type = self.codec.roadmap_type(after.type_decl());
                    match roadmap_type {
                        RoadmapType::Tree => {
                            let address =
                                self.codec.address(change.scope(), roadmap_type, after.id());
                            let before =
                                change.before().map(|row| self.codec.tree(&address, row.record()));
                            let after = self.codec.tree(&address, after.record())?;
                            trees.push(Touched::new(before.transpose()?, Some(after)));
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
                    }
                }
                ScopePlace::Tree(tree) => {
                    let tree = self.codec.domain_tree(&tree);
                    tree_scopes.entry(tree).or_default().push(change);
                }
                ScopePlace::Overlay { tree, .. } => {
                    overlays.insert(self.codec.domain_tree(&tree));
                }
            }
        }

        let mut roadmaps = Vec::new();
        for (tree, changes) in tree_scopes {
            let seq =
                changes.iter().map(|change| change.after().seq().get()).max().unwrap_or_default();
            let mut meta = None;
            let mut steps = Vec::new();
            let mut kinds = Vec::new();
            let mut edges = Vec::new();
            for change in changes {
                let after = change.after();
                let before = change.before();
                let roadmap_type = self.codec.roadmap_type(after.type_decl());
                let address = self.codec.address(change.scope(), roadmap_type, after.id());
                match roadmap_type {
                    RoadmapType::Meta => {
                        let before = before.map(|row| self.codec.meta(&address, row.record()));
                        let after = self.codec.meta(&address, after.record())?;
                        meta = Some(Touched::new(before.transpose()?, Some(after)));
                    }
                    RoadmapType::Node => {
                        let before = before.map(|row| self.codec.step(&address, row.record()));
                        let after = self.codec.step(&address, after.record())?;
                        steps.push(Touched::new(before.transpose()?, Some(after)));
                    }
                    RoadmapType::Kind => {
                        let before = before.map(|row| self.codec.kind(&address, row.record()));
                        let after = self.codec.kind(&address, after.record())?;
                        kinds.push(Touched::new(before.transpose()?, Some(after)));
                    }
                    RoadmapType::Edge => {
                        let before = before.map(|row| self.codec.edge(&address, row.record()));
                        let after = self.codec.edge(&address, after.record())?;
                        edges.push(Touched::new(before.transpose()?, Some(after)));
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
            roadmaps.push(TouchedRoadmap::new(
                tree,
                TreeSeq::new(seq),
                meta,
                steps,
                kinds,
                edges,
            ));
        }

        let actor = DomainAccount::new(committed.caller().as_str());
        let agent = committed.note().map(|note| self.codec.agent(note));
        let gesture = committed.gesture().map(|gesture| DomainGesture::new(gesture.as_str()));
        let at = EpochMillis::new(committed.server_now().get());

        let commit = Commit::new(actor, gesture, at, trees, roadmaps, overlays);
        Ok(commit.with_agent(agent))
    }
}

impl<A, F, W> ResolvedPart for RoadmapProjection<A, F, W> {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.codec.registry_fingerprint())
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
                self.activity.find_by_gesture(storage, gesture, &commit.roadmap_trees()).await?
            }
            None => Vec::new(),
        };
        let stored_forks = self.forks.find(storage, &commit.went()).await?;

        let batch = commit.batch(stored_activity, stored_forks);

        self.writer.write(storage, &batch).await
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

        self.writer.write(storage, &batch).await
    }

    async fn account_erased(&self, account: &AccountId, storage: &mut T) -> Result<(), StoreFault> {
        let owner = DomainAccount::new(account.as_str());
        let forks = self.forks.find_by_owner(storage, &owner).await?;

        let mut batch = Batch::new();
        batch.erase(owner, &forks);

        self.writer.write(storage, &batch).await
    }
}
