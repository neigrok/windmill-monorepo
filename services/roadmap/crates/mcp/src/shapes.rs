use std::collections::BTreeSet;

use actions::edits::Landed;
use domain::errors::PlanRefusal;
use domain::ids::{StepId, TreeId};
use domain::plans::marks::{MarkAnswer, MarksAnswered};
use domain::plans::planned::Introduced;
use domain::reads::graph::{FollowGraph, StepState};
use domain::reads::legend::Legend;
use domain::reads::reading::TreeRead;
use domain::records::{Hue, Kind, MarkStatus, Step};
use serde_json::{Map, Value, json};

use crate::arguments::Refusal;
use crate::wire::WireText;

// How much of a tree a read answers: the fields asked for, one page of the steps matched, under the read limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeField {
    Id,
    Label,
    Icon,
    Color,
    Kind,
    Order,
    Prerequisites,
    Status,
    SeedStatus,
    State,
    Summary,
    Description,
    Links,
    Opens,
    Subtree,
    Url,
}

impl NodeField {
    pub fn all() -> [NodeField; 16] {
        [
            NodeField::Id,
            NodeField::Label,
            NodeField::Icon,
            NodeField::Color,
            NodeField::Kind,
            NodeField::Order,
            NodeField::Prerequisites,
            NodeField::Status,
            NodeField::SeedStatus,
            NodeField::State,
            NodeField::Summary,
            NodeField::Description,
            NodeField::Links,
            NodeField::Opens,
            NodeField::Subtree,
            NodeField::Url,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            NodeField::Id => "id",
            NodeField::Label => "label",
            NodeField::Icon => "icon",
            NodeField::Color => "color",
            NodeField::Kind => "kind",
            NodeField::Order => "order",
            NodeField::Prerequisites => "prerequisites",
            NodeField::Status => "status",
            NodeField::SeedStatus => "seedStatus",
            NodeField::State => "state",
            NodeField::Summary => "summary",
            NodeField::Description => "description",
            NodeField::Links => "links",
            NodeField::Opens => "opens",
            NodeField::Subtree => "subtree",
            NodeField::Url => "url",
        }
    }

    pub fn vocabulary() -> [(&'static str, NodeField); 16] {
        NodeField::all().map(|field| (field.name(), field))
    }

    pub fn names() -> Vec<&'static str> {
        NodeField::all().into_iter().map(NodeField::name).collect()
    }

    // What a node holds under the field, as `NodeView::shown` writes it.
    pub fn schema(self) -> Value {
        let hues: Vec<&str> = Hue::palette().into_iter().map(Hue::name).collect();
        let tree_state = json!({"type": "string", "enum": ["complete", "open"]});

        match self {
            NodeField::Id
            | NodeField::Label
            | NodeField::Icon
            | NodeField::Kind
            | NodeField::Order
            | NodeField::Summary
            | NodeField::Description
            | NodeField::Url => json!({"type": "string"}),
            NodeField::Color => json!({"type": "string", "enum": hues}),
            NodeField::Prerequisites => json!({"type": "array", "items": {"type": "string"}}),
            NodeField::Status | NodeField::SeedStatus => {
                json!({"type": "string", "enum": ["complete", "none"]})
            }
            NodeField::State => {
                json!({"type": "string", "enum": ["locked", "available", "complete"]})
            }
            NodeField::Links => json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"url": {"type": "string"}, "label": {"type": "string"}},
                    "required": ["url"],
                    "additionalProperties": false,
                },
            }),
            NodeField::Opens => json!({
                "type": "object",
                "properties": {"treeId": {"type": "string"}, "title": {"type": "string"}, "state": tree_state},
                "required": ["treeId", "title", "state"],
                "additionalProperties": false,
            }),
            NodeField::Subtree => json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "done": {"type": "integer"},
                    "total": {"type": "integer"},
                    "state": tree_state,
                },
                "required": ["id"],
                "additionalProperties": false,
            }),
        }
    }

    pub fn found_by_default() -> BTreeSet<NodeField> {
        BTreeSet::from([NodeField::Id, NodeField::Label, NodeField::Color])
    }

    pub fn got_by_default() -> BTreeSet<NodeField> {
        BTreeSet::from([
            NodeField::Id,
            NodeField::Label,
            NodeField::Color,
            NodeField::Prerequisites,
        ])
    }

    // A read of the whole tree also shows which steps own a subtree, so an agent drills down without a search.
    pub fn read_by_default() -> BTreeSet<NodeField> {
        BTreeSet::from([
            NodeField::Id,
            NodeField::Label,
            NodeField::Color,
            NodeField::Prerequisites,
            NodeField::Subtree,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KindField {
    Id,
    Hue,
    Label,
    Description,
}

impl KindField {
    pub fn all() -> [KindField; 4] {
        [
            KindField::Id,
            KindField::Hue,
            KindField::Label,
            KindField::Description,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            KindField::Id => "id",
            KindField::Hue => "hue",
            KindField::Label => "label",
            KindField::Description => "description",
        }
    }

    pub fn vocabulary() -> [(&'static str, KindField); 4] {
        KindField::all().map(|field| (field.name(), field))
    }

    pub fn names() -> Vec<&'static str> {
        KindField::all().into_iter().map(KindField::name).collect()
    }

    pub fn by_default() -> BTreeSet<KindField> {
        BTreeSet::from([KindField::Id, KindField::Hue, KindField::Label])
    }

    pub fn shown(kind: &Kind, fields: &BTreeSet<KindField>) -> Value {
        let mut shown = Map::new();
        for &field in fields {
            let value = match field {
                KindField::Id => json!(kind.id().as_str()),
                KindField::Hue => json!(kind.hue().name()),
                KindField::Label => json!(kind.label()),
                KindField::Description => json!(kind.description()),
            };
            shown.insert(field.name().to_owned(), value);
        }
        Value::Object(shown)
    }

    // One legend kind as `shown` writes it, whichever fields were asked for.
    pub fn schema() -> Value {
        let hues: Vec<&str> = Hue::palette().into_iter().map(Hue::name).collect();

        json!({
            "type": "object",
            "properties": {
                "id": {"type": "string"},
                "hue": {"type": "string", "enum": hues},
                "label": {"type": "string"},
                "description": {"type": "string"},
            },
            "additionalProperties": false,
        })
    }
}

// `cleared` lets a browser's reconcile tell "cleared" from "never marked"; an agent has no use for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProgressField {
    Completed,
    Cleared,
    OutOfOrder,
}

impl ProgressField {
    pub fn all() -> [ProgressField; 3] {
        [
            ProgressField::Completed,
            ProgressField::Cleared,
            ProgressField::OutOfOrder,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            ProgressField::Completed => "completed",
            ProgressField::Cleared => "cleared",
            ProgressField::OutOfOrder => "outOfOrder",
        }
    }

    pub fn vocabulary() -> [(&'static str, ProgressField); 3] {
        ProgressField::all().map(|field| (field.name(), field))
    }

    pub fn names() -> Vec<&'static str> {
        ProgressField::all().into_iter().map(ProgressField::name).collect()
    }

    pub fn by_default() -> BTreeSet<ProgressField> {
        BTreeSet::from([ProgressField::Completed, ProgressField::OutOfOrder])
    }
}

// Where the app opens a tree and its steps: the owner's in the app, anyone else's on its share page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppOrigin(String);

impl AppOrigin {
    pub fn new(origin: &str) -> AppOrigin {
        AppOrigin(origin.trim_end_matches('/').to_owned())
    }

    pub fn tree_url(&self, tree: TreeId, owned: bool) -> String {
        match owned {
            true => format!("{}/#/app/{}", self.0, tree.text()),
            false => format!("{}/t/{}", self.0, tree.text()),
        }
    }

    // The step's id as encodeURIComponent writes it, which the web's router decodes.
    pub fn step_url(&self, tree: TreeId, owned: bool, step: &StepId) -> String {
        let mut encoded = String::new();
        for byte in step.as_str().bytes() {
            match byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                true => encoded.push(char::from(byte)),
                false => encoded.push_str(&format!("%{byte:02X}")),
            }
        }

        let separator = match owned {
            true => "?",
            false => "#?",
        };
        format!("{}{separator}step={encoded}", self.tree_url(tree, owned))
    }
}

// One page of a node read: `[begin, end)` of the matches, with the cursor of the next page where one follows.
pub struct NodePage {
    begin: usize,
    end: usize,
    next_cursor: Option<String>,
}

impl NodePage {
    pub const DEFAULT_LIMIT: usize = 200;
    pub const MAX_LIMIT: usize = 1000;
    pub const BYTE_BUDGET: usize = 4 * 1024 * 1024;

    pub fn new(matches: &[&Step], limit: usize, cursor: Option<&str>) -> Result<NodePage, Refusal> {
        let begin = match cursor {
            None => 0,
            Some(cursor) => {
                let Some(found) = matches.iter().position(|step| step.id().as_str() == cursor)
                else {
                    return Err(Refusal::CursorUnknown {
                        cursor: cursor.to_owned(),
                    });
                };
                found + 1
            }
        };

        let end = (begin + limit).min(matches.len());
        let next_cursor = match end < matches.len() {
            true => Some(matches[end - 1].id().as_str().to_owned()),
            false => None,
        };
        Ok(NodePage {
            begin,
            end,
            next_cursor,
        })
    }

    pub fn begin(&self) -> usize {
        self.begin
    }

    // A page showing descriptions ends past the byte budget, the crossing node kept, and says how many bytes it holds.
    pub fn shown(&self, matches: &[&Step], nodes: &NodeView<'_>) -> ShownPage {
        let budgeted = nodes.fields.contains(&NodeField::Description);
        let mut shown = Vec::new();
        let mut bytes = 0;
        for (index, step) in matches.iter().enumerate().take(self.end).skip(self.begin) {
            let node = nodes.shown(step);
            if budgeted {
                bytes += WireText::new(&node).len();
            }
            shown.push(node);

            if budgeted && bytes > Self::BYTE_BUDGET && index + 1 < self.end {
                let next_cursor = step.id().as_str().to_owned();
                return ShownPage::new(shown, Some(next_cursor), Some(bytes));
            }
        }

        ShownPage::new(shown, self.next_cursor.clone(), None)
    }
}

// The nodes one page shows, the cursor of the next page where one follows, and the page's bytes where the budget ended it.
#[derive(Debug, PartialEq)]
pub struct ShownPage {
    nodes: Vec<Value>,
    next_cursor: Option<String>,
    bytes: Option<usize>,
}

impl ShownPage {
    pub fn new(nodes: Vec<Value>, next_cursor: Option<String>, bytes: Option<usize>) -> ShownPage {
        ShownPage {
            nodes,
            next_cursor,
            bytes,
        }
    }

    pub fn next_cursor(&self) -> Option<&str> {
        self.next_cursor.as_deref()
    }

    pub fn bytes(&self) -> Option<usize> {
        self.bytes
    }

    pub fn into_nodes(self) -> Vec<Value> {
        self.nodes
    }
}

// The steps of one read as the fields asked show them, each part derived over the whole tree once.
pub struct NodeView<'a> {
    read: &'a TreeRead,
    graph: &'a FollowGraph<'a>,
    fields: BTreeSet<NodeField>,
    origin: &'a AppOrigin,
    legend: Legend<'a>,
}

impl<'a> NodeView<'a> {
    pub const SUMMARY_CHARS: usize = 200;

    pub fn new(
        read: &'a TreeRead,
        graph: &'a FollowGraph<'a>,
        fields: BTreeSet<NodeField>,
        origin: &'a AppOrigin,
    ) -> NodeView<'a> {
        NodeView {
            read,
            graph,
            fields,
            origin,
            legend: Legend::new(read.roadmap()),
        }
    }

    // One node as `shown` writes it: each field asked for where it holds something, `outOfOrder` beside its `status`.
    pub fn schema() -> Value {
        let mut properties: Map<String, Value> = NodeField::all()
            .into_iter()
            .map(|field| (field.name().to_owned(), field.schema()))
            .collect();
        properties.insert("outOfOrder".to_owned(), json!({"type": "boolean"}));

        json!({"type": "object", "properties": properties, "additionalProperties": false})
    }

    pub fn shown(&self, step: &Step) -> Value {
        let mut node = Map::new();
        for field in &self.fields {
            let shown = match field {
                NodeField::Id => Some(json!(step.id().as_str())),
                NodeField::Label => Some(json!(step.label())),
                NodeField::Icon => Some(json!(step.icon())),
                NodeField::Color => Some(json!(step.color().name())),
                NodeField::Kind => {
                    self.legend.owner(step.color()).map(|kind| json!(kind.id().as_str()))
                }
                NodeField::Order => step.ord().map(|ord| json!(ord.as_str())),
                NodeField::Prerequisites => {
                    let followed = self.graph.followed(step.id());
                    let ids: Vec<&str> =
                        followed.iter().map(|followed| followed.step().id().as_str()).collect();
                    Some(json!(ids))
                }
                NodeField::Status => {
                    let mark = self.read.mark(step.id());
                    if mark.is_some_and(|mark| mark.is_complete() && mark.out_of_order()) {
                        node.insert("outOfOrder".to_owned(), json!(true));
                    }
                    match mark.is_some_and(|mark| mark.is_complete()) {
                        true => Some(json!("complete")),
                        false => Some(json!("none")),
                    }
                }
                NodeField::SeedStatus => step.status().map(|status| match status {
                    MarkStatus::Complete => json!("complete"),
                    MarkStatus::Unmarked => json!("none"),
                }),
                NodeField::State => self.graph.state(step.id()).map(|state| match state {
                    StepState::Locked => json!("locked"),
                    StepState::Available => json!("available"),
                    StepState::Complete => json!("complete"),
                }),
                NodeField::Summary => {
                    self.summary(step.description()).map(|summary| json!(summary))
                }
                NodeField::Description => {
                    (!step.description().is_empty()).then(|| json!(step.description()))
                }
                NodeField::Links => {
                    let links: Vec<Value> = step
                        .links()
                        .iter()
                        .map(|link| match link.label().is_empty() {
                            true => json!({"url": link.url()}),
                            false => json!({"url": link.url(), "label": link.label()}),
                        })
                        .collect();
                    (!links.is_empty()).then(|| json!(links))
                }
                NodeField::Opens => self.opens(step.id()),
                NodeField::Subtree => self.subtree(step.id()),
                NodeField::Url => Some(json!(self.origin.step_url(
                    self.read.tree(),
                    self.read.is_owned(),
                    step.id()
                ))),
            };

            let Some(shown) = shown else {
                continue;
            };
            node.insert(field.name().to_owned(), shown);
        }
        Value::Object(node)
    }

    // What a step opens, where the read lets its caller see it.
    pub fn opens(&self, step: &StepId) -> Option<Value> {
        let opened = self.read.opens(step)?;

        let state = match opened.is_complete() {
            true => "complete",
            false => "open",
        };
        Some(json!({
            "treeId": opened.tree().text(),
            "title": opened.title(),
            "state": state,
        }))
    }

    // The subtree a step owns, with its owner's counts where her trees were followed.
    pub fn subtree(&self, step: &StepId) -> Option<Value> {
        let subtree = self.read.subtree(step)?;

        let Some(counts) = subtree.counts() else {
            return Some(json!({"id": subtree.tree().text()}));
        };
        let state = match counts.is_complete() {
            true => "complete",
            false => "open",
        };
        Some(json!({
            "id": subtree.tree().text(),
            "done": counts.done(),
            "total": counts.total(),
            "state": state,
        }))
    }

    // The description's first code points, never splitting a grapheme, cut back to a word in its back half.
    pub fn summary(&self, description: &str) -> Option<String> {
        if description.is_empty() {
            return None;
        }
        let Some((mut cut, _)) = description.char_indices().nth(Self::SUMMARY_CHARS) else {
            return Some(description.to_owned());
        };

        let joins = |character: char| {
            ('\u{300}'..='\u{36f}').contains(&character)
                || ('\u{fe00}'..='\u{fe0f}').contains(&character)
                || character == '\u{200d}'
        };
        while cut > 0 {
            let after = description[cut..].chars().next().unwrap_or(' ');
            let before = description[..cut].chars().next_back().unwrap_or(' ');
            if !joins(after) && before != '\u{200d}' {
                break;
            }
            cut -= before.len_utf8();
        }

        let mut head = &description[..cut];
        let halfway =
            head.char_indices().nth(Self::SUMMARY_CHARS / 2).map_or(head.len(), |(at, _)| at);
        if let Some(space) = head.rfind([' ', '\n', '\t']).filter(|&space| space > halfway) {
            head = &head[..space];
        }
        Some(format!("{head}\u{2026}"))
    }
}

// What an edit introduced to its tree's graph, as a receipt names it: at most five, then how many more (§7.3).
pub struct IntroducedView<'a> {
    introduced: &'a Introduced,
}

impl<'a> IntroducedView<'a> {
    pub const MOST_NAMED: usize = 5;

    pub fn new(introduced: &'a Introduced) -> IntroducedView<'a> {
        IntroducedView { introduced }
    }

    // Cycles, dangling edges, self-edges, then the loops of trees an edit's pointers closed, each in one sentence.
    pub fn named(&self) -> Vec<String> {
        let quoted = |step: &StepId| format!("\"{}\"", step.as_str());
        let problems = self.introduced.problems();
        let loops = self.introduced.tree_loops();

        let mut named = Vec::new();
        for cycle in problems.cycles() {
            let members: Vec<String> = cycle.iter().map(quoted).collect();
            named.push(format!("cycle among {}", members.join(", ")));
        }
        for edge in problems.missing_edges() {
            named.push(format!(
                "dangling edge {} -> {}",
                quoted(edge.from()),
                quoted(edge.to())
            ));
        }
        for edge in problems.self_edges() {
            named.push(format!("self-edge on {}", quoted(edge.from())));
        }
        for tree_loop in loops.entries() {
            let path: Vec<String> =
                tree_loop.path().iter().map(|tree| format!("\"{}\"", tree.text())).collect();
            let omitted = match tree_loop.path_omitted() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            named.push(format!(
                "loop of trees from {} through {}{omitted}",
                quoted(tree_loop.step()),
                path.join(" -> ")
            ));
        }

        let all = named.len() + loops.omitted();
        named.truncate(Self::MOST_NAMED);
        if all > Self::MOST_NAMED {
            named.push(format!(
                "and {} more — get_diagnostics lists the first of each kind and counts the rest",
                all - Self::MOST_NAMED
            ));
        }
        named
    }

    pub fn clean(&self) -> bool {
        self.introduced.clean()
    }
}

// The steps asked to open a roadmap that own a subtree, so kept what they open; a dry run's sentence says none applied.
pub struct OpensRefused<'a> {
    steps: &'a [StepId],
    landed: Landed,
}

impl<'a> OpensRefused<'a> {
    pub const APPLIED: &str = "Some steps own a subtree, which each opens whatever its opens holds: their opens was \
        left as it was and the rest of the call applied — those ids are listed in opensRefused. To open another \
        roadmap from this tree, set opens on a step that owns no subtree.";
    pub const PREVIEWED: &str = "Some steps own a subtree, which each opens whatever its opens holds: their opens \
        would be left as it is — those ids are listed in opensRefused. This dry run applied nothing. To open another \
        roadmap from this tree, set opens on a step that owns no subtree.";

    pub fn new(steps: &'a [StepId], landed: Landed) -> OpensRefused<'a> {
        OpensRefused { steps, landed }
    }

    pub fn answer_onto(&self, reply: &mut Value) {
        if self.steps.is_empty() {
            return;
        }

        let refused: Vec<&str> = self.steps.iter().map(StepId::as_str).collect();
        reply["opensRefused"] = json!(refused);
        reply["opensError"] = match self.landed {
            Landed::DryRun(_) => json!(OpensRefused::PREVIEWED),
            Landed::Written(_) => json!(OpensRefused::APPLIED),
        };
    }
}

// An edit's marks as its receipt answers them: a row each, the ids skipped or refused, each shortfall in progressError.
pub struct ProgressView<'a> {
    marks: &'a MarksAnswered,
}

impl<'a> ProgressView<'a> {
    pub const SKIPPED: &str = "Some requested progress names nodes absent after the graft; those ids are listed in progressSkipped.";
    pub const REFUSED: &str = "Some requested progress marks nodes that open a tree, which take no mark of their own \
        — each is complete when the tree it opens is; those ids are listed in progressRefused.";

    pub fn new(marks: &'a MarksAnswered) -> ProgressView<'a> {
        ProgressView { marks }
    }

    pub fn answer_onto(&self, reply: &mut Value) {
        let rows: Vec<Value> = self.marks.rows().iter().map(ProgressView::row).collect();
        reply["progress"] = Value::Array(rows);

        let skipped: Vec<&str> = self.marks.skipped().iter().map(StepId::as_str).collect();
        let refused: Vec<&str> = self.marks.refused().into_iter().map(StepId::as_str).collect();
        let mut shortfalls = Vec::new();
        if !skipped.is_empty() {
            reply["progressSkipped"] = json!(skipped);
            shortfalls.push(ProgressView::SKIPPED);
        }
        if !refused.is_empty() {
            reply["progressRefused"] = json!(refused);
            shortfalls.push(ProgressView::REFUSED);
        }
        if !shortfalls.is_empty() {
            reply["progressApplied"] = json!(false);
            reply["progressError"] = json!(shortfalls.join(" "));
        }
    }

    pub fn row(answer: &MarkAnswer) -> Value {
        match answer {
            MarkAnswer::Marked {
                step,
                status,
                prerequisites_met,
                acknowledged,
                unchanged,
            } => {
                let status = match status {
                    MarkStatus::Complete => "complete",
                    MarkStatus::Unmarked => "none",
                };
                let mut row = json!({
                    "nodeId": step.as_str(),
                    "status": status,
                    "prerequisitesMet": prerequisites_met,
                });
                if *acknowledged {
                    row["acknowledged"] = json!(true);
                }
                if *unchanged {
                    row["unchanged"] = json!(true);
                }
                row
            }
            MarkAnswer::Refused { step, refusal } => {
                let refused = match refusal {
                    PlanRefusal::OpensATree { .. } => format!(
                        "\"{}\" opens a tree: it is complete when that tree is and takes no mark of its own — mark \
                         the steps of the tree it opens",
                        step.as_str()
                    ),
                    PlanRefusal::ShowsOwnersProgress { .. } => format!(
                        "\"{}\" owns a subtree: it shows its owner's progress on that subtree and takes no mark of \
                         its own",
                        step.as_str()
                    ),
                    PlanRefusal::Rule(_)
                    | PlanRefusal::StepGone { .. }
                    | PlanRefusal::BranchUnconfirmed { .. }
                    | PlanRefusal::OwnsASubtree { .. } => refusal.to_string(),
                };
                json!({"nodeId": step.as_str(), "refused": refused})
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use domain::account::Account;
    use domain::ids::{AccountId, FracKey, TreeSeq};
    use domain::plans::planned::{Caller, Grant};
    use domain::records::{Meta, Tree};
    use domain::roadmap::Roadmap;
    use domain::time::RecordStamp;

    use super::*;

    // John Doe's own roadmap, holding these steps in the order given.
    fn read(steps: Vec<Step>) -> TreeRead {
        let home = TreeId::new("t_0000000000000001").unwrap();
        let ordered = steps
            .into_iter()
            .enumerate()
            .map(|(index, step)| step.with_ord(FracKey::new(&format!("a{index}"))))
            .collect();
        let meta = Meta::new("Home".to_owned());
        let roadmap =
            Roadmap::new(home, Some(meta), ordered, vec![], vec![], vec![], vec![]).unwrap();
        let account = Account::new(
            AccountId::new("john-doe"),
            vec![Tree::new(home, None)],
            vec![roadmap],
        )
        .unwrap();
        let owner = Caller::new(AccountId::new("john-doe"), &[Grant::Read]);

        TreeRead::new(account, &owner, home, TreeSeq::new(1)).unwrap()
    }

    // A step with nothing but its id, so a page's nodes differ only where a test sets them apart.
    fn task(id: &str) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
    }

    #[test]
    fn a_summary_is_cut_at_200_code_points_back_to_a_word_and_never_inside_a_grapheme() {
        let read = read(vec![]);
        let graph = read.graph();
        let origin = AppOrigin::new("https://app.example");
        let nodes = NodeView::new(&read, &graph, NodeField::found_by_default(), &origin);

        let words = "Big task ".repeat(28);
        let accented = format!("{}\u{301}", "a".repeat(200));
        let summaries = [
            nodes.summary(""),
            nodes.summary("Small task"),
            nodes.summary(&words),
            nodes.summary(&"x".repeat(300)),
            nodes.summary(&accented),
        ];

        assert_eq!(
            summaries,
            [
                None,
                Some("Small task".to_owned()),
                Some(format!("{}\u{2026}", ["Big task"; 22].join(" "))),
                Some(format!("{}\u{2026}", "x".repeat(200))),
                Some(format!("{}\u{2026}", "a".repeat(199))),
            ]
        );
    }

    #[test]
    fn a_page_ends_at_its_limit_or_past_the_byte_budget_naming_where_the_next_begins() {
        let origin = AppOrigin::new("https://app.example");

        let short = read(["Task 1", "Task 2", "Task 3", "Task 4", "Task 5"].map(task).to_vec());
        let short_graph = short.graph();
        let short_matches: Vec<&Step> = short_graph.steps().to_vec();
        let ids = NodeView::new(
            &short,
            &short_graph,
            BTreeSet::from([NodeField::Id]),
            &origin,
        );
        let first = NodePage::new(&short_matches, 2, None).unwrap().shown(&short_matches, &ids);
        let last =
            NodePage::new(&short_matches, 2, Some("Task 4")).unwrap().shown(&short_matches, &ids);
        let unknown = NodePage::new(&short_matches, 2, Some("Absent task")).err();

        let description = "x".repeat(1_500_000);
        let described = ["Task 1", "Task 2", "Task 3", "Task 4"]
            .map(|id| task(id).with_description(description.clone()));
        let large = read(described.to_vec());
        let large_graph = large.graph();
        let large_matches: Vec<&Step> = large_graph.steps().to_vec();
        let with_descriptions = BTreeSet::from([NodeField::Id, NodeField::Description]);
        let budgeted_view = NodeView::new(&large, &large_graph, with_descriptions, &origin);
        let unbudgeted_view = NodeView::new(
            &large,
            &large_graph,
            BTreeSet::from([NodeField::Id]),
            &origin,
        );
        let budgeted =
            NodePage::new(&large_matches, 200, None).unwrap().shown(&large_matches, &budgeted_view);
        let unbudgeted = NodePage::new(&large_matches, 200, None)
            .unwrap()
            .shown(&large_matches, &unbudgeted_view);

        assert_eq!(
            first,
            ShownPage::new(
                vec![json!({"id": "Task 1"}), json!({"id": "Task 2"})],
                Some("Task 2".to_owned()),
                None
            )
        );
        assert_eq!(
            last,
            ShownPage::new(vec![json!({"id": "Task 5"})], None, None)
        );
        assert_eq!(
            unknown,
            Some(Refusal::CursorUnknown {
                cursor: "Absent task".to_owned()
            })
        );
        assert_eq!(
            budgeted,
            ShownPage::new(
                ["Task 1", "Task 2", "Task 3"]
                    .map(|id| json!({"id": id, "description": description}))
                    .to_vec(),
                Some("Task 3".to_owned()),
                Some(4_500_096)
            )
        );
        assert_eq!(
            unbudgeted,
            ShownPage::new(
                ["Task 1", "Task 2", "Task 3", "Task 4"].map(|id| json!({"id": id})).to_vec(),
                None,
                None
            )
        );
    }

    #[test]
    fn the_owner_is_linked_into_the_app_and_anyone_else_to_the_share_page_with_the_step_encoded() {
        let origin = AppOrigin::new("https://app.example/");
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let step = StepId::new("Big (task)/1?é~").unwrap();

        let urls = [
            origin.tree_url(tree, true),
            origin.tree_url(tree, false),
            origin.step_url(tree, true, &step),
            origin.step_url(tree, false, &step),
        ];

        assert_eq!(
            urls,
            [
                "https://app.example/#/app/t_0000000000000001",
                "https://app.example/t/t_0000000000000001",
                "https://app.example/#/app/t_0000000000000001?step=Big%20(task)%2F1%3F%C3%A9~",
                "https://app.example/t/t_0000000000000001#?step=Big%20(task)%2F1%3F%C3%A9~",
            ]
        );
    }

    #[test]
    fn a_refused_opens_says_the_rest_applied_when_written_and_nothing_applied_on_a_dry_run() {
        let steps = [StepId::new("big-task").unwrap()];

        let mut written = json!({"seq": 2});
        OpensRefused::new(&steps, Landed::Written(TreeSeq::new(2))).answer_onto(&mut written);
        let mut previewed = json!({"dryRun": true});
        OpensRefused::new(&steps, Landed::DryRun(TreeSeq::new(1))).answer_onto(&mut previewed);
        let mut untouched = json!({"seq": 2});
        OpensRefused::new(&[], Landed::Written(TreeSeq::new(2))).answer_onto(&mut untouched);

        assert_eq!(
            written,
            json!({
                "opensError": "Some steps own a subtree, which each opens whatever its opens holds: their opens was \
                    left as it was and the rest of the call applied — those ids are listed in opensRefused. To open \
                    another roadmap from this tree, set opens on a step that owns no subtree.",
                "opensRefused": ["big-task"],
                "seq": 2,
            })
        );
        assert_eq!(
            previewed,
            json!({
                "dryRun": true,
                "opensError": "Some steps own a subtree, which each opens whatever its opens holds: their opens \
                    would be left as it is — those ids are listed in opensRefused. This dry run applied nothing. To \
                    open another roadmap from this tree, set opens on a step that owns no subtree.",
                "opensRefused": ["big-task"],
            })
        );
        assert_eq!(untouched, json!({"seq": 2}));
    }
}
