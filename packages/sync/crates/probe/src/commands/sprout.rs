use std::collections::BTreeMap;
use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, IdState,
    Locked, Replay, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.sprout`: creates the board `child` owned by the step `{board, tag}`. A step that already owns
// an alive board answers that board, so a retry or another device's sprout resolves to it.
pub struct SproutBoard {
    owner: ProbeField,
}

impl SproutBoard {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            owner: ProbeField::new(registry, "board", "parent")?,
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
}

impl<T: ProbeTables> Commands<T> for SproutBoard {
    async fn find_replay<L: Locked<T>>(
        &self,
        call: &CommandCall<'_>,
        locked: &mut L,
    ) -> Result<Option<Replay>, RuleError> {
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
        Ok(Some(Replay::new(
            Declared::default(),
            CommandOutcome::resolved(write),
        )))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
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
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
