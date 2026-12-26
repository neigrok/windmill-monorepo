use actions::create_node::CreateNode as Creating;
use actions::edits::{Landed, Replies, Sending};
use product_roadmap::errors::{LinksMode, PlanError};

use product_roadmap::plans::create_node::{NewNode, NodeCreated};
use product_roadmap::plans::planned::HueChoice;
use product_roadmap::records::Hue;
use product_roadmap::values::{Links, StepDescription, StepIcon, StepLabel};
use serde_json::json;
use service_mcp::arguments::Arguments;
use service_mcp::wire::WireText;

use crate::arguments::{Refusal, RoadmapArguments, SentText};
use crate::catalogue::Tool;
use crate::shapes::{IntroducedView, OpensRefused};

// `create_node`: one node, its id sent or made from its label, with the edges from its prerequisites.
pub struct CreateNode {
    edit: Creating,
    sending: Sending,
}

impl CreateNode {
    pub fn new(arguments: &Arguments<'_>) -> Result<CreateNode, Refusal> {
        let tree = arguments.tree_id()?;
        let request = arguments.request_id()?;

        let label = arguments.required_string("label", None)?;
        let id = arguments.optional_step("id")?;
        let icon = arguments.optional_string("icon", None)?;

        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let color = arguments.optional_one_of("color", &hues)?;
        let kind = arguments.optional_kind("kind")?;

        let mut prerequisites =
            arguments.step_ids("prerequisites", usize::MAX)?.unwrap_or_default();
        let parent = arguments.optional_step("parentId")?;
        prerequisites.extend(parent);

        let opens = arguments.opens("opens")?;
        let description = arguments.optional_string("description", None)?;
        let links = arguments.links("links")?;

        let mut too_long = Vec::new();
        let label = StepLabel::new(label)
            .map_err(|error| too_long.push(SentText::new("label".to_owned(), error)));
        let icon = icon.map(StepIcon::new).transpose().map_err(|error| {
            too_long.push(SentText::new("icon".to_owned(), error));
        });
        let description = description.map(StepDescription::new).transpose().map_err(|error| {
            too_long.push(SentText::new("description".to_owned(), error));
        });
        let (Ok(label), Ok(icon), Ok(description)) = (label, icon, description) else {
            return Err(Refusal::TextsTooLong { texts: too_long });
        };

        let mut node = NewNode::new(label)
            .with_hue(HueChoice::new(color, kind))
            .with_prerequisites(prerequisites);
        if let Some(id) = id {
            node = node.with_id(id);
        }
        if let Some(icon) = icon {
            node = node.with_icon(icon);
        }
        if let Some(description) = description {
            node = node.with_description(description);
        }
        if let Some(links) = links {
            let links = Links::new(links).map_err(|error| Refusal::Plan {
                tool: Tool::CreateNode,
                error: PlanError::Links {
                    row: None,
                    mode: LinksMode::Replace,
                    error,
                },
            })?;
            node = node.with_links(links);
        }
        if let Some(opens) = opens {
            node = node.with_opens(opens);
        }

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(CreateNode {
            edit: Creating::new(tree, node),
            sending,
        })
    }

    pub fn edit(&self) -> &Creating {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<NodeCreated> for CreateNode {
    fn reply(&self, receipt: &NodeCreated, landed: Landed) -> String {
        let seq = match landed {
            Landed::DryRun(seq) | Landed::Written(seq) => seq,
        };
        let introduced = IntroducedView::new(receipt.diagnostics());

        let mut reply = json!({
            "applied": true,
            "seq": seq.value(),
            "id": receipt.step().as_str(),
            "diagnosticsClean": introduced.clean(),
            "introducedDiagnostics": introduced.named(),
        });
        if let Some(kind) = receipt.kind() {
            reply["kind"] = json!(kind.as_str());
        }
        OpensRefused::new(receipt.opens_refused(), landed).answer_onto(&mut reply);
        WireText::new(&reply).into_string()
    }
}
