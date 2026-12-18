use std::collections::{BTreeMap, BTreeSet};
use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::{Json, Object};
use sync_core::record::LifeState;
use sync_server::errors::RuleError;
use sync_server::ports::product::{
    CommandCall, CommandDelta, CommandOutcome, Commands, Declared, Discovery, Effects, Locked,
    OwnScope, ServerDelta, WriteEntry, WriteStamp,
};
use sync_server::ports::store::Stored;
use sync_server::refusal::{Refusal, RefusalCode};

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::{Branch, ProbeTables, ProbeWrite};

// `probe.branch`: creates the board `child` and titles its tree and its parent's. Its receipt, `child`
// to `{parent, title}`, answers a replay from any replica.
pub struct BranchBoard {
    board: Arc<TypeDecl>,
    title: ProbeField,
}

impl BranchBoard {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        let board = registry.type_decl("board").ok_or(ProbeError::NoType("board"))?;

        Ok(Self {
            board: Arc::clone(board),
            title: ProbeField::new(registry, "meta", "title")?,
        })
    }

    // The trees the call titles.
    pub fn titled(args: &Arguments<'_>) -> Result<Declared, Refusal> {
        let parent = ScopeKey::tree(&args.tree("parent")?);
        let child = ScopeKey::tree(&args.tree("child")?);
        Ok(Declared::new(BTreeSet::from([parent, child])))
    }

    // The result's detail, `{created}`: whether this call made the board.
    pub fn detail(created: bool) -> Option<Json> {
        let members = BTreeMap::from([(Box::from("created"), Json::Bool(created))]);
        Some(Json::Object(Object::new(members)))
    }
}

impl<T: ProbeTables> Commands<T> for BranchBoard {
    type Replay = CommandOutcome;

    async fn find_replay<O: OwnScope<T>>(
        &self,
        call: &CommandCall<'_>,
        own: &mut O,
    ) -> Result<Option<CommandOutcome>, RuleError> {
        let args = Arguments::new(call.args());
        let called = Branch::new(args.text("parent")?, args.text("title")?);
        let scope = own.own_scope();

        let branched = own.storage().find_branch(scope.key(), args.text("child")?).await?;
        if branched != Some(called) {
            return Ok(None);
        }
        let child = args.id("child")?;
        let stored = own.find_stored(&scope, self.board.id(), slice::from_ref(&child)).await?;

        let board = stored.iter().find_map(Stored::alive_row);
        let write = board.map(|board| WriteEntry::resolved(board, &child));
        let outcome = CommandOutcome::new(
            Effects::new(),
            write.into_iter().collect(),
            Self::detail(false),
        );
        Ok(Some(outcome))
    }

    async fn declare<D: Discovery<T>>(
        &self,
        call: &CommandCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        Ok(Self::titled(&Arguments::new(call.args()))?)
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
        let child = args.id("child")?;
        if args.id("parent")? == child {
            return Err(Arguments::invalid().into());
        }

        let scope = locked.own_scope();
        let stored = locked.find_stored(&scope, self.board.id(), slice::from_ref(&child)).await?;
        if !stored.is_empty() {
            return Err(Refusal::new(RefusalCode::IdTaken).into());
        }

        let title = args.text("title")?;
        let receipt = ProbeWrite::Branch {
            scope: scope.key().clone(),
            child: args.text("child")?.into(),
            branch: Branch::new(args.text("parent")?, title),
        };
        locked.storage().write(&[receipt]).await?;

        let mut effects = Effects::new();
        let board = ServerDelta::new(Arc::clone(&self.board), child.clone())
            .with_born(WriteStamp::Minted)
            .with_life(LifeState::Alive, WriteStamp::Minted);
        effects.push(scope.key().clone(), CommandDelta::new(board));
        for tree in [args.tree("parent")?, args.tree("child")?] {
            let title = Json::String(title.into());
            let meta =
                ServerDelta::new(Arc::clone(self.title.type_decl()), RecordId::named("meta"))
                    .with_register(self.title.decl(), title, WriteStamp::Minted)?;
            effects.push(ScopeKey::tree(&tree), CommandDelta::new(meta));
        }

        let written = WriteEntry::new(Arc::clone(&self.board), child).with_born(WriteStamp::Minted);
        Ok(CommandOutcome::new(
            effects,
            vec![written],
            Self::detail(true),
        ))
    }
}
