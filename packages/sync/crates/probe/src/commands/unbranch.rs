use std::collections::BTreeSet;
use std::slice;
use std::sync::Arc;

use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{RecordId, RecordKey, ScopeKey, ScopePlace};
use sync_core::json::Json;
use sync_core::record::LifeState;
use sync_core::row::Row;
use sync_core::versions::Slot;
use sync_server::errors::RuleError;
use sync_server::ports::inverse::{InverseCall, Inverses, SkipCode, Undo};
use sync_server::ports::product::{
    CommandDelta, Declared, Discovery, Effects, Locked, ServerDelta, WriteStamp,
};
use sync_server::ports::store::{RowAddress, Stored};

use crate::commands::arguments::Arguments;
use crate::errors::ProbeError;
use crate::fields::ProbeField;
use crate::tables::ProbeTables;

// `probe.unbranch`, the inverse of a branch: the board it made dies, and the parent's tree takes back its
// title where the branch's is still the last one written. A mark its owner wrote into the board's tree since
// keeps the board.
pub struct UnbranchBoard {
    board: Arc<TypeDecl>,
    title: ProbeField,
}

impl UnbranchBoard {
    pub fn new(registry: &Registry) -> Result<Self, ProbeError> {
        let board = registry.type_decl("board").ok_or(ProbeError::NoType("board"))?;

        Ok(Self {
            board: Arc::clone(board),
            title: ProbeField::new(registry, "meta", "title")?,
        })
    }
}

impl<T: ProbeTables> Inverses<T> for UnbranchBoard {
    async fn declare<D: Discovery<T>>(
        &self,
        call: &InverseCall<'_>,
        _discovery: &mut D,
    ) -> Result<Declared, RuleError> {
        let input = Arguments::new(call.args()).within("input")?;
        let parent = ScopeKey::tree(&input.tree("parent")?);
        let child = ScopeKey::tree(&input.tree("child")?);
        Ok(Declared::new(BTreeSet::from([parent, child])))
    }

    // The board the branch made and its tree, which no branch makes its own parent.
    fn proves(&self, call: &InverseCall<'_>) -> bool {
        let Ok(input) = Arguments::new(call.args()).within("input") else {
            return false;
        };
        let (Ok(parent), Ok(child)) = (input.tree("parent"), input.tree("child")) else {
            return false;
        };

        let board = RecordKey::new(self.board.id(), RecordId::named(child.as_str()));
        let board = RowAddress::new(call.intent().scope().clone(), board);
        let evidence = call.evidence();
        parent != child
            && evidence.covers_record(&board)
            && evidence.covers_scope(&ScopeKey::tree(&child))
    }

    async fn undo<L: Locked<T>>(
        &self,
        call: &InverseCall<'_>,
        locked: &mut L,
    ) -> Result<Undo, RuleError> {
        let input = Arguments::new(call.args()).within("input")?;
        let child = input.id("child")?;
        let scope = locked.own_scope();

        let overlay = ScopeKey::named(&ScopePlace::Overlay {
            account: call.intent().caller().clone(),
            tree: input.tree("child")?,
        });
        let overlay = locked.declared(&overlay)?;
        if locked.head(&overlay).is_some_and(|head| head.seq().get() > 0) {
            return Ok(Undo::Skipped(SkipCode::ScopeChanged));
        }

        let stored = locked.find_stored(&scope, self.board.id(), slice::from_ref(&child)).await?;
        let board = stored.iter().find_map(Stored::alive_row).map(Row::record);
        let Some(born) = board.and_then(|board| board.lattices().born()) else {
            unreachable!("evidence that holds keeps the board it names alive");
        };

        let mut effects = Effects::new();
        let dead = ServerDelta::new(Arc::clone(&self.board), child)
            .with_born(WriteStamp::Carried(born.stamp()))
            .with_life(LifeState::Dead, WriteStamp::Minted);
        effects.push(scope.key().clone(), CommandDelta::new(dead));

        let meta = RecordId::named("meta");
        let title = self.title.decl();
        let parent = ScopeKey::tree(&input.tree("parent")?);
        let titled = RecordKey::new(self.title.type_decl().id(), meta.clone());
        let titled = RowAddress::new(parent.clone(), titled);
        if call.evidence().owns(&titled, &Slot::Field(title.name().into())) {
            let earlier = Json::String(input.text("title")?.into());
            let retitled = ServerDelta::new(Arc::clone(self.title.type_decl()), meta)
                .with_register(title, earlier, WriteStamp::Minted)?;
            effects.push(parent, CommandDelta::new(retitled));
        }

        Ok(Undo::Applied {
            effects,
            write: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ScopeRef};
    use sync_memory::store::MemoryProductStorage;
    use sync_server::ports::inverse::Evidence;
    use sync_server::ports::product::{IntentView, Origin};
    use sync_server::ports::store::Epoch;

    use super::*;
    use crate::binding::ProbeBinding;
    use crate::memory::MemoryProbeTables;

    #[test]
    fn an_unbranch_is_proven_by_the_board_the_branch_made_and_its_tree_and_never_under_itself() {
        let binding = ProbeBinding::new().unwrap();
        let registry = binding.registry();
        let unbranch = UnbranchBoard::new(registry).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let scope = ScopeKey::new(&ScopeRef::new("self/probe").unwrap(), Some(&john)).unwrap();

        let is_proven = |parent: &str, record: &str, tree: &str| {
            let evidence = format!(
                r#"{{"expectedEpoch": "ep-1", "ownedFields": [],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "board", "id": "{record}"}},
                        "rowSeq": 1, "footprint": [
                            {{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "tree/{tree}", "seq": 1}}]}}"#
            );
            let evidence = Json::parse(evidence.as_bytes()).unwrap();
            let evidence = Evidence::parse(registry, &john, &evidence).unwrap();
            let args = format!(
                r#"{{"input": {{"parent": "{parent}", "child": "b_00000002", "title": "Plan"}}}}"#
            );
            let args = Json::parse(args.as_bytes()).unwrap();

            let origin = Origin::Server { request: None };
            let now = EpochMs::new(1_000_000).unwrap();
            let epoch = Epoch::new("ep-1").unwrap();
            let view = IntentView::new(&scope, &john, &origin, now, &epoch, &[], &[]);
            let command = registry.command_id("probe.unbranch").unwrap();
            let call = InverseCall::new(view, command, &args, &evidence);
            Inverses::<MemoryProductStorage<MemoryProbeTables>>::proves(&unbranch, &call)
        };

        assert_eq!(
            [
                is_proven("b_00000001", "b_00000002", "b_00000002"),
                is_proven("b_00000001", "b_00000003", "b_00000002"),
                is_proven("b_00000001", "b_00000002", "b_00000003"),
                is_proven("b_00000002", "b_00000002", "b_00000002"),
            ],
            [true, false, false, false]
        );
    }
}
