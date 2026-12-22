use std::sync::Arc;

use sync_core::digest::RegistryFingerprint;
use sync_core::row::Row;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Discovery, Locked, OwnScope,
    ProductCommand, ResolvedPart,
};

use crate::codec::RecordCodec;
use crate::commands::create_roadmap::CreateRoadmap;
use crate::commands::create_subtree::CreateSubtree;
use crate::commands::recolour_kind::RecolourKind;
use crate::commands::redo_create_subtree::RedoCreateSubtree;
use crate::commands::undo_create_roadmap::UndoCreateRoadmap;
use crate::commands::undo_create_subtree::UndoCreateSubtree;
use crate::errors::{BindError, WireRefusals};
use crate::reached::ReachedScopes;

// Roadmap's own commands; capture and restore are the engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapCommand {
    CreateRoadmap,
    CreateSubtree,
    RecolourKind,
}

impl ProductCommand for RoadmapCommand {
    const ALL: &'static [Self] = &[Self::CreateRoadmap, Self::CreateSubtree, Self::RecolourKind];
    const INVERSE: bool = false;

    fn name(self) -> &'static str {
        match self {
            Self::CreateRoadmap => "roadmap.createRoadmap",
            Self::CreateSubtree => "roadmap.createSubtree",
            Self::RecolourKind => "roadmap.recolourKind",
        }
    }
}

// The commands that undo or redo one of roadmap's creations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapInverse {
    UndoCreateRoadmap,
    UndoCreateSubtree,
    RedoCreateSubtree,
}

impl ProductCommand for RoadmapInverse {
    const ALL: &'static [Self] = &[
        Self::UndoCreateRoadmap,
        Self::UndoCreateSubtree,
        Self::RedoCreateSubtree,
    ];
    const INVERSE: bool = true;

    fn name(self) -> &'static str {
        match self {
            Self::UndoCreateRoadmap => "roadmap.undoCreateRoadmap",
            Self::UndoCreateSubtree => "roadmap.undoCreateSubtree",
            Self::RedoCreateSubtree => "roadmap.redoCreateSubtree",
        }
    }
}

pub struct RoadmapCommands {
    table: CommandTable<RoadmapCommand>,
    codec: Arc<RecordCodec>,
    create_roadmap: CreateRoadmap,
    create_subtree: CreateSubtree,
    recolour_kind: RecolourKind,
}

impl RoadmapCommands {
    pub fn new(
        codec: Arc<RecordCodec>,
        reached: Arc<ReachedScopes>,
        refusals: Arc<WireRefusals>,
    ) -> Result<Self, BindError> {
        let table = CommandTable::new(codec.registry())?;

        Ok(Self {
            table,
            create_roadmap: CreateRoadmap::new(Arc::clone(&codec), Arc::clone(&refusals)),
            create_subtree: CreateSubtree::new(Arc::clone(&codec), reached, Arc::clone(&refusals)),
            recolour_kind: RecolourKind::new(Arc::clone(&codec), refusals),
            codec,
        })
    }

    // Admission hands a product only the product's own commands.
    pub fn command(&self, call: &CommandCall<'_>) -> RoadmapCommand {
        let Some(command) = self.table.command(call.command()) else {
            unreachable!(
                "admission runs the engine's own commands itself, and asks an inverse as one"
            );
        };
        command
    }
}

impl ResolvedPart for RoadmapCommands {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.codec.registry_fingerprint())
    }
}

impl<T: Send> Commands<T> for RoadmapCommands {
    // The row of the subtree createSubtree's step owns, as step 7 found it in the owner's trees.
    type Replay = Row;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<Row>, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateSubtree => self.create_subtree.find_replay(call, own).await,
            RoadmapCommand::CreateRoadmap | RoadmapCommand::RecolourKind => Ok(None),
        }
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateRoadmap => self.create_roadmap.declare(call, discovery).await,
            RoadmapCommand::CreateSubtree => self.create_subtree.declare(call, discovery).await,
            RoadmapCommand::RecolourKind => Ok(Declared::default()),
        }
    }

    async fn replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        replay: Row,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateSubtree => self.create_subtree.replay(call, replay, locked).await,
            RoadmapCommand::CreateRoadmap => unreachable!("createRoadmap has no replay rule"),
            RoadmapCommand::RecolourKind => unreachable!("recolourKind has no replay rule"),
        }
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateRoadmap => self.create_roadmap.run(call, locked).await,
            RoadmapCommand::CreateSubtree => self.create_subtree.run(call, locked).await,
            RoadmapCommand::RecolourKind => self.recolour_kind.run(call, locked).await,
        }
    }
}

pub struct RoadmapInverses {
    table: CommandTable<RoadmapInverse>,
    codec: Arc<RecordCodec>,
    undo_create_roadmap: UndoCreateRoadmap,
    undo_create_subtree: UndoCreateSubtree,
    redo_create_subtree: RedoCreateSubtree,
}

impl RoadmapInverses {
    pub fn new(
        codec: Arc<RecordCodec>,
        reached: Arc<ReachedScopes>,
        refusals: Arc<WireRefusals>,
    ) -> Result<Self, BindError> {
        let table = CommandTable::new(codec.registry())?;

        Ok(Self {
            table,
            undo_create_roadmap: UndoCreateRoadmap::new(
                Arc::clone(&codec),
                Arc::clone(&reached),
                Arc::clone(&refusals),
            ),
            undo_create_subtree: UndoCreateSubtree::new(
                Arc::clone(&codec),
                Arc::clone(&reached),
                Arc::clone(&refusals),
            ),
            redo_create_subtree: RedoCreateSubtree::new(Arc::clone(&codec), reached, refusals),
            codec,
        })
    }

    pub fn inverse(&self, call: &InverseCall<'_>) -> RoadmapInverse {
        let Some(inverse) = self.table.command(call.command()) else {
            unreachable!("admission asks no other command as an inverse");
        };
        inverse
    }
}

impl ResolvedPart for RoadmapInverses {
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint> {
        Some(self.codec.registry_fingerprint())
    }
}

impl<T: Send> Inverses<T> for RoadmapInverses {
    async fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        match self.inverse(call) {
            RoadmapInverse::UndoCreateRoadmap => {
                self.undo_create_roadmap.declare(call, discovery).await
            }
            RoadmapInverse::UndoCreateSubtree => {
                self.undo_create_subtree.declare(call, discovery).await
            }
            RoadmapInverse::RedoCreateSubtree => {
                self.redo_create_subtree.declare(call, discovery).await
            }
        }
    }

    fn proves(&self, call: &InverseCall<'_>) -> bool {
        match self.inverse(call) {
            RoadmapInverse::UndoCreateRoadmap => self.undo_create_roadmap.proves(call),
            RoadmapInverse::UndoCreateSubtree => self.undo_create_subtree.proves(call),
            RoadmapInverse::RedoCreateSubtree => self.redo_create_subtree.proves(call),
        }
    }

    async fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        match self.inverse(call) {
            RoadmapInverse::UndoCreateRoadmap => self.undo_create_roadmap.undo(call, locked).await,
            RoadmapInverse::UndoCreateSubtree => self.undo_create_subtree.undo(call, locked).await,
            RoadmapInverse::RedoCreateSubtree => self.redo_create_subtree.undo(call, locked).await,
        }
    }
}
