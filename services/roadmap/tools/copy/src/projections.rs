use std::collections::BTreeSet;

use binding::stored_account::StoredAccount;
use domain::batch::Batch;
use domain::gallery::{Exhibit, Fork};
use domain::ids::TreeId;

use crate::activity::LegacyOp;
use crate::errors::CopyError;

// Roadmap's own tables as the copied records project them: each tree_ops row as activity, a fork for each roadmap
// a meta names the source of, and a listing for each root the gallery lists.
pub struct Projections {
    batch: Batch,
    dropped_ops: usize,
}

impl Projections {
    // Over every owner's roadmaps as the copy wrote them, and the activity of the trees it copied.
    pub fn new(
        accounts: &[StoredAccount],
        ops: &[LegacyOp],
        trees: &BTreeSet<TreeId>,
    ) -> Result<Projections, CopyError> {
        let mut batch = Batch::new();

        let mut dropped_ops = 0;
        for op in ops {
            let row = op.activity_row()?;
            match row.filter(|row| trees.contains(&row.tree())) {
                Some(row) => batch.put_activity(row),
                None => dropped_ops += 1,
            }
        }

        let mut forks = Vec::new();
        for stored in accounts {
            let account = stored.account();
            for roadmap in account.roadmaps() {
                let Some(source) = roadmap.meta().and_then(|meta| meta.forked_from()) else {
                    continue;
                };
                forks.push(Fork::new(roadmap.tree(), source, account.owner().clone()));
            }
        }

        for stored in accounts {
            let account = stored.account();
            for tree in account.trees() {
                let fork_count = forks.iter().filter(|fork| fork.source() == tree.id()).count();
                let exhibit =
                    Exhibit::new(account, tree.id(), fork_count, stored.edited_at(tree.id()));
                match exhibit {
                    Exhibit::Listed(listing) => batch.put_listing(listing),
                    Exhibit::Unlisted(_) => {}
                }
            }
        }

        for fork in forks {
            batch.put_fork(fork);
        }

        Ok(Projections { batch, dropped_ops })
    }

    pub fn batch(&self) -> &Batch {
        &self.batch
    }

    // The tree_ops rows that became no activity: every verb burned, or of no tree the copy holds.
    pub fn dropped_ops(&self) -> usize {
        self.dropped_ops
    }
}
