use actions::change_edges::ChangeEdges as EdgeEdit;
use actions::edits::{Landed, Replies, Sending, TreeEdit};
use product_roadmap::plans::change_edges::{EdgeChanges, EdgesChanged};
use product_roadmap::records::EdgeKey;
use serde_json::{Value, json};
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::catalogue::Tool;
use crate::shapes::IntroducedView;

// `change_edges`: the edges added and removed in one call, and the count it found already as asked.
pub struct ChangeEdges {
    edit: EdgeEdit,
    sending: Sending,
}

impl ChangeEdges {
    pub fn new(arguments: &Arguments<'_>) -> Result<ChangeEdges, Refusal> {
        let tree = arguments.tree_id()?;
        let dry_run = arguments.optional_bool("dryRun")?;
        let expected_seq = arguments.expected_seq()?;
        let request = arguments.request_id()?;

        let add_rows = arguments.objects("add", EdgeChanges::MAX_EDGES)?.unwrap_or_default();
        let mut add = Vec::with_capacity(add_rows.len());
        for row in &add_rows {
            add.push(EdgeKey::new(
                row.required_step("from")?,
                row.required_step("to")?,
            ));
        }

        let remove_rows = arguments.objects("remove", EdgeChanges::MAX_EDGES)?.unwrap_or_default();
        let mut remove = Vec::with_capacity(remove_rows.len());
        for row in &remove_rows {
            remove.push(EdgeKey::new(
                row.required_step("from")?,
                row.required_step("to")?,
            ));
        }

        let changes = EdgeChanges::new(add, remove).map_err(|error| Refusal::Plan {
            tool: Tool::ChangeEdges,
            error,
        })?;

        let sending = Sending::new(arguments.sent_but_request())
            .with_request(request)
            .with_expected_seq(expected_seq)
            .with_dry_run(dry_run.unwrap_or(false));
        Ok(ChangeEdges {
            edit: EdgeEdit::new(tree, changes),
            sending,
        })
    }

    pub fn edit(&self) -> &EdgeEdit {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<EdgesChanged> for ChangeEdges {
    // A dry run answers what the call would change; diagnostics come with what lands.
    fn reply(&self, receipt: &EdgesChanged, landed: Landed) -> String {
        let edges = |edges: &[EdgeKey]| -> Vec<Value> {
            let rows = edges
                .iter()
                .map(|edge| json!({"from": edge.from().as_str(), "to": edge.to().as_str()}));
            rows.collect()
        };
        let (seq, dry_run) = match landed {
            Landed::DryRun(seq) => (seq, true),
            Landed::Written(seq) => (seq, false),
        };

        let mut reply = json!({
            "treeId": self.edit.tree().text(),
            "seq": seq.value(),
            "applied": !dry_run,
            "dryRun": dry_run,
            "addedEdges": edges(receipt.added()),
            "removedEdges": edges(receipt.removed()),
            "unchangedEdges": receipt.unchanged_edges(),
        });
        if receipt.lands_nothing() {
            reply["unchanged"] = json!(true);
        }
        if !dry_run {
            let introduced = IntroducedView::new(receipt.diagnostics());
            reply["diagnosticsClean"] = json!(introduced.clean());
            reply["introducedDiagnostics"] = json!(introduced.named());
        }
        WireText::new(&reply).into_string()
    }
}
