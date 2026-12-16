use sync_server::actions::sweep::{Swept, SweptBatch};

// A turn of the sweep, each kind's batch by what it came to.
pub fn told(swept: &Swept) -> Vec<String> {
    let batches = swept.batches().iter().map(|(kind, batch)| {
        let more = if batch.has_more() { ", more" } else { "" };
        match batch {
            SweptBatch::Removed { removals, .. } => format!("{kind}: {removals}{more}"),
            SweptBatch::Elsewhere => format!("{kind}: elsewhere"),
            SweptBatch::Failed {
                may_have_removed: Some(removals),
                ..
            } => format!("{kind}: failed, maybe {removals}{more}"),
            SweptBatch::Failed {
                may_have_removed: None,
                ..
            } => format!("{kind}: failed{more}"),
        }
    });
    batches.collect()
}
