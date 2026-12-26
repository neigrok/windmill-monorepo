use std::collections::BTreeSet;

use binding::stored_account::StoredAccount;
use product_roadmap::batch::Batch;
use product_roadmap::gallery::{Exhibit, Fork};
use product_roadmap::ids::TreeId;

use crate::activity::{LegacyOp, ReadOp};
use crate::errors::CopyError;
use crate::report::ProjectedCounts;

// Roadmap's own tables as the copied records project them: activity, forks and listings.
pub struct Projections {
    batch: Batch,
    counts: ProjectedCounts,
}

impl Projections {
    // Over every owner's roadmaps as the copy wrote them, and the activity of every tree it copied, dead ones too.
    pub fn new(
        accounts: &[StoredAccount],
        ops: &[LegacyOp],
        trees: &BTreeSet<TreeId>,
    ) -> Result<Projections, CopyError> {
        let mut batch = Batch::new();
        let mut counts = ProjectedCounts::new();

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
                    Exhibit::Listed(listing) => {
                        batch.put_listing(listing);
                        counts = counts.with_listing();
                    }
                    Exhibit::Unlisted(_) => {}
                }
            }
        }

        for fork in forks {
            batch.put_fork(fork);
            counts = counts.with_fork();
        }

        for op in ops {
            let Some(tree) = TreeId::new(op.tree()).ok().filter(|tree| trees.contains(tree)) else {
                counts = counts.with_treeless_op();
                continue;
            };
            counts = match op.activity_row(tree)? {
                ReadOp::Told(row) => {
                    batch.put_activity(row);
                    counts.with_activity()
                }
                ReadOp::Untold => counts.with_untold_op(),
                ReadOp::Skipped(skipped) => counts.with_skipped_op(skipped),
            };
        }

        Ok(Projections { batch, counts })
    }

    pub fn batch(&self) -> &Batch {
        &self.batch
    }

    pub fn counts(&self) -> &ProjectedCounts {
        &self.counts
    }
}
