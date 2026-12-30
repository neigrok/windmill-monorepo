use actions::add_kind::AddKind as Adding;
use actions::edits::{Landed, Replies, Sending};
use product_roadmap::plans::add_kind::KindAdded;
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments};
use crate::shapes::IntroducedView;

// `add_kind`: one kind added to a roadmap's legend, its id and hue required.
pub struct AddKind {
    edit: Adding,
    sending: Sending,
}

impl AddKind {
    pub fn new(arguments: &Arguments<'_>) -> Result<AddKind, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;
        let kind = arguments.sent_kind()?;

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(AddKind {
            edit: Adding::new(tree, kind),
            sending,
        })
    }

    pub fn edit(&self) -> &Adding {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<KindAdded> for AddKind {
    fn reply(&self, receipt: &KindAdded, landed: Landed) -> String {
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
