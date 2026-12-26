use actions::edits::{Landed, Replies, Sending};
use actions::update_kind::UpdateKind as Updating;
use product_roadmap::plans::update_kind::{KindEdit, KindUpdated};
use product_roadmap::records::Hue;
use product_roadmap::values::{KindDescription, KindLabel};
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments, SentText};
use crate::catalogue::Tool;
use crate::shapes::IntroducedView;

// `update_kind`: a living kind's label, description or hue; a new hue repaints the nodes that wore the old one.
pub struct UpdateKind {
    edit: Updating,
    sending: Sending,
}

impl UpdateKind {
    pub fn new(arguments: &Arguments<'_>) -> Result<UpdateKind, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;
        let kind = arguments.kind_handle()?;

        let label = arguments.optional_string("label", Some(KindLabel::MAX_CHARS))?;
        let description =
            arguments.optional_string("description", Some(KindDescription::MAX_CHARS))?;
        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let hue = arguments.optional_one_of("hue", &hues)?;

        let mut too_long = Vec::new();
        let label = label.map(KindLabel::new).transpose().map_err(|error| {
            too_long.push(SentText::new("label".to_owned(), error));
        });
        let description = description.map(KindDescription::new).transpose().map_err(|error| {
            too_long.push(SentText::new("description".to_owned(), error));
        });
        let (Ok(label), Ok(description)) = (label, description) else {
            return Err(Refusal::TextsTooLong { texts: too_long });
        };

        let edit = KindEdit::new(kind, label, description, hue).map_err(|error| Refusal::Plan {
            tool: Tool::UpdateKind,
            error,
        })?;
        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(UpdateKind {
            edit: Updating::new(tree, edit),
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

impl Replies<KindUpdated> for UpdateKind {
    fn reply(&self, receipt: &KindUpdated, landed: Landed) -> String {
        let seq = match landed {
            Landed::DryRun(seq) | Landed::Written(seq) => seq,
        };
        let introduced = IntroducedView::new(receipt.diagnostics());

        let mut reply = json!({
            "applied": true,
            "seq": seq.value(),
            "id": receipt.kind().as_str(),
            "diagnosticsClean": introduced.clean(),
            "introducedDiagnostics": introduced.named(),
        });
        if receipt.unchanged() {
            reply["unchanged"] = json!(true);
        }
        if let Some(repainted) = receipt.repainted_steps() {
            reply["repaintedNodes"] = json!(repainted);
        }
        WireText::new(&reply).into_string()
    }
}
