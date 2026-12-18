use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ScopeKey;
use sync_core::record::LifeState;
use sync_core::row::Row;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, IdState,
    Locked, OwnScope, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::{ProbeTables, ProbeWrite};

// `probe.copy`: creates the board `dst` and writes the source tree's title, tags and links, at their
// stored stamps, into the tree it governs. Its receipt, `dst` to `src`, answers a replay.
pub struct CopyBoard {
    board: Arc<TypeDecl>,
    title: ProbeField,
}

impl CopyBoard {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        let board = registry.type_decl("board").ok_or(ProbeError::NoType("board"))?;

        Ok(Self {
            board: Arc::clone(board),
            title: ProbeField::new(registry, "meta", "title")?,
        })
    }

    // A stored row as the copy writes it: a meta by its title alone, a tag or a link whole and born at
    // its life's stamp, so a revived tag keeps its life; none for a meta without a title.
    pub fn copied(&self, row: &Row) -> Result<Option<CommandDelta>, RuleError> {
        let lattices = row.record().lattices();
        let copied = ServerDelta::new(Arc::clone(row.type_decl()), row.id().clone());

        if row.type_decl().id() == self.title.type_decl().id() {
            let Some(title) = lattices.register(self.title.decl()) else {
                return Ok(None);
            };
            let stamp = WriteStamp::Carried(title.stamp());
            let copied = copied.with_register(self.title.decl(), title.value().clone(), stamp)?;
            return Ok(Some(CommandDelta::new(copied)));
        }

        let Some(life) = lattices.life() else {
            return Ok(None);
        };
        let alive_since = WriteStamp::Carried(life.stamp());
        let copied = copied.with_life(LifeState::Alive, alive_since);
        let mut copied = match lattices.born() {
            Some(_) => copied.with_born(alive_since),
            None => copied,
        };
        for (field, register) in lattices.registers() {
            let stamp = WriteStamp::Carried(register.stamp());
            copied = copied.with_register(field, register.value().clone(), stamp)?;
        }
        Ok(Some(CommandDelta::new(copied)))
    }
}

impl<T: ProbeTables> Commands<T> for CopyBoard {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let args = Arguments::new(call.args());
        let src = args.text("src")?;
        let scope = own.own_scope();

        let copied = own.storage().find_copy(scope.key(), args.text("dst")?).await?;
        if copied.as_deref() != Some(src) {
            return Ok(None);
        }
        let dst = args.id("dst")?;
        let stored = own.find_stored(&scope, self.board.id(), slice::from_ref(&dst)).await?;

        let board = stored.iter().find_map(Stored::alive_row);
        let write = board.map(|board| WriteEntry::resolved(board, &dst));
        Ok(Some(CommandOutcome::resolved(write)))
    }

    // The tree it will govern, unless `dst` is no fresh id.
    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let args = Arguments::new(call.args());
        let dst = args.id("dst")?;

        let scope = discovery.own_scope();
        let states = discovery.find_id_states(&scope, &self.board, slice::from_ref(&dst)).await?;
        if states.get(&dst) != Some(&IdState::None) {
            return Ok(Declared::default());
        }
        let copy = ScopeKey::tree(&args.tree("dst")?);
        Ok(Declared::new(BTreeSet::from([copy])))
    }

    async fn replay<L: Locked<T>>(
        &self,
        _call: &CommandCall<'_>,
        replay: CommandOutcome,
        _locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        Ok(replay)
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = Arguments::new(call.args());
        let dst = args.id("dst")?;
        let scope = locked.own_scope();

        let source = locked.readable(&args.tree("src")?)?;
        let states = locked.find_id_states(&scope, &self.board, slice::from_ref(&dst)).await?;
        if states.get(&dst) != Some(&IdState::None) {
            return Err(Refusal::new(RefusalCode::IdTaken).into());
        }

        let receipt = ProbeWrite::Copy {
            scope: scope.key().clone(),
            dst: args.text("dst")?.into(),
            src: args.text("src")?.into(),
        };
        locked.storage().write(&[receipt]).await?;

        let mut effects = Effects::new();
        let board = ServerDelta::new(Arc::clone(&self.board), dst.clone())
            .with_born(WriteStamp::Minted)
            .with_life(LifeState::Alive, WriteStamp::Minted);
        effects.push(scope.key().clone(), CommandDelta::new(board));

        let copy = ScopeKey::tree(&args.tree("dst")?);
        for row in locked.find_alive_rows(&source).await? {
            if let Some(copied) = self.copied(&row)? {
                effects.push(copy.clone(), copied);
            }
        }

        let written = WriteEntry::new(Arc::clone(&self.board), dst).with_born(WriteStamp::Minted);
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
