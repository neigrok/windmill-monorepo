use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::ScopeKey;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, IdState,
    Locked, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.sprout`: creates the board `child` owned by the step `{board, tag}`. A step that already owns
// an alive board answers that board, so a retry or another device's sprout resolves to it. Either way the
// step, dead in the board's standing tree, is revived.
pub struct SproutBoard {
    owner: ProbeField,
    tag: Arc<TypeDecl>,
}

impl SproutBoard {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        let tag = registry.type_decl("tag").ok_or(ProbeError::NoType("tag"))?;

        Ok(Self {
            owner: ProbeField::new(registry, "board", "parent")?,
            tag: Arc::clone(tag),
        })
    }

    // The step a call names, as the value its board's owner field holds.
    pub fn step(args: &Arguments<'_>) -> Result<Json, Refusal> {
        let members = BTreeMap::from([
            (Box::from("board"), Json::String(args.text("board")?.into())),
            (Box::from("tag"), Json::String(args.text("tag")?.into())),
        ]);
        Ok(Json::Object(Object::new(members)))
    }

    // The effects with the step revived where its row lies dead in its tree, which discovery declared while it stood.
    pub async fn revive_step<T, L: Locked<T>>(
        &self,
        args: &Arguments<'_>,
        mut effects: Effects<CommandDelta>,
        locked: &mut L,
    ) -> Result<Effects<CommandDelta>, RuleError> {
        let tree = ScopeKey::tree(&args.tree("board")?);
        if !locked.declares(&tree) {
            return Ok(effects);
        }

        let tree = locked.declared(&tree)?;
        let tag = args.id("tag")?;
        let stored = locked.find_stored(&tree, self.tag.id(), slice::from_ref(&tag)).await?;
        let dead = stored.iter().find_map(|stored| match stored {
            Stored::Row(row) => Some(row).filter(|row| !row.record().is_alive()),
            Stored::Spent(_) => None,
        });
        let Some(dead) = dead else {
            return Ok(effects);
        };

        let revived = ServerDelta::new(Arc::clone(&self.tag), tag.clone());
        let revived = match dead.record().lattices().born() {
            Some(born) => revived.with_born(WriteStamp::Carried(born.stamp())),
            None => revived,
        };
        let revived = revived.with_life(LifeState::Alive, WriteStamp::Minted);
        effects.push(tree.key().clone(), CommandDelta::new(revived));
        Ok(effects)
    }
}

impl<T: ProbeTables> Commands<T> for SproutBoard {
    type Replay = CommandOutcome;

    async fn find_replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let args = Arguments::new(call.args());
        let step = Canonical::new(&Self::step(&args)?);
        let scope = locked.own_scope();

        let Some(owned) = locked.storage().find_by_value(scope.key(), "board", &step).await? else {
            return Ok(None);
        };
        let board_type = self.owner.type_decl().id();
        let stored = locked.find_stored(&scope, board_type, slice::from_ref(&owned)).await?;

        let child = args.id("child")?;
        let board = stored.iter().find_map(Stored::alive_row);
        let write = board.map(|board| WriteEntry::resolved(board, &child));
        Ok(Some(CommandOutcome::resolved(write)))
    }

    // The step's tree, while it stands, replay or not.
    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let tree = Arguments::new(call.args()).tree("board")?;

        let heads = discovery.find_own_trees(slice::from_ref(&tree)).await?;
        let standing = heads.iter().filter(|head| head.is_alive());
        let scopes: BTreeSet<ScopeKey> = standing.map(|head| head.key().clone()).collect();
        Ok(Declared::new(scopes))
    }

    async fn replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        replay: CommandOutcome,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = Arguments::new(call.args());
        let effects = self.revive_step(&args, replay.effects().clone(), locked).await?;

        Ok(CommandOutcome::new(
            effects,
            replay.write().to_vec(),
            replay.detail().cloned(),
        ))
    }

    async fn run<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<CommandOutcome, RuleError> {
        let args = Arguments::new(call.args());
        let step = Self::step(&args)?;
        let child = args.id("child")?;
        let scope = locked.own_scope();
        let board_type = self.owner.type_decl();

        let states = locked.find_id_states(&scope, board_type, slice::from_ref(&child)).await?;
        if states.get(&child) != Some(&IdState::None) {
            return Err(Refusal::new(RefusalCode::IdTaken).into());
        }

        let minted = WriteStamp::Minted;
        let board = ServerDelta::new(Arc::clone(board_type), child.clone())
            .with_born(minted)
            .with_life(LifeState::Alive, minted)
            .with_register(self.owner.decl(), step, minted)?;
        let written = WriteEntry::new(Arc::clone(board_type), child)
            .with_born(minted)
            .with_field(self.owner.decl(), minted)?;

        let mut effects = Effects::new();
        effects.push(scope.key().clone(), CommandDelta::new(board));
        let effects = self.revive_step(&args, effects, locked).await?;
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
