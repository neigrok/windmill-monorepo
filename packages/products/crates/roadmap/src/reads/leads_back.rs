use std::collections::BTreeSet;

use crate::account::Account;
use crate::ids::TreeId;
use crate::records::Parent;

// Why a step may not open a roadmap: from there a person would come back to where the step stands, and neither would ever be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadsBack {
    // It is the roadmap the step stands in.
    This,
    // It stands above that one.
    Holds,
    // It opens that one, or one above it, however many roadmaps lie between.
    Opens,
}

// The roadmaps that a step of one of them may not open.
pub struct BarredRoadmaps {
    tree: TreeId,
    above: BTreeSet<TreeId>,
    openers: BTreeSet<TreeId>,
}

impl BarredRoadmaps {
    pub fn new(account: &Account, tree: TreeId) -> BarredRoadmaps {
        let above: BTreeSet<TreeId> = account.path(tree).into_iter().map(Parent::tree).collect();

        let mut openers = account.opened_by(tree);
        for &holder in &above {
            openers.extend(account.opened_by(holder));
        }

        BarredRoadmaps {
            tree,
            above,
            openers,
        }
    }

    // None of a roadmap that may be opened.
    pub fn reason(&self, opened: TreeId) -> Option<LeadsBack> {
        if opened == self.tree {
            return Some(LeadsBack::This);
        }
        if self.above.contains(&opened) {
            return Some(LeadsBack::Holds);
        }

        self.openers.contains(&opened).then_some(LeadsBack::Opens)
    }
}
