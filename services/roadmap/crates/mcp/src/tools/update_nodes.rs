use actions::edits::{Landed, Replies, Sending, TreeEdit};
use actions::update_nodes::UpdateNodes as Updating;
use domain::errors::{LinksMode, PlanError};
use domain::ids::StepId;
use domain::plans::planned::HueChoice;
use domain::plans::update_nodes::{DescriptionEdit, LinksEdit, NodeEdit, NodeEdits, NodesUpdated};
use domain::records::{Hue, Link, MarkStatus};
use domain::values::{Links, StepDescription, StepIcon, StepLabel};
use serde_json::{Value, json};

use crate::arguments::{Arguments, Refusal, SentText};
use crate::catalogue::Tool;
use crate::shapes::{IntroducedView, OpensRefused, ProgressView};
use crate::wire::WireText;

// `update_nodes`: rows that edit existing steps and set the caller's own marks, the two answered apart.
pub struct UpdateNodes {
    edit: Updating,
    sending: Sending,
}

impl UpdateNodes {
    pub fn new(arguments: &Arguments<'_>) -> Result<UpdateNodes, Refusal> {
        let tree = arguments.tree_id()?;
        let dry_run = arguments.optional_bool("dryRun")?;
        let expected_seq = arguments.expected_seq()?;
        let request = arguments.request_id()?;

        let Some(rows) = arguments.objects("updates", NodeEdits::MAX_ROWS)? else {
            return Err(Refusal::MissingArgument {
                path: "updates".to_owned(),
            });
        };
        let mut edits = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            edits.push(UpdateNodes::row_edit(index, row)?);
        }
        let edits = NodeEdits::new(edits).map_err(|error| Refusal::Plan {
            tool: Tool::UpdateNodes,
            error,
        })?;

        let sending = Sending::new(arguments.sent_but_request())
            .with_request(request)
            .with_expected_seq(expected_seq)
            .with_dry_run(dry_run.unwrap_or(false));
        Ok(UpdateNodes {
            edit: Updating::new(tree, edits),
            sending,
        })
    }

    // One row of `updates`: its step, the fields it replaces or adds to, and the mark it sets.
    pub fn row_edit(index: usize, row: &Arguments<'_>) -> Result<NodeEdit, Refusal> {
        let step = row.required_step("nodeId")?;
        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();

        // A null is refused as the C++ door refuses it in a row, but in `kind` and `outOfOrder`, which leave it out.
        for field in ["label", "icon", "description", "appendDescription", "opens"] {
            if row.sent_null(field) {
                return Err(Refusal::MissingArgument {
                    path: row.path(field),
                });
            }
        }
        if row.sent_null("color") {
            return Err(Refusal::MissingOneOf {
                path: row.path("color"),
                legal: hues.iter().map(|(name, _)| *name).collect(),
            });
        }
        for field in ["links", "addLinks"] {
            if row.sent_null(field) {
                return Err(Refusal::NotAnArray {
                    path: row.path(field),
                });
            }
        }

        let label = row.optional_string("label", None)?;
        let icon = row.optional_string("icon", None)?;
        let description = row.optional_string("description", None)?;
        let appended = row.optional_string("appendDescription", None)?;
        if description.is_some() && appended.is_some() {
            return Err(Refusal::DescriptionsBoth {
                row: row.location().to_owned(),
            });
        }

        let color = row.optional_one_of("color", &hues)?;
        let kind = row.optional_kind("kind")?;
        let links = row.links("links")?;
        let added_links = row.links("addLinks")?;
        if links.is_some() && added_links.is_some() {
            return Err(Refusal::LinksBoth {
                row: row.location().to_owned(),
            });
        }
        let opens = row.opens("opens")?;

        let statuses = [
            ("complete", MarkStatus::Complete),
            ("none", MarkStatus::Unmarked),
        ];
        // `active` is the C++ door's old word for no mark, still taken and never listed.
        let status = match row.value("status") {
            Some(Value::String(old)) if old == "active" => Some(MarkStatus::Unmarked),
            Some(_) | None => row.optional_one_of("status", &statuses)?,
        };
        let out_of_order = row.optional_bool("outOfOrder")?;

        let mut too_long = Vec::new();
        let label = label.map(StepLabel::new).transpose().map_err(|error| {
            too_long.push(SentText::new("label".to_owned(), error));
        });
        let icon = icon.map(StepIcon::new).transpose().map_err(|error| {
            too_long.push(SentText::new("icon".to_owned(), error));
        });
        let description = description.map(StepDescription::new).transpose().map_err(|error| {
            too_long.push(SentText::new("description".to_owned(), error));
        });
        let appended = appended.map(StepDescription::new).transpose().map_err(|error| {
            too_long.push(SentText::new("appendDescription".to_owned(), error));
        });
        let (Ok(label), Ok(icon), Ok(description), Ok(appended)) =
            (label, icon, description, appended)
        else {
            return Err(Refusal::TextsTooLong { texts: too_long });
        };

        let checked_links = |mode: LinksMode, links: Vec<Link>| {
            Links::new(links).map_err(|error| Refusal::Plan {
                tool: Tool::UpdateNodes,
                error: PlanError::Links {
                    row: Some(index),
                    mode,
                    error,
                },
            })
        };
        let mut edit = NodeEdit::new(step).with_hue(HueChoice::new(color, kind));
        if let Some(label) = label {
            edit = edit.with_label(label);
        }
        if let Some(icon) = icon {
            edit = edit.with_icon(icon);
        }
        if let Some(description) = description {
            edit = edit.with_description(DescriptionEdit::Replace(description));
        }
        if let Some(appended) = appended {
            edit = edit.with_description(DescriptionEdit::Append(appended));
        }
        if let Some(links) = links {
            edit = edit.with_links(LinksEdit::Replace(checked_links(
                LinksMode::Replace,
                links,
            )?));
        }
        if let Some(added) = added_links {
            edit = edit.with_links(LinksEdit::Add(checked_links(LinksMode::Add, added)?));
        }
        if let Some(opens) = opens {
            edit = edit.with_opens(opens);
        }

        let marked = match (status, out_of_order) {
            (None, None) => return Ok(edit),
            (Some(status), out_of_order) => edit.with_mark(status, out_of_order.unwrap_or(false)),
            (None, Some(out_of_order)) => edit.with_mark(MarkStatus::Unmarked, out_of_order),
        };
        marked.map_err(|error| Refusal::Plan {
            tool: Tool::UpdateNodes,
            error,
        })
    }

    pub fn edit(&self) -> &Updating {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<NodesUpdated> for UpdateNodes {
    // The tree's edits by step, then a row a mark; marks refused alone, the tree landing nothing, applied nothing.
    fn reply(&self, receipt: &NodesUpdated, landed: Landed) -> String {
        let (seq, dry_run) = match landed {
            Landed::DryRun(seq) => (seq, true),
            Landed::Written(seq) => (seq, false),
        };
        let mut reply = json!({
            "treeId": self.edit.tree().text(),
            "seq": seq.value(),
            "applied": !dry_run,
            "dryRun": dry_run,
        });

        let Some(edited) = receipt.edited() else {
            if dry_run {
                return WireText::new(&reply).into_string();
            }
            if receipt.unchanged() {
                reply["unchanged"] = json!(true);
            }
            if let Some(marks) = receipt.marks() {
                ProgressView::new(marks).answer_onto(&mut reply);
                if marks.came_to_a_refusal() {
                    reply["applied"] = json!(false);
                }
            }
            return WireText::new(&reply).into_string();
        };

        let ids = |steps: &[StepId]| -> Vec<String> {
            steps.iter().map(|step| step.as_str().to_owned()).collect()
        };
        reply["changedNodeIds"] = json!(ids(edited.changed()));
        reply["unchangedNodeIds"] = json!(ids(edited.unchanged()));
        let unchanged = match dry_run {
            true => edited.lands_nothing(),
            false => receipt.unchanged(),
        };
        if unchanged {
            reply["unchanged"] = json!(true);
        }
        OpensRefused::new(edited.opens_refused(), landed).answer_onto(&mut reply);
        if dry_run {
            return WireText::new(&reply).into_string();
        }

        let introduced = IntroducedView::new(edited.diagnostics());
        reply["diagnosticsClean"] = json!(introduced.clean());
        reply["introducedDiagnostics"] = json!(introduced.named());
        if let Some(marks) = receipt.marks() {
            ProgressView::new(marks).answer_onto(&mut reply);
            if marks.came_to_a_refusal() && edited.lands_nothing() {
                reply["applied"] = json!(false);
            }
        }
        WireText::new(&reply).into_string()
    }
}
