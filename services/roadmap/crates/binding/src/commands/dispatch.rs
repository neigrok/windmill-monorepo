use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, Undo};
use sync_server::ports::product::{
    CommandCall, CommandOutcome, CommandTable, Commands, Declared, Locked, ProductCommand, Replay,
};

use crate::codec::RecordCodec;
use crate::commands::create_subtree::CreateSubtree;
use crate::commands::recolour_kind::RecolourKind;
use crate::commands::redo_create_subtree::RedoCreateSubtree;
use crate::commands::undo_create_roadmap::UndoCreateRoadmap;
use crate::commands::undo_create_subtree::UndoCreateSubtree;
use crate::discovery::{Discovery, OwnerReads};
use crate::errors::{BindError, WireRefusals};

// Roadmap's own commands; capture and restore are the engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapCommand {
    CreateSubtree,
    RecolourKind,
}

impl ProductCommand for RoadmapCommand {
    const ALL: &'static [Self] = &[Self::CreateSubtree, Self::RecolourKind];
    const INVERSE: bool = false;

    fn name(self) -> &'static str {
        match self {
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

pub struct RoadmapCommands<O> {
    table: CommandTable<RoadmapCommand>,
    create_subtree: CreateSubtree<O>,
    recolour_kind: RecolourKind,
}

impl<O> RoadmapCommands<O> {
    pub fn new(
        registry: &Registry,
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Result<Self, BindError> {
        Ok(Self {
            table: CommandTable::new(registry)?,
            create_subtree: CreateSubtree::new(
                Arc::clone(&codec),
                discovery,
                Arc::clone(&refusals),
            ),
            recolour_kind: RecolourKind::new(codec, refusals),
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

impl<T: Send, O: OwnerReads<T>> Commands<T> for RoadmapCommands<O> {
    async fn find_replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<Replay>, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateSubtree => self.create_subtree.find_replay(call, locked).await,
            RoadmapCommand::RecolourKind => Ok(None),
        }
    }

    async fn declare<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateSubtree => self.create_subtree.declare(call, locked).await,
            RoadmapCommand::RecolourKind => Ok(Declared::default()),
        }
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        match self.command(call) {
            RoadmapCommand::CreateSubtree => self.create_subtree.run(call, locked).await,
            RoadmapCommand::RecolourKind => self.recolour_kind.run(call, locked).await,
        }
    }
}

pub struct RoadmapInverses<O> {
    table: CommandTable<RoadmapInverse>,
    undo_create_roadmap: UndoCreateRoadmap<O>,
    undo_create_subtree: UndoCreateSubtree<O>,
    redo_create_subtree: RedoCreateSubtree<O>,
}

impl<O> RoadmapInverses<O> {
    pub fn new(
        registry: &Registry,
        codec: Arc<RecordCodec>,
        discovery: Arc<Discovery<O>>,
        refusals: Arc<WireRefusals>,
    ) -> Result<Self, BindError> {
        Ok(Self {
            table: CommandTable::new(registry)?,
            undo_create_roadmap: UndoCreateRoadmap::new(
                Arc::clone(&codec),
                Arc::clone(&discovery),
                Arc::clone(&refusals),
            ),
            undo_create_subtree: UndoCreateSubtree::new(
                Arc::clone(&codec),
                Arc::clone(&discovery),
                Arc::clone(&refusals),
            ),
            redo_create_subtree: RedoCreateSubtree::new(codec, discovery, refusals),
        })
    }

    pub fn inverse(&self, call: &InverseCall<'_>) -> RoadmapInverse {
        let Some(inverse) = self.table.command(call.command()) else {
            unreachable!("admission asks no other command as an inverse");
        };
        inverse
    }
}

impl<T: Send, O: OwnerReads<T>> Inverses<T> for RoadmapInverses<O> {
    async fn declare<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Declared, RuleError> {
        match self.inverse(call) {
            RoadmapInverse::UndoCreateRoadmap => {
                self.undo_create_roadmap.declare(call, locked).await
            }
            RoadmapInverse::UndoCreateSubtree => {
                self.undo_create_subtree.declare(call, locked).await
            }
            RoadmapInverse::RedoCreateSubtree => {
                self.redo_create_subtree.declare(call, locked).await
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
