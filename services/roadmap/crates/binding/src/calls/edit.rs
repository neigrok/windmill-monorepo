use std::collections::BTreeSet;

use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::intent::Writes;
use domain::plans::planned::Planned;
use sync_core::id::{ScopeKey, ScopeRef};
use sync_core::json::Json;

use crate::calls::planned::{CallPlan, PlannedAdmit, PlannedCall, ReadHeads};
use crate::codec::RecordCodec;

// The tree an edit writes as its call admits it: whether its caller owns it, and the trees its plan would open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditedTree {
    tree: TreeId,
    owned: bool,
    opening: BTreeSet<TreeId>,
}

impl EditedTree {
    pub fn new(tree: TreeId, owned: bool, opening: BTreeSet<TreeId>) -> Self {
        Self {
            tree,
            owned,
            opening,
        }
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    // The scopes whose heads the call pins: its trees, those its plan writes or counts, and the caller's own of each.
    pub fn read_scopes<R>(
        &self,
        codec: &RecordCodec,
        caller: &DomainAccount,
        planned: &Planned<R>,
    ) -> Vec<ScopeKey> {
        let mut pinned = self.pinned();
        pinned.extend(planned.writes().roadmaps().keys());
        pinned.extend(planned.counted());
        let trees = pinned.into_iter().map(|tree| codec.tree_scope(tree));

        let mut overlaid = planned.counted().clone();
        overlaid.insert(self.tree);
        let caller = codec.engine_account(caller);
        let account = caller.as_ref().map(|caller| codec.account_scope(caller));
        let overlays: Vec<ScopeKey> = match &caller {
            Some(caller) => {
                overlaid.into_iter().map(|tree| codec.overlay_scope(caller, tree)).collect()
            }
            None => Vec::new(),
        };

        trees.chain(account).chain(overlays).collect()
    }

    // The scope a call that writes nothing admits: the tree where its caller owns it, else his overlay of it.
    pub fn scope(&self, codec: &RecordCodec) -> ScopeRef {
        let tree = codec.scope_tree(self.tree);

        match self.owned {
            true => ScopeRef::Tree(tree),
            false => ScopeRef::Overlay(tree),
        }
    }

    pub fn pinned(&self) -> BTreeSet<TreeId> {
        let mut pinned = self.opening.clone();
        pinned.insert(self.tree);
        pinned
    }
}

// An edit of one tree as its call: its writes' admits, the first pinning every scope it read at its head.
pub struct EditCall {
    tool: &'static str,
    args: Json,
    plan: CallPlan,
}

impl EditCall {
    pub fn new(
        codec: &RecordCodec,
        tool: &'static str,
        args: &str,
        edited: &EditedTree,
        heads: ReadHeads,
        writes: &Writes,
        reply: String,
    ) -> Self {
        let mut admits = PlannedAdmit::all(codec, writes).into_iter();
        let writeless = || PlannedAdmit::new(edited.scope(codec), Vec::new(), Vec::new());
        let first = admits.next().unwrap_or_else(writeless);

        let plan = CallPlan::Admits {
            first: first.pinning(&heads, &[]),
            heads,
            kept: admits.collect(),
            reply,
        };
        Self {
            tool,
            args: Json::String(args.into()),
            plan,
        }
    }

    // A refused plan's call, which declines, so a reply its request stored answers where one is.
    pub fn declined(
        codec: &RecordCodec,
        tool: &'static str,
        args: &str,
        edited: &EditedTree,
    ) -> Self {
        let admit = PlannedAdmit::new(edited.scope(codec), Vec::new(), Vec::new());

        Self {
            tool,
            args: Json::String(args.into()),
            plan: CallPlan::Declined { admit },
        }
    }
}

impl PlannedCall for EditCall {
    fn tool(&self) -> &'static str {
        self.tool
    }

    fn args(&self) -> &Json {
        &self.args
    }

    fn plan(&self) -> &CallPlan {
        &self.plan
    }
}

#[cfg(test)]
mod tests {
    use std::iter;

    use domain::ids::StepId;
    use domain::intent::{
        AccountWrites, MarkRegister, MetaRegister, OverlayWrites, RoadmapWrites, TreeRegister,
        Write,
    };
    use domain::records::{Mark, MarkStatus, Meta, Tree};
    use domain::time::RecordStamp;
    use sync_core::id::{AccountId, TreeId as ScopeTree};
    use sync_core::seq::Seq;

    use crate::binding::RoadmapBinding;

    use super::*;

    #[test]
    fn an_edits_read_takes_the_head_of_every_scope_it_writes_or_counts_and_its_first_admit_pins_each()
     {
        let binding = RoadmapBinding::new().unwrap();
        let codec = binding.codec();
        let edited = TreeId::new("t_0000000000000001").unwrap();
        let opened = TreeId::new("t_0000000000000002").unwrap();
        let born = TreeId::new("t_0000000000000003").unwrap();
        let counted = TreeId::new("t_0000000000000004").unwrap();

        let mut account = AccountWrites::default();
        account.add_tree(Write::new(Tree::new(born, None), &[TreeRegister::Life]));
        let mut roadmap = RoadmapWrites::default();
        roadmap.add_meta(Write::new(
            Meta::new("Big task".to_owned()),
            &[MetaRegister::Title],
        ));
        let mut overlay = OverlayWrites::default();
        let step = StepId::new("Small task").unwrap();
        overlay.add_mark(Write::new(
            Mark::new(step, MarkStatus::Complete, RecordStamp::Unstamped),
            &[MarkRegister::Mark],
        ));
        let writes = Writes::new(edited, roadmap, overlay).with_account(account);
        let planned = Planned::new(writes, ()).with_counted(BTreeSet::from([counted]));

        let tree = EditedTree::new(edited, true, BTreeSet::from([opened]));
        let read = tree.read_scopes(codec, &DomainAccount::new("u-john-doe"), &planned);
        let heads = ReadHeads::new(
            read.iter().map(|scope| (scope.clone(), Seq::new(1).unwrap())).collect(),
        );
        let call = EditCall::new(
            codec,
            "create_subtree",
            "{}",
            &tree,
            heads,
            planned.writes(),
            String::new(),
        );

        let (first, kept) = match call.plan() {
            CallPlan::Admits { first, kept, .. } => (first, kept),
            CallPlan::Declined { .. } => unreachable!("a plan that writes calls its admits"),
        };
        let john = AccountId::new("u-john-doe").unwrap();
        let admitted: Vec<String> = iter::once(first)
            .chain(kept)
            .map(|admit| ScopeKey::new(admit.scope(), Some(&john)).unwrap().to_string())
            .collect();
        let named: Vec<&str> = first.trees().iter().map(ScopeTree::as_str).collect();
        let own: Vec<String> = first.own().iter().map(ScopeRef::to_string).collect();
        let read: Vec<String> = read.iter().map(ScopeKey::to_string).collect();

        assert_eq!(
            admitted,
            [
                "acct:u-john-doe/roadmap",
                "tree:t_0000000000000001",
                "acct:u-john-doe/overlay/t_0000000000000001"
            ]
        );
        assert_eq!(
            named,
            [
                "t_0000000000000001",
                "t_0000000000000002",
                "t_0000000000000004"
            ]
        );
        assert_eq!(
            own,
            [
                "self/overlay/t_0000000000000001",
                "self/overlay/t_0000000000000004"
            ]
        );
        assert_eq!(
            read,
            [
                "tree:t_0000000000000001",
                "tree:t_0000000000000002",
                "tree:t_0000000000000004",
                "acct:u-john-doe/roadmap",
                "acct:u-john-doe/overlay/t_0000000000000001",
                "acct:u-john-doe/overlay/t_0000000000000004"
            ]
        );
    }
}
