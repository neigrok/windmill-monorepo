use actions::edits::{Landed, Replies, Sending};
use actions::remove_kind::RemoveKind as Removing;
use product_roadmap::plans::remove_kind::KindRemoved;
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::IntroducedView;

// `remove_kind`: one kind, named by `id` or its alias `kindId`, taken out of a roadmap's legend.
pub struct RemoveKind {
    edit: Removing,
    sending: Sending,
}

impl RemoveKind {
    pub fn new(arguments: &Arguments<'_>) -> Result<RemoveKind, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;
        let kind = arguments.kind_handle()?;

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(RemoveKind {
            edit: Removing::new(tree, kind),
            sending,
        })
    }

    pub fn edit(&self) -> &Removing {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<KindRemoved> for RemoveKind {
    fn reply(&self, receipt: &KindRemoved, landed: Landed) -> String {
        let seq = match landed {
            Landed::DryRun(seq) | Landed::Written(seq) => seq,
        };
        let introduced = IntroducedView::new(receipt.diagnostics());

        let reply = json!({
            "applied": true,
            "seq": seq.value(),
            "id": receipt.kind().as_str(),
            "diagnosticsClean": introduced.clean(),
            "introducedDiagnostics": introduced.named(),
        });
        WireText::new(&reply).into_string()
    }
}
