use crate::changes::Changes;
use crate::ids::TreeId;
use crate::records::Parent;

// What an inverse's evidence must name before it runs: the step branches it owns, the account's tree records it
// created unchanged, and the tree scopes it created unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proof {
    owned_branches: Vec<Parent>,
    created_trees: Vec<TreeId>,
    created_scopes: Vec<TreeId>,
}

impl Proof {
    pub fn new() -> Proof {
        Proof::default()
    }

    pub fn with_owned_branch(mut self, place: Parent) -> Proof {
        self.owned_branches.push(place);
        self
    }

    pub fn with_created_tree(mut self, tree: TreeId) -> Proof {
        self.created_trees.push(tree);
        self.created_scopes.push(tree);
        self
    }

    pub fn owned_branches(&self) -> &[Parent] {
        &self.owned_branches
    }

    pub fn created_trees(&self) -> &[TreeId] {
        &self.created_trees
    }

    pub fn created_scopes(&self) -> &[TreeId] {
        &self.created_scopes
    }
}

// An inverse's answer once its evidence holds: its changes, or a skip while something else reads what it would undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undone {
    Applied(Changes),
    ScopeChanged,
}
