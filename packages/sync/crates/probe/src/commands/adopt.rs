use std::slice;
use std::sync::Arc;

use sync_core::codes::RefusalCode;
use sync_core::declarations::registry::Registry;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, IdState,
    Locked, OwnScope, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::Refusal;

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.adopt`: answers the alive tag already so labelled, whatever its id, or creates the called tag with the label.
pub struct AdoptTag {
    label: ProbeField,
}

impl AdoptTag {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        Ok(Self {
            label: ProbeField::new(registry, "tag", "label")?,
        })
    }
}

impl<T: ProbeTables> Commands<T> for AdoptTag {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let args = Arguments::new(call.args());
        let label = Canonical::new(&Json::String(args.text("label")?.into()));
        let scope = own.own_scope();

        let labelled = own.storage().find_by_value(scope.key(), "tag", &label).await?;
        let Some(labelled) = labelled else {
            return Ok(None);
        };
        let tag_type = self.label.type_decl();
        let stored = own.find_stored(&scope, tag_type, slice::from_ref(&labelled)).await?;

        let called = args.id("tag")?;
        let tag = stored.iter().find_map(Stored::alive_row);
        let write = tag.map(|tag| WriteEntry::resolved(tag, &called));
        Ok(Some(CommandOutcome::resolved(write)))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        _call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Declared::default())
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
        let label = Json::String(args.text("label")?.into());
        let called = args.id("tag")?;
        let scope = locked.own_scope();
        let tag_type = self.label.type_decl();

        let states = locked.find_id_states(&scope, tag_type, slice::from_ref(&called)).await?;
        if states.get(&called) != Some(&IdState::None) {
            return Err(Refusal::new(RefusalCode::IdTaken).into());
        }

        let minted = WriteStamp::Minted;
        let tag = ServerDelta::new(Arc::clone(tag_type), called.clone())
            .with_born(minted)
            .with_life(LifeState::Alive, minted)
            .with_register(self.label.decl(), label, minted)?;
        let written = WriteEntry::new(Arc::clone(tag_type), called)
            .with_born(minted)
            .with_field(self.label.decl(), minted)?;

        let mut effects = Effects::new();
        effects.push(scope.key().clone(), CommandDelta::new(tag));
        Ok(CommandOutcome::new(effects, vec![written], None))
    }
}
