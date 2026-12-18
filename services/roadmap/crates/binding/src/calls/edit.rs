use std::collections::BTreeSet;

use domain::ids::{AccountId as DomainAccount, TreeId};
use domain::intent::Writes;
use sync_core::id::{ScopeKey, ScopeRef, TreeId as ScopeTree};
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

    // The scopes whose heads the edit's read takes for its call to pin: the tree, those it opens, the caller's overlay.
    pub fn read_scopes(&self, codec: &RecordCodec, caller: &DomainAccount) -> Vec<ScopeKey> {
        let trees = self.pinned().into_iter().map(|tree| codec.tree_scope(tree));
        let overlay =
            codec.engine_account(caller).map(|caller| codec.overlay_scope(&caller, self.tree));

        trees.chain(overlay).collect()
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

// An edit of one tree as its call (§7.2): its writes' admits, the first pinning every tree it read at its head.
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
        let pinned: Vec<ScopeTree> =
            edited.pinned().into_iter().map(|tree| codec.scope_tree(tree)).collect();

        let mut admits = PlannedAdmit::all(codec, writes).into_iter();
        let writeless = || PlannedAdmit::new(edited.scope(codec), Vec::new(), Vec::new());
        let first = admits.next().unwrap_or_else(writeless);

        let plan = CallPlan::Admits {
            heads,
            first: first.naming(&pinned),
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
