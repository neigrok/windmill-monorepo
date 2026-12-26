use actions::delete_tree::DeleteTree as Deleting;
use actions::edits::{Landed, Replies, Sending, TreeEdit};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::plans::delete_tree::RoadmapRemoval;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments};

// `delete_tree`: a root roadmap with every subtree under it and the steps of the caller's roadmaps that open them.
pub struct DeleteTree {
    edit: Deleting,
    sending: Sending,
}

impl DeleteTree {
    pub fn new(arguments: &Arguments<'_>) -> Result<DeleteTree, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(DeleteTree {
            edit: Deleting::new(tree),
            sending,
        })
    }

    pub fn edit(&self) -> &Deleting {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<RoadmapRemoval> for DeleteTree {
    fn reply(&self, receipt: &RoadmapRemoval, _landed: Landed) -> String {
        let removed: Vec<Value> = receipt
            .removed()
            .iter()
            .map(|(tree, steps): (&TreeId, &Vec<StepId>)| {
                let steps: Vec<&str> = steps.iter().map(StepId::as_str).collect();
                json!({"treeId": tree.text(), "nodeIds": steps})
            })
            .collect();

        let reply = json!({
            "deleted": true,
            "id": self.edit.tree().text(),
            "branch": {"subtrees": receipt.subtrees(), "steps": receipt.steps()},
            "removed": removed,
        });
        WireText::new(&reply).into_string()
    }
}
