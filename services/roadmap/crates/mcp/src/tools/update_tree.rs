use actions::edits::{Landed, Replies, Sending};
use actions::update_tree::UpdateTree as Updating;
use product_roadmap::plans::update_tree::{TreeEdit, TreeUpdated};
use product_roadmap::values::{GuideText, TreeTitle};
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments, SentText};
use crate::catalogue::Tool;

// `update_tree`: a roadmap's title, guide or folder; a subtree's title is the label of the step that holds it.
pub struct UpdateTree {
    edit: Updating,
    sending: Sending,
}

impl UpdateTree {
    pub fn new(arguments: &Arguments<'_>) -> Result<UpdateTree, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;

        let title = arguments.optional_string("title", Some(TreeTitle::MAX_CHARS))?;
        let guide = arguments.optional_string("guide", Some(GuideText::MAX_CHARS))?;
        let folder = arguments.filing("folder")?;

        let mut too_long = Vec::new();
        let title = title.map(TreeTitle::new).transpose().map_err(|error| {
            too_long.push(SentText::new("title".to_owned(), error));
        });
        let guide = guide.map(GuideText::new).transpose().map_err(|error| {
            too_long.push(SentText::new("guide".to_owned(), error));
        });
        let (Ok(title), Ok(guide)) = (title, guide) else {
            return Err(Refusal::TextsTooLong { texts: too_long });
        };

        let change = TreeEdit::new(title, guide, folder).map_err(|error| Refusal::Plan {
            tool: Tool::UpdateTree,
            error,
        })?;
        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(UpdateTree {
            edit: Updating::new(tree, change),
            sending,
        })
    }

    pub fn edit(&self) -> &Updating {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<TreeUpdated> for UpdateTree {
    fn reply(&self, receipt: &TreeUpdated, landed: Landed) -> String {
        let seq = match landed {
            Landed::DryRun(seq) | Landed::Written(seq) => seq,
        };

        let mut reply = json!({"applied": true, "seq": seq.value()});
        if receipt.unchanged() {
            reply["unchanged"] = json!(true);
        }
        WireText::new(&reply).into_string()
    }
}
