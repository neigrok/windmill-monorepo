use std::collections::BTreeSet;

use actions::delete_node::DeleteNode as Deleting;
use actions::edits::{Landed, Replies, Sending};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::plans::delete_node::{Deletion, NodesDeleted};
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::catalogue::Tool;
use crate::shapes::IntroducedView;

// `delete_node`: one step named by `nodeId` (or its old spelling `id`) or several by `nodeIds`, deleted in one call.
pub struct DeleteNode {
    edit: Deleting,
    sending: Sending,
    single: bool,
}

impl DeleteNode {
    pub fn new(arguments: &Arguments<'_>) -> Result<DeleteNode, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;

        let named = match (arguments.sent("nodeId"), arguments.sent("id")) {
            (true, _) => Some("nodeId"),
            (false, true) => Some("id"),
            (false, false) => None,
        };
        let steps = match (named, arguments.value("nodeIds")) {
            (Some(_), Some(_)) => return Err(Refusal::NodeFormsBoth),
            (None, None) => return Err(Refusal::NodeFormMissing),
            (Some(name), None) => vec![arguments.required_step(name)?],
            (None, Some(_)) => {
                let steps = arguments.step_ids("nodeIds", Deletion::MAX_STEPS)?.unwrap_or_default();
                if steps.is_empty() {
                    return Err(Refusal::NodeIdsEmpty);
                }
                steps
            }
        };
        let branches = arguments
            .ids("branches", Deletion::MAX_BRANCHES, Arguments::ID_CHARS)?
            .unwrap_or_default();
        // An id no tree could hold confirms no subtree, so the subtree it was meant for is named as unconfirmed.
        let branches: BTreeSet<TreeId> =
            branches.into_iter().filter_map(|branch| TreeId::new(branch).ok()).collect();
        let prune = arguments.optional_bool("prune")?.unwrap_or(false);

        let single = named.is_some();
        let deletion = Deletion::new(steps, branches, prune).map_err(|error| Refusal::Plan {
            tool: Tool::DeleteNode,
            error,
        })?;
        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(DeleteNode {
            edit: Deleting::new(tree, deletion),
            sending,
            single,
        })
    }

    pub fn edit(&self) -> &Deleting {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<NodesDeleted> for DeleteNode {
    // The single form names its step again under `id`, as it was sent.
    fn reply(&self, receipt: &NodesDeleted, landed: Landed) -> String {
        let seq = match landed {
            Landed::DryRun(seq) | Landed::Written(seq) => seq,
        };
        let introduced = IntroducedView::new(receipt.diagnostics());
        let ids: Vec<&str> = receipt.steps().iter().map(StepId::as_str).collect();

        let mut reply = json!({
            "applied": true,
            "seq": seq.value(),
            "ids": ids,
            "pruned": {"edges": receipt.pruned_edges(), "progress": receipt.pruned_marks()},
            "diagnosticsClean": introduced.clean(),
            "introducedDiagnostics": introduced.named(),
        });
        if let (true, Some(first)) = (self.single, ids.first()) {
            reply["id"] = json!(first);
        }
        WireText::new(&reply).into_string()
    }
}
