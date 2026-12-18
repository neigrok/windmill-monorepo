use std::collections::BTreeSet;

use actions::edits::{Landed, Replies, Sending};
use actions::import_subgraph::ImportSubgraph as Importing;
use domain::errors::{LinksMode, PlanError};
use domain::ids::{FracKey, KindId, StepId, TreeId};
use domain::plans::import_subgraph::{Graft, GraftNode, Grafted, PrerequisiteMode};
use domain::plans::marks::MarkRequest;
use domain::plans::planned::{HueChoice, SentKind};
use domain::records::{Hue, MarkStatus};
use domain::values::{KindDescription, KindLabel, Links, StepDescription, StepIcon, StepLabel};
use serde_json::{Value, json};

use crate::arguments::{Arguments, Refusal, SentText};
use crate::catalogue::Tool;
use crate::shapes::{IntroducedView, OpensRefused, ProgressView};
use crate::wire::WireText;

// `import_subgraph`: steps, their edges and kinds upserted by id, steps tombstoned, the caller's marks carried beside.
pub struct ImportSubgraph {
    edit: Importing,
    sending: Sending,
}

impl ImportSubgraph {
    pub const MOST_KEPT_EDGES: usize = 50;
    // C++'s cap, under the endpoint's 8 MiB body limit, so an import past it is answered by name, not by a bare 413.
    pub const DESCRIPTION_BYTES: usize = 6 * 1024 * 1024;

    pub fn new(arguments: &Arguments<'_>) -> Result<ImportSubgraph, Refusal> {
        let tree = arguments.tree_id()?;
        let dry_run = arguments.optional_bool("dryRun")?;
        let expected_seq = arguments.expected_seq()?;
        let request = arguments.request_id()?;

        let Some(node_rows) = arguments.objects("nodes", usize::MAX)? else {
            return Err(Refusal::NodesMissing);
        };
        let mut nodes = Vec::with_capacity(node_rows.len());
        for (index, row) in node_rows.iter().enumerate() {
            nodes.push(ImportSubgraph::graft_node(index, row)?);
        }
        let descriptions = node_rows.iter().filter_map(|row| row.value("description"));
        let bytes: usize = descriptions.filter_map(Value::as_str).map(str::len).sum();
        if bytes > ImportSubgraph::DESCRIPTION_BYTES {
            return Err(Refusal::DescriptionBytes {
                bytes,
                cap: ImportSubgraph::DESCRIPTION_BYTES,
            });
        }

        let kind_rows = arguments.objects("kinds", usize::MAX)?.unwrap_or_default();
        let mut kinds = Vec::with_capacity(kind_rows.len());
        for row in &kind_rows {
            kinds.push(ImportSubgraph::sent_kind(row)?);
        }

        let mark_rows = arguments.objects("progress", Graft::MAX_MARKS)?.unwrap_or_default();
        let mut marks = Vec::with_capacity(mark_rows.len());
        for row in &mark_rows {
            marks.push(ImportSubgraph::mark_request(row)?);
        }

        let tombstones =
            arguments.step_ids("tombstone", Graft::MAX_TOMBSTONES)?.unwrap_or_default();
        let branches = arguments.ids("branches", Graft::MAX_BRANCHES)?.unwrap_or_default();
        // An id no tree could hold confirms no subtree, so the subtree it was meant for is named as unconfirmed.
        let branches: BTreeSet<TreeId> =
            branches.into_iter().filter_map(|branch| TreeId::new(branch).ok()).collect();
        let modes = [
            ("merge", PrerequisiteMode::Merge),
            ("replace", PrerequisiteMode::Replace),
        ];
        let mode = arguments
            .optional_one_of("prerequisiteMode", &modes)?
            .unwrap_or(PrerequisiteMode::Merge);

        let graft =
            Graft::new(nodes, kinds, marks, tombstones, branches, mode).map_err(|error| {
                Refusal::Plan {
                    tool: Tool::ImportSubgraph,
                    error,
                }
            })?;
        let sending = Sending::new(arguments.sent_but_request())
            .with_request(request)
            .with_expected_seq(expected_seq)
            .with_dry_run(dry_run.unwrap_or(false));
        Ok(ImportSubgraph {
            edit: Importing::new(tree, graft),
            sending,
        })
    }

    // One row of `nodes`: a step upserted by id, a field left out keeping what the step holds.
    pub fn graft_node(index: usize, row: &Arguments<'_>) -> Result<GraftNode, Refusal> {
        let step = row.required_step("id")?;
        let label = row.optional_string("label", None)?;
        let icon = row.optional_string("icon", None)?;

        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let color = row.optional_one_of("color", &hues)?;
        let kind = row.optional_kind("kind")?;

        let statuses = [
            ("complete", MarkStatus::Complete),
            ("none", MarkStatus::Unmarked),
        ];
        let seed_status = row.optional_one_of("seedStatus", &statuses)?;
        let order = row.optional_string("order", None)?;
        let prerequisites = row.step_ids("prerequisites", usize::MAX)?;

        if let Some(Value::Object(_)) = row.value("opens") {
            return Err(Refusal::OpensAsRead {
                path: row.path("opens"),
            });
        }
        let opens = row.opens("opens")?;
        let description = row.optional_string("description", None)?;
        let links = row.links("links")?;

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
        let (Ok(label), Ok(icon), Ok(description)) = (label, icon, description) else {
            return Err(Refusal::NodeTextsTooLong {
                step: step.as_str().to_owned(),
                texts: too_long,
            });
        };

        let mut node = GraftNode::new(step).with_hue(HueChoice::new(color, kind));
        if let Some(label) = label {
            node = node.with_label(label);
        }
        if let Some(icon) = icon {
            node = node.with_icon(icon);
        }
        if let Some(status) = seed_status {
            node = node.with_status(status);
        }
        if let Some(order) = order {
            node = node.with_order(FracKey::new(order));
        }
        if let Some(prerequisites) = prerequisites {
            node = node.with_prerequisites(prerequisites);
        }
        if let Some(opens) = opens {
            node = node.with_opens(opens);
        }
        if let Some(description) = description {
            node = node.with_description(description);
        }
        let Some(links) = links else {
            return Ok(node);
        };

        let links = Links::new(links).map_err(|error| Refusal::Plan {
            tool: Tool::ImportSubgraph,
            error: PlanError::Links {
                row: Some(index),
                mode: LinksMode::Replace,
                error,
            },
        })?;
        Ok(node.with_links(links))
    }

    // One row of `kinds`: a legend kind upserted by id, its texts within their caps.
    pub fn sent_kind(row: &Arguments<'_>) -> Result<SentKind, Refusal> {
        let kind = row.required_string("id", Some(Arguments::ID_CHARS))?;
        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let Some(hue) = row.optional_one_of("hue", &hues)? else {
            return Err(Refusal::MissingArgument {
                path: row.path("hue"),
            });
        };
        let label = row.optional_string("label", Some(KindLabel::MAX_CHARS))?;
        let description = row.optional_string("description", Some(KindDescription::MAX_CHARS))?;

        let Ok(kind) = KindId::new(kind) else {
            unreachable!(
                "a sent id of 1 to {} characters is a kind id",
                Arguments::ID_CHARS
            );
        };
        let mut sent = SentKind::new(kind, hue);
        if let Some(label) = label {
            let label = KindLabel::new(label).map_err(|error| Refusal::TextsTooLong {
                texts: vec![SentText::new(row.path("label"), error)],
            })?;
            sent = sent.with_label(label);
        }
        if let Some(description) = description {
            let description =
                KindDescription::new(description).map_err(|error| Refusal::TextsTooLong {
                    texts: vec![SentText::new(row.path("description"), error)],
                })?;
            sent = sent.with_description(description);
        }
        Ok(sent)
    }

    // One row of `progress`: the caller's own mark on a step, named by `nodeId` or the old `id`.
    pub fn mark_request(row: &Arguments<'_>) -> Result<MarkRequest, Refusal> {
        let step = match row.optional_step("nodeId")? {
            Some(step) => step,
            None => row.optional_step("id")?.ok_or_else(|| Refusal::MissingArgument {
                path: row.path("nodeId"),
            })?,
        };
        let statuses = [
            ("complete", MarkStatus::Complete),
            ("none", MarkStatus::Unmarked),
        ];
        // `active` is the C++ door's old word for no mark, still taken and never listed.
        let status = match row.value("status") {
            Some(Value::String(old)) if old == "active" => Some(MarkStatus::Unmarked),
            Some(_) | None => row.optional_one_of("status", &statuses)?,
        };
        let Some(status) = status else {
            return Err(Refusal::MissingArgument {
                path: row.path("status"),
            });
        };
        let out_of_order = row.optional_bool("outOfOrder")?.unwrap_or(false);

        MarkRequest::new(step, status, out_of_order).map_err(|error| Refusal::Plan {
            tool: Tool::ImportSubgraph,
            error,
        })
    }

    pub fn edit(&self) -> &Importing {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl Replies<Grafted> for ImportSubgraph {
    // What the graft sent and met; a dry run lists its tombstones, a landed graft its seq, diagnostics and marks.
    fn reply(&self, receipt: &Grafted, landed: Landed) -> String {
        let graft = self.edit.graft();
        let graph = receipt.graph();
        let footprint = graph.footprint();
        let ids = |steps: &[StepId]| -> Vec<String> {
            steps.iter().map(|step| step.as_str().to_owned()).collect()
        };
        let kinds: Vec<&str> = graph.kind_collisions().iter().map(KindId::as_str).collect();
        let mode = match graft.mode() {
            PrerequisiteMode::Merge => "merge",
            PrerequisiteMode::Replace => "replace",
        };
        let mut kept: Vec<Value> = footprint
            .kept()
            .iter()
            .take(ImportSubgraph::MOST_KEPT_EDGES)
            .map(|edge| json!({"from": edge.from().as_str(), "to": edge.to().as_str()}))
            .collect();
        if footprint.kept().len() > ImportSubgraph::MOST_KEPT_EDGES {
            kept.push(json!(format!(
                "and {} more — to drop the ones you do not want, re-send the node with prerequisiteMode \"replace\" \
                 and its whole prerequisites list",
                footprint.kept().len() - ImportSubgraph::MOST_KEPT_EDGES
            )));
        }

        let sent_edges: usize = graft.nodes().iter().map(|node| node.prerequisites().len()).sum();
        let mut reply = json!({
            "nodes": graft.nodes().len(),
            "edges": sent_edges,
            "kinds": graft.kinds().len(),
            "nodeCollisions": ids(graph.node_collisions()),
            "kindCollisions": kinds,
            "newNodes": graft.nodes().len() - graph.node_collisions().len(),
            "newKinds": graft.kinds().len() - graph.kind_collisions().len(),
            "prerequisiteMode": mode,
            "keptEdges": kept,
            "keptEdgeCount": footprint.kept().len(),
            "tombstoned": {"nodes": footprint.tombstoned_steps().len(), "edges": footprint.tombstoned_edges().len()},
        });
        if graft.mode() == PrerequisiteMode::Replace {
            reply["removedEdges"] = json!(footprint.replaced().len());
        }
        if let Some(repainted) = graph.repainted_steps() {
            reply["repaintedNodes"] = json!(repainted);
        }
        OpensRefused::new(graph.opens_refused(), landed).answer_onto(&mut reply);

        let seq = match landed {
            Landed::DryRun(_) => {
                reply["dryRun"] = json!(true);
                if receipt.unchanged() {
                    reply["unchanged"] = json!(true);
                }
                reply["tombstone"] = json!(ids(footprint.tombstoned_steps()));
                let skipped = receipt.marks().map(|marks| ids(marks.skipped())).unwrap_or_default();
                if !skipped.is_empty() {
                    reply["progressSkipped"] = json!(skipped);
                }
                return WireText::new(&reply).into_string();
            }
            Landed::Written(seq) => seq,
        };

        reply["graphApplied"] = json!(true);
        reply["progressApplied"] = json!(true);
        reply["imported"] = json!(true);
        reply["seq"] = json!(seq.value());
        if receipt.unchanged() {
            reply["unchanged"] = json!(true);
        }

        let introduced = IntroducedView::new(graph.diagnostics());
        reply["diagnosticsClean"] = json!(introduced.clean());
        reply["introducedDiagnostics"] = json!(introduced.named());

        if let Some(marks) = receipt.marks() {
            ProgressView::new(marks).answer_onto(&mut reply);
        }
        WireText::new(&reply).into_string()
    }
}
