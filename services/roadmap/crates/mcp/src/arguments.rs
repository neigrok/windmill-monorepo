use std::collections::BTreeSet;
use std::fmt;

use actions::errors::{EditPart, PartList, Resend, SubtreeRefused};
use domain::errors::{
    Capacity, EdgeList, LinksError, LinksMode, PlanError, PlanRefusal, Refusal as RuleRefusal,
    RootWrite, RowList, TextError, Unnamed,
};
use domain::ids::{FolderId, KindId, RequestId, StepId, TreeId, TreeSeq};
use domain::intent::MetaRegister;
use domain::plans::delete_node::Deletion;
use domain::plans::planned::{BornLegend, Filing, Grant, SentKind};
use domain::plans::pointers::Opens;
use domain::records::{Hue, Link};
use domain::roadmap::Roadmap;
use domain::values::{KindDescription, KindLabel, Links};
use serde_json::{Map, Value};

use crate::catalogue::Tool;
use crate::tools::list_trees::ListTrees;

// Every refusal a call meets, worded here alone from the values that decided it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoSuchTool,
    NotGranted {
        grant: Grant,
    },
    UnknownArgument {
        path: String,
        holder: Option<String>,
        declared: Vec<String>,
    },
    NotAnObject {
        given: &'static str,
    },
    MissingTreeId,
    WrongType {
        argument: String,
        wanted: &'static str,
        given: &'static str,
    },
    TooLong {
        path: String,
        chars: usize,
        cap: usize,
    },
    NotOneOf {
        path: String,
        given: String,
        legal: Vec<&'static str>,
    },
    NotAStringOneOf {
        argument: String,
        given: &'static str,
        legal: Vec<&'static str>,
    },
    FieldsNotAnArray {
        argument: String,
        legal: Vec<&'static str>,
    },
    FieldNotAString {
        element: String,
        legal: Vec<&'static str>,
    },
    FieldUnknown {
        element: String,
        name: String,
        legal: Vec<&'static str>,
    },
    LimitOutOfRange {
        given: String,
        max: usize,
    },
    CursorUnknown {
        cursor: String,
    },
    NodeIdCount {
        max: usize,
    },
    NodeIdRepeated {
        id: String,
    },
    NoSuchTree {
        tree: String,
    },
    NoSuchFolder {
        folder: String,
    },
    AnswerTooLarge {
        cap: usize,
    },
    MissingArgument {
        path: String,
    },
    TooManyItems {
        path: String,
        items: usize,
        max: usize,
    },
    ItemNotAnObject {
        path: String,
        given: &'static str,
    },
    ItemNotAString {
        path: String,
        given: String,
    },
    LinkNotAnObject {
        path: String,
        given: &'static str,
    },
    TextsTooLong {
        texts: Vec<SentText>,
    },
    NodeFormMissing,
    NodeFormsBoth,
    NodeIdsEmpty,
    ExpectedSeq,
    RequestIdMark,
    SeqConflict {
        expected: TreeSeq,
        current: TreeSeq,
    },
    NotYours,
    OpensNotYours {
        path: String,
        opens: String,
    },
    DescriptionsBoth {
        row: String,
    },
    NodesMissing,
    DescriptionBytes {
        bytes: usize,
        cap: usize,
    },
    MissingOneOf {
        path: String,
        legal: Vec<&'static str>,
    },
    NotAnArray {
        path: String,
    },
    OpensAsRead {
        path: String,
    },
    NodeTextsTooLong {
        step: String,
        texts: Vec<SentText>,
    },
    LinksBoth {
        row: String,
    },
    Plan {
        tool: Tool,
        error: PlanError,
    },
    RequestConflict,
    EngineRefused {
        code: String,
    },
    EngineRefusedPartly {
        tool: Tool,
        code: String,
        written: Vec<EditPart>,
        refused: Vec<EditPart>,
    },
    EngineRefusedEarlier {
        tool: Tool,
        code: String,
    },
    OpensGone {
        tree: String,
    },
    MissingHandle {
        name: &'static str,
        hint: &'static str,
    },
    StepGone {
        step: String,
    },
    StepOpensATree {
        step: String,
    },
    DepthLimit {
        limit: usize,
    },
    Busy {
        tool: Tool,
        resend: Resend,
    },
    Failed,
}

// One text a call sent that its field cannot hold, named by the field, as `would be` sentences name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentText {
    field: String,
    error: TextError,
}

impl SentText {
    pub fn new(field: String, error: TextError) -> SentText {
        SentText { field, error }
    }
}

impl fmt::Display for SentText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let field = &self.field;
        match self.error {
            TextError::TooLong { chars, max_chars } => write!(
                formatter,
                "{field} would be {chars} characters, {} over the {max_chars} cap",
                chars - max_chars
            ),
            TextError::Nul => write!(formatter, "{field} cannot contain a NUL character"),
            TextError::Blank => write!(formatter, "{field} holds nothing but white space"),
        }
    }
}

impl Refusal {
    pub const NODE_HINT: &str =
        "Call get_tree with fields [\"id\",\"label\"] to list the ids this tree has.";
    pub const KIND_HINT: &str = "Call get_tree and read `kinds` to list this legend's ids.";

    // A planting the engine refused once its plan passed, in the words a plan's refusal of it takes.
    pub fn subtree(refused: &SubtreeRefused) -> Refusal {
        match refused {
            SubtreeRefused::StepOpensATree { step } => Refusal::StepOpensATree {
                step: step.as_str().to_owned(),
            },
            SubtreeRefused::DepthLimit { limit } => Refusal::DepthLimit { limit: *limit },
            SubtreeRefused::StepGone { step } => Refusal::StepGone {
                step: step.as_str().to_owned(),
            },
        }
    }

    // Every refusal is named by the tool's public name, the name the call sent.
    pub fn sentence(&self, tool: Tool) -> String {
        format!("{}: {self}", tool.public_name())
    }

    // No tool answers a name the catalogue does not hold, so the sentence names what was sent.
    pub fn no_such_tool(sent: &str) -> String {
        format!("{sent}: {}", Refusal::NoSuchTool)
    }

    // The code a refusal is counted under, in spans and logs.
    pub fn outcome(&self) -> &'static str {
        match self {
            Refusal::NoSuchTool => "no-such-tool",
            Refusal::NotGranted { .. } => "not-granted",
            Refusal::UnknownArgument { .. } => "invalid-arguments",
            Refusal::Failed => "failed",
            Refusal::Busy { .. } => "busy",
            Refusal::RequestConflict => "request-conflict",
            Refusal::Plan {
                error: PlanError::Refused(refusal),
                ..
            } => refusal.code(),
            Refusal::StepGone { .. } => "step-gone",
            Refusal::StepOpensATree { .. } => "step-opens-a-tree",
            Refusal::DepthLimit { .. } => "depth-limit",
            Refusal::NotAnObject { .. }
            | Refusal::MissingTreeId
            | Refusal::WrongType { .. }
            | Refusal::TooLong { .. }
            | Refusal::NotOneOf { .. }
            | Refusal::NotAStringOneOf { .. }
            | Refusal::FieldsNotAnArray { .. }
            | Refusal::FieldNotAString { .. }
            | Refusal::FieldUnknown { .. }
            | Refusal::LimitOutOfRange { .. }
            | Refusal::CursorUnknown { .. }
            | Refusal::NodeIdCount { .. }
            | Refusal::NodeIdRepeated { .. }
            | Refusal::NoSuchTree { .. }
            | Refusal::NoSuchFolder { .. }
            | Refusal::AnswerTooLarge { .. }
            | Refusal::MissingArgument { .. }
            | Refusal::TooManyItems { .. }
            | Refusal::ItemNotAnObject { .. }
            | Refusal::ItemNotAString { .. }
            | Refusal::LinkNotAnObject { .. }
            | Refusal::TextsTooLong { .. }
            | Refusal::NodeFormMissing
            | Refusal::NodeFormsBoth
            | Refusal::NodeIdsEmpty
            | Refusal::ExpectedSeq
            | Refusal::RequestIdMark
            | Refusal::SeqConflict { .. }
            | Refusal::NotYours
            | Refusal::OpensNotYours { .. }
            | Refusal::DescriptionsBoth { .. }
            | Refusal::NodesMissing
            | Refusal::DescriptionBytes { .. }
            | Refusal::MissingOneOf { .. }
            | Refusal::NotAnArray { .. }
            | Refusal::OpensAsRead { .. }
            | Refusal::NodeTextsTooLong { .. }
            | Refusal::LinksBoth { .. }
            | Refusal::Plan { .. }
            | Refusal::EngineRefused { .. }
            | Refusal::EngineRefusedPartly { .. }
            | Refusal::EngineRefusedEarlier { .. }
            | Refusal::OpensGone { .. }
            | Refusal::MissingHandle { .. } => "refused",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set = |legal: &[&str]| format!("{{{}}}", legal.join(", "));
        match self {
            Refusal::NoSuchTool => write!(
                formatter,
                "no such tool on this server — call tools/list for the whole surface."
            ),
            Refusal::NotGranted { grant } => write!(
                formatter,
                "this connection was not granted roadmap:{}, so it cannot run this tool. Reconnect and approve \
                 that level.",
                grant.name()
            ),
            Refusal::UnknownArgument {
                path,
                holder,
                declared,
            } => {
                let holder = holder.as_deref().unwrap_or("This tool");
                let takes = match declared.is_empty() {
                    true => "no arguments".to_owned(),
                    false => declared.join(", "),
                };
                write!(
                    formatter,
                    "unknown argument \"{path}\". {holder} takes: {takes}."
                )
            }
            Refusal::NotAnObject { given } => write!(
                formatter,
                "arguments must be a JSON object of this tool's named arguments, got {given}"
            ),
            Refusal::MissingTreeId => write!(
                formatter,
                "missing required argument \"treeId\". Call list_trees to see the roadmaps you own and their ids."
            ),
            Refusal::WrongType {
                argument,
                wanted,
                given,
            } => write!(
                formatter,
                "argument \"{argument}\" must be {wanted}, got {given}"
            ),
            Refusal::TooLong { path, chars, cap } => write!(
                formatter,
                "{path} is {chars} characters, {} over the {cap} cap",
                chars - cap
            ),
            Refusal::NotOneOf { path, given, legal } => {
                write!(formatter, "{path} {given} is not one of {}", set(legal))
            }
            Refusal::NotAStringOneOf {
                argument,
                given,
                legal,
            } => write!(
                formatter,
                "argument \"{argument}\" must be a string, got {given}, one of {}",
                set(legal)
            ),
            Refusal::FieldsNotAnArray { argument, legal } => write!(
                formatter,
                "argument \"{argument}\" must be an array of field names, one of {}",
                set(legal)
            ),
            Refusal::FieldNotAString { element, legal } => {
                write!(
                    formatter,
                    "{element} must be a string, one of {}",
                    set(legal)
                )
            }
            Refusal::FieldUnknown {
                element,
                name,
                legal,
            } => write!(
                formatter,
                "{element} \"{name}\" is not one of {}",
                set(legal)
            ),
            Refusal::LimitOutOfRange { given, max } => write!(
                formatter,
                "argument \"limit\" must be a number between 1 and {max}, got {given}"
            ),
            Refusal::CursorUnknown { cursor } => write!(
                formatter,
                "cursor \"{cursor}\" names no node in this result set. Call again without a cursor to walk it \
                 from the start."
            ),
            Refusal::NodeIdCount { max } => {
                write!(formatter, "nodeIds must contain 1 to {max} unique node ids")
            }
            Refusal::NodeIdRepeated { id } => write!(formatter, "nodeIds repeats \"{id}\""),
            Refusal::NoSuchTree { tree } => write!(formatter, "no such tree \"{tree}\""),
            Refusal::NoSuchFolder { folder } => write!(
                formatter,
                "no folder \"{folder}\" of yours. Call list_trees without \"folder\" to see each roadmap's folder."
            ),
            Refusal::AnswerTooLarge { cap } => write!(
                formatter,
                "response exceeds the {cap}-byte limit; retry with fewer nodeIds or fewer fields (summary instead \
                 of description). No nodes were omitted silently."
            ),
            Refusal::MissingArgument { path } => {
                write!(formatter, "missing required argument \"{path}\"")
            }
            Refusal::TooManyItems { path, items, max } => {
                write!(formatter, "{path} has {items} items, max {max}")
            }
            Refusal::ItemNotAnObject {
                path,
                given: "string",
            } => write!(
                formatter,
                "{path} must be an object, got string. Each item is a JSON object, not a JSON-encoded string."
            ),
            Refusal::ItemNotAnObject { path, given } => {
                write!(formatter, "{path} must be an object, got {given}")
            }
            Refusal::ItemNotAString { path, given } => {
                write!(formatter, "{path} must be a non-empty string, got {given}")
            }
            Refusal::LinkNotAnObject { path, given } => write!(
                formatter,
                "{path} must be an object {{url, label?}} or a url string, got {given}"
            ),
            Refusal::TextsTooLong { texts } => {
                let clauses: Vec<String> = texts.iter().map(SentText::to_string).collect();
                write!(formatter, "{}", clauses.join("; "))
            }
            Refusal::NodeFormMissing => write!(
                formatter,
                "missing required argument \"nodeId\" (or a \"nodeIds\" list of 1 to {} ids). {}",
                Deletion::MAX_STEPS,
                Refusal::NODE_HINT
            ),
            Refusal::NodeFormsBoth => write!(
                formatter,
                "pass a single \"nodeId\" or a \"nodeIds\" list, not both — one form names what this call deletes."
            ),
            Refusal::NodeIdsEmpty => write!(
                formatter,
                "argument \"nodeIds\" is an empty list — pass at least one id to delete."
            ),
            Refusal::ExpectedSeq => write!(
                formatter,
                "expectedSeq must be a non-negative integer from get_tree or get_nodes"
            ),
            Refusal::RequestIdMark => write!(
                formatter,
                "requestId must not contain \"#\" — send any other id of your choosing"
            ),
            Refusal::SeqConflict { expected, current } => write!(
                formatter,
                "expectedSeq conflict: requested {}, current seq is {}. Nothing changed; read get_nodes or get_tree \
                 and retry with the current seq.",
                expected.value(),
                current.value()
            ),
            Refusal::NotYours => write!(
                formatter,
                "this tree belongs to another account. Call list_trees to see the roadmaps you own."
            ),
            Refusal::OpensNotYours { path, opens } => write!(
                formatter,
                "{path} names \"{opens}\", which is not a tree of yours — a node opens only a tree you own, \
                 top-level or a subtree: list_trees lists the top-level ones and get_tree the subtrees under each, \
                 and someone else's tree is copied into one of yours first, with create_tree then import_subgraph"
            ),
            Refusal::DescriptionsBoth { row } => write!(
                formatter,
                "{row}: \"description\" and \"appendDescription\" are both given — pass one: description replaces \
                 the body, appendDescription joins onto it."
            ),
            Refusal::NodesMissing => write!(
                formatter,
                "missing required argument \"nodes\". Pass \"nodes\": [] to import only kinds or progress."
            ),
            Refusal::DescriptionBytes { bytes, cap } => write!(
                formatter,
                "nodes carries {bytes} bytes of description text, {} over the {cap}-byte cap one call may carry — \
                 split the import",
                bytes - cap
            ),
            Refusal::MissingOneOf { path, legal } => write!(
                formatter,
                "missing required argument \"{path}\", one of {}",
                set(legal)
            ),
            Refusal::NotAnArray { path } => write!(formatter, "{path} must be an array"),
            Refusal::OpensAsRead { path } => write!(
                formatter,
                "argument \"{path}\" must be a string, got object. Send the id alone: the treeId inside the opens \
                 that a read answers."
            ),
            Refusal::NodeTextsTooLong { step, texts } => {
                let clauses: Vec<String> = texts.iter().map(SentText::to_string).collect();
                write!(formatter, "node \"{step}\": {}", clauses.join("; "))
            }
            Refusal::LinksBoth { row } => write!(
                formatter,
                "{row}: \"links\" and \"addLinks\" are both given — pass one: links replaces the set, addLinks \
                 joins onto it."
            ),
            Refusal::Plan { tool, error } => {
                write!(formatter, "{}", PlanSentence::new(*tool, error))
            }
            Refusal::RequestConflict => write!(
                formatter,
                "this requestId was sent before with other arguments; nothing was written. Send a new requestId \
                 for a new call."
            ),
            Refusal::EngineRefused { code } => write!(
                formatter,
                "the roadmap refused this write ({code}); nothing was written."
            ),
            Refusal::EngineRefusedPartly {
                tool,
                code,
                written,
                refused,
            } => {
                let unwritten = match refused.len() {
                    1 => "that part was",
                    _ => "those parts were",
                };
                write!(
                    formatter,
                    "the roadmap wrote {}, then refused {} ({code}): {unwritten} not written. {}",
                    CallParts::new(*tool, written),
                    CallParts::new(*tool, refused),
                    CallParts::reread(*tool)
                )
            }
            Refusal::EngineRefusedEarlier { tool, code } => write!(
                formatter,
                "this requestId was answered before: the roadmap refused that send ({code}), which may have written \
                 part of it, and each send under it answers so. {}",
                CallParts::reread(*tool)
            ),
            Refusal::OpensGone { tree } => write!(
                formatter,
                "the tree \"{tree}\" this call opens was deleted before its pointers were written: the call wrote \
                 the tree, and none of your own marks or pointers. Read the tree with get_tree before sending them \
                 again."
            ),
            Refusal::MissingHandle { name, hint } => {
                write!(formatter, "missing required argument \"{name}\". {hint}")
            }
            Refusal::StepGone { step } => write!(
                formatter,
                "no node in this tree is named \"{step}\". {}",
                Refusal::NODE_HINT
            ),
            Refusal::StepOpensATree { step } => write!(
                formatter,
                "step \"{step}\" opens a roadmap of yours: clear its opens with update_nodes before it holds a \
                 subtree"
            ),
            Refusal::DepthLimit { limit } => write!(
                formatter,
                "subtrees go at most {limit} levels below their roadmap, and this tree sits {limit} levels below it \
                 already"
            ),
            Refusal::Busy {
                resend: Resend::Same,
                ..
            } => write!(
                formatter,
                "the roadmap is busy just now and this send wrote nothing. Send the same call again in a moment."
            ),
            Refusal::Busy {
                tool,
                resend: Resend::Finish(writing),
            } => write!(
                formatter,
                "the roadmap is busy just now, and this call may have written {}. Send the same call again with \
                 the same requestId in a moment and it finishes what began.",
                CallParts::cut(*tool, writing)
            ),
            Refusal::Busy {
                resend: Resend::Running,
                ..
            } => write!(
                formatter,
                "another send of this requestId is still running, and it may have written. Send the same call again \
                 with the same requestId in a moment and it answers what that send wrote."
            ),
            Refusal::Busy {
                tool,
                resend: Resend::Uncertain,
            } => write!(
                formatter,
                "the roadmap failed while writing this call, so it may have been written. {}",
                CallParts::reread(*tool)
            ),
            Refusal::Busy {
                tool,
                resend: Resend::AfterReading(writing),
            } => write!(
                formatter,
                "the roadmap is busy just now, and this call, sent without a requestId, may have written {}. {} \
                 Send it with a requestId, and a resend finishes what began.",
                CallParts::cut(*tool, writing),
                CallParts::reread(*tool)
            ),
            Refusal::Failed => write!(
                formatter,
                "that call failed inside the server. The outcome may be uncertain; read the affected records \
                 before retrying. The detail is in the server log."
            ),
        }
    }
}

// The parts of a call, in the order they land, as its tool names them: `a`, `a and b`, `a, b and c`.
pub struct CallParts<'a> {
    tool: Tool,
    parts: &'a [EditPart],
}

impl<'a> CallParts<'a> {
    pub fn new(tool: Tool, parts: &'a [EditPart]) -> CallParts<'a> {
        CallParts { tool, parts }
    }

    // `a and b, and perhaps c`: what a call cut at or before its last part may have written, parts landing in order.
    pub fn cut(tool: Tool, parts: &'a [EditPart]) -> String {
        let Some((last, before)) = parts.split_last() else {
            return String::new();
        };

        let last = CallPart { tool, part: last };
        format!("{}, and perhaps {last}", CallParts::new(tool, before))
    }

    // Where the caller reads what a call that stopped part way left, before he sends it again.
    pub fn reread(tool: Tool) -> &'static str {
        match tool {
            Tool::CreateTree | Tool::UpdateFolders | Tool::DeleteTree => {
                "Read your roadmaps and folders with list_trees before sending it again."
            }
            Tool::GetNodes
            | Tool::UpdateNodes
            | Tool::ChangeEdges
            | Tool::CreateSubtree
            | Tool::ListTrees
            | Tool::GetTree
            | Tool::UpdateTree
            | Tool::GetDiagnostics
            | Tool::GetProgress
            | Tool::FindNodes
            | Tool::CreateNode
            | Tool::DeleteNode
            | Tool::AddKind
            | Tool::RemoveKind
            | Tool::UpdateKind
            | Tool::ImportSubgraph => "Read the tree with get_tree before sending it again.",
        }
    }
}

impl fmt::Display for CallParts<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named: Vec<CallPart<'_>> = self
            .parts
            .iter()
            .map(|part| CallPart {
                tool: self.tool,
                part,
            })
            .collect();
        write!(formatter, "{}", PartList(&named))
    }
}

// One part of a call as its tool names it.
struct CallPart<'a> {
    tool: Tool,
    part: &'a EditPart,
}

impl fmt::Display for CallPart<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.tool, self.part) {
            (Tool::CreateSubtree, EditPart::Account) => {
                formatter.write_str("the subtree on its step")
            }
            (Tool::CreateSubtree, EditPart::Edited(_) | EditPart::Reached(_)) => {
                formatter.write_str("the subtree's legend")
            }
            (Tool::UpdateTree, EditPart::Account) => formatter.write_str("its folder"),
            // A subtree's title is its holding step's label, so its own page writes its guide alone.
            (Tool::UpdateTree, EditPart::Edited(meta)) => {
                let title = meta.contains(&MetaRegister::Title);
                let guide = meta.contains(&MetaRegister::Guide);
                match (title, guide) {
                    (true, true) => formatter.write_str("its title and guide"),
                    (true, false) => formatter.write_str("its title"),
                    (false, true) => formatter.write_str("its guide"),
                    (false, false) => formatter.write_str("the tree"),
                }
            }
            (Tool::UpdateTree, EditPart::Reached(_)) => {
                formatter.write_str("its title on the step that holds it")
            }
            (Tool::CreateSubtree | Tool::UpdateTree, EditPart::Own) => {
                formatter.write_str("your own marks or pointers")
            }
            (
                Tool::GetNodes
                | Tool::UpdateNodes
                | Tool::ChangeEdges
                | Tool::CreateTree
                | Tool::ListTrees
                | Tool::DeleteTree
                | Tool::GetTree
                | Tool::UpdateFolders
                | Tool::GetDiagnostics
                | Tool::GetProgress
                | Tool::FindNodes
                | Tool::CreateNode
                | Tool::DeleteNode
                | Tool::AddKind
                | Tool::RemoveKind
                | Tool::UpdateKind
                | Tool::ImportSubgraph,
                part,
            ) => match part {
                EditPart::Account => formatter.write_str("your list of roadmaps"),
                EditPart::Edited(_) => formatter.write_str("the tree"),
                EditPart::Reached(tree) => write!(formatter, "the tree \"{}\"", tree.text()),
                EditPart::Own => formatter.write_str("your own marks or pointers"),
            },
        }
    }
}

// A plan's refusal as the tool that planned it words it: a row by the list the tool sends its rows in, ids quoted.
pub struct PlanSentence<'a> {
    tool: Tool,
    error: &'a PlanError,
}

impl<'a> PlanSentence<'a> {
    pub const MOST_UNNAMED: usize = 10;

    pub fn new(tool: Tool, error: &'a PlanError) -> PlanSentence<'a> {
        PlanSentence { tool, error }
    }

    // `"a", "b"`: the ids a sentence names.
    pub fn quoted(ids: &[&str]) -> String {
        let quoted: Vec<String> = ids.iter().map(|id| format!("\"{id}\"")).collect();
        quoted.join(", ")
    }

    // `updates[2].`: where a row's field is named, or nothing for a tool that sends no rows.
    pub fn row_path(&self, row: Option<usize>) -> String {
        match (self.tool.rows(), row) {
            (Some(rows), Some(row)) => format!("{rows}[{row}]."),
            (Some(_) | None, _) => String::new(),
        }
    }
}

impl fmt::Display for PlanSentence<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let steps_named = |steps: &[StepId]| {
            let ids: Vec<&str> = steps.iter().map(StepId::as_str).collect();
            PlanSentence::quoted(&ids)
        };
        match self.error {
            PlanError::NoSuchTree { tree } => {
                write!(formatter, "{}", Refusal::NoSuchTree { tree: tree.text() })
            }
            PlanError::Forbidden { .. } => write!(formatter, "{}", Refusal::NotYours),
            PlanError::NotGranted { grant } => {
                write!(formatter, "{}", Refusal::NotGranted { grant: *grant })
            }
            PlanError::Refused(PlanRefusal::BranchUnconfirmed { unconfirmed, .. }) => {
                let owned: Vec<String> = unconfirmed
                    .iter()
                    .map(|branch| {
                        format!(
                            "step \"{}\" owns the subtree \"{}\"",
                            branch.step().as_str(),
                            branch.subtree().text()
                        )
                    })
                    .collect();
                let subtrees: Vec<String> =
                    unconfirmed.iter().map(|branch| branch.subtree().text()).collect();
                let subtrees: Vec<&str> = subtrees.iter().map(String::as_str).collect();
                write!(
                    formatter,
                    "{}. Deleting a step that owns a subtree hides that subtree and everything under it until the \
                     step is revived; pass branches: [{}] to take them with their steps. Nothing was deleted.",
                    owned.join("; "),
                    PlanSentence::quoted(&subtrees)
                )
            }
            PlanError::Refused(PlanRefusal::StepGone { step, .. }) => {
                let step = step.as_str().to_owned();
                write!(formatter, "{}", Refusal::StepGone { step })
            }
            PlanError::Refused(PlanRefusal::Rule(RuleRefusal::StepOpensATree { step, .. })) => {
                let step = step.as_str().to_owned();
                write!(formatter, "{}", Refusal::StepOpensATree { step })
            }
            PlanError::Refused(PlanRefusal::Rule(RuleRefusal::DepthLimit { limit, .. })) => {
                write!(formatter, "{}", Refusal::DepthLimit { limit: *limit })
            }
            PlanError::Refused(PlanRefusal::Rule(RuleRefusal::NotARoot {
                tree: _,
                place,
                root,
                write: RootWrite::Deletion,
            })) => write!(
                formatter,
                "this tree is a subtree: it hangs from step \"{}\" of \"{}\" under the roadmap \"{}\", and goes and \
                 comes back with that step. Delete the step with delete_node, naming this tree in its branches, and \
                 revive the step to bring it back.",
                place.step().as_str(),
                place.tree().text(),
                root.text()
            ),
            PlanError::Refused(PlanRefusal::Rule(RuleRefusal::NotARoot {
                tree,
                place,
                root,
                write: RootWrite::Folder,
            })) => write!(
                formatter,
                "\"{}\" is a subtree: it hangs from step \"{}\" of \"{}\" and sits in the folder of its roadmap \
                 \"{}\" — file that roadmap instead",
                tree.text(),
                place.step().as_str(),
                place.tree().text(),
                root.text()
            ),
            PlanError::Refused(refusal) => write!(formatter, "{refusal}"),
            PlanError::EmptyLegend => formatter.write_str(
                "kinds, when sent, names at least one kind — leave it out for the default legend",
            ),
            PlanError::RowCount {
                list: RowList::EdgeChanges,
                rows: 0,
                max_rows,
            } => write!(
                formatter,
                "add and remove must contain 1 to {max_rows} edges in total. Call get_tree with fields \
                 [\"id\",\"prerequisites\"] to list the edges this tree has."
            ),
            PlanError::RowCount {
                list: RowList::EdgeChanges,
                max_rows,
                ..
            } => write!(
                formatter,
                "add and remove must contain 1 to {max_rows} edges in total"
            ),
            PlanError::RowCount {
                list,
                rows,
                max_rows,
            } => {
                let list = match list {
                    RowList::Updates => "updates",
                    RowList::Deletions => "nodeIds",
                    RowList::Nodes => "nodes",
                    RowList::Marks => "progress",
                    RowList::Tombstones => "tombstone",
                    RowList::Branches => "branches",
                    RowList::Kinds => "kinds",
                    RowList::FolderRows => "rows",
                    RowList::EdgeChanges => list.noun(),
                };
                write!(formatter, "{list} has {rows} items, max {max_rows}")
            }
            PlanError::RepeatedStep {
                list: RowList::Updates,
                step,
                ..
            } => write!(formatter, "updates repeats nodeId \"{}\"", step.as_str()),
            PlanError::RepeatedStep {
                list,
                row,
                step,
                first_row,
            } => {
                let (rows, field) = match list {
                    RowList::Deletions => ("nodeIds", ""),
                    RowList::Nodes => ("nodes", ".id"),
                    RowList::Marks => ("progress", ".nodeId"),
                    RowList::Updates
                    | RowList::EdgeChanges
                    | RowList::Tombstones
                    | RowList::Branches
                    | RowList::Kinds
                    | RowList::FolderRows => (list.noun(), ""),
                };
                write!(
                    formatter,
                    "{rows}[{row}]{field} \"{}\" is already used by {rows}[{first_row}] — an id names one node per \
                     batch",
                    step.as_str()
                )
            }
            PlanError::RepeatedKind {
                row,
                kind,
                first_row,
            } => write!(
                formatter,
                "kinds[{row}].id \"{}\" is already used by kinds[{first_row}] — an id names one kind per batch",
                kind.as_str()
            ),
            PlanError::RepeatedEdge {
                from,
                to,
                first: EdgeList::Remove,
                again: EdgeList::Remove,
            } => write!(
                formatter,
                "remove repeats edge \"{}\" -> \"{}\"",
                from.as_str(),
                to.as_str()
            ),
            PlanError::RepeatedEdge { from, to, .. } => write!(
                formatter,
                "add repeats edge or overlaps remove: \"{}\" -> \"{}\"",
                from.as_str(),
                to.as_str()
            ),
            PlanError::RowSetsNothing { row, .. } => write!(
                formatter,
                "updates[{row}] sets nothing — pass at least one of label, color, kind, description, \
                 appendDescription, icon, links, addLinks, opens, status."
            ),
            PlanError::NoLinksAdded { row } => write!(
                formatter,
                "updates[{row}].addLinks, when sent, names at least one link — leave it out to keep the node's \
                 links as they are"
            ),
            PlanError::OutOfOrderUnmarked { step } => write!(
                formatter,
                "\"{}\": outOfOrder acknowledges completing a node before its prerequisites, so it rides status \
                 \"complete\" only",
                step.as_str()
            ),
            PlanError::TombstoneAlsoSent { steps } => write!(
                formatter,
                "tombstone names {}, which nodes[] also carries — an id is upserted or tombstoned, never both",
                steps_named(steps)
            ),
            PlanError::TombstonePrerequisite { row, step } => write!(
                formatter,
                "nodes[{row}].prerequisites names \"{}\", which tombstone deletes in this same call — drop it from \
                 one of them",
                step.as_str()
            ),
            PlanError::UnknownSteps { steps, .. } => match self.tool {
                Tool::ChangeEdges => {
                    write!(
                        formatter,
                        "no node in this tree is named {}",
                        steps_named(steps)
                    )
                }
                Tool::DeleteNode => write!(
                    formatter,
                    "no node in this tree is named {} — nothing was deleted. {}",
                    steps_named(steps),
                    Refusal::NODE_HINT
                ),
                Tool::ImportSubgraph => write!(
                    formatter,
                    "tombstone names {}, which this tree does not hold. {}",
                    steps_named(steps),
                    Refusal::NODE_HINT
                ),
                Tool::GetNodes
                | Tool::UpdateNodes
                | Tool::CreateTree
                | Tool::CreateSubtree
                | Tool::ListTrees
                | Tool::DeleteTree
                | Tool::GetTree
                | Tool::UpdateTree
                | Tool::UpdateFolders
                | Tool::GetDiagnostics
                | Tool::GetProgress
                | Tool::FindNodes
                | Tool::CreateNode
                | Tool::AddKind
                | Tool::RemoveKind
                | Tool::UpdateKind => write!(
                    formatter,
                    "no node in this tree is named {}. {}",
                    steps_named(steps),
                    Refusal::NODE_HINT
                ),
            },
            PlanError::UnknownKind { row, kind, legend } => {
                let path = self.row_path(*row);
                let kind = kind.as_str();
                if legend.is_empty() {
                    return write!(
                        formatter,
                        "{path}kind \"{kind}\" is not a kind of this tree, whose legend holds none — add one with \
                         roadmap_add_kind first"
                    );
                }
                let legend: Vec<&str> = legend.iter().map(|kind| kind.as_str()).collect();
                write!(
                    formatter,
                    "{path}kind \"{kind}\" is not a kind of this tree; its legend holds {}",
                    PlanSentence::quoted(&legend)
                )
            }
            PlanError::HueMismatch {
                row,
                kind,
                hue,
                color,
            } => {
                let path = self.row_path(*row);
                write!(
                    formatter,
                    "{path}kind \"{}\" wears {}, but {path}color is \"{}\" — send one of the two, or both when \
                     they agree",
                    kind.as_str(),
                    hue.name(),
                    color.name()
                )
            }
            PlanError::UnnamedHue {
                steps,
                legend,
                legend_of_the_batch,
            } => {
                let named: Vec<String> = steps
                    .iter()
                    .take(PlanSentence::MOST_UNNAMED)
                    .map(|unnamed: &Unnamed| match (unnamed.row(), unnamed.step()) {
                        (Some(row), Some(step)) => format!(
                            "{}[{row}] \"{}\"",
                            self.tool.rows().unwrap_or("nodes"),
                            step.as_str()
                        ),
                        (None, Some(step)) => format!("node \"{}\"", step.as_str()),
                        (Some(_) | None, None) => "the node".to_owned(),
                    })
                    .collect();
                let more = match steps.len() > PlanSentence::MOST_UNNAMED {
                    true => format!(" and {} more", steps.len() - PlanSentence::MOST_UNNAMED),
                    false => String::new(),
                };
                let (names, each) = match steps.len() {
                    1 => ("names", ""),
                    _ => ("name", " for each"),
                };
                let (legend_named, legend_owner) = match legend_of_the_batch {
                    true => ("the legend this batch would leave", "that legend's"),
                    false => ("this tree", "the legend's"),
                };
                let kinds: Vec<String> = legend
                    .iter()
                    .map(|kind| match kind.label().is_empty() {
                        true => format!("\"{}\"", kind.id().as_str()),
                        false => format!("\"{}\" ({})", kind.id().as_str(), kind.label()),
                    })
                    .collect();
                write!(
                    formatter,
                    "{}{more} {names} neither \"kind\" nor \"color\", and no kind of {legend_named} wears {}, the \
                     hue a new node takes without them — name one of {legend_owner} kinds{each}: {}",
                    named.join(", "),
                    Hue::UNNAMED.name(),
                    kinds.join(", ")
                )
            }
            PlanError::Links { row, mode, error } => {
                let list = match mode {
                    LinksMode::Replace => "links",
                    LinksMode::Add => "addLinks",
                };
                let path = format!("{}{list}", self.row_path(*row));
                match error {
                    LinksError::TooMany { links, max_links } => write!(
                        formatter,
                        "links would hold {links} links, {} over the {max_links} cap",
                        links - max_links
                    ),
                    LinksError::Url { index, error } => {
                        let field = format!("{path}[{index}].url");
                        write!(formatter, "{}", SentText::new(field, error.clone()))
                    }
                    LinksError::Label { index, error } => {
                        let field = format!("{path}[{index}].label");
                        write!(formatter, "{}", SentText::new(field, error.clone()))
                    }
                    LinksError::NotShown { index } => write!(
                        formatter,
                        "{path}[{index}].url must start with http:, https: or mailto:, the links a person can open"
                    ),
                    LinksError::Repeated { index, first } => write!(
                        formatter,
                        "{path}[{index}].url repeats {path}[{first}].url — send each link once"
                    ),
                }
            }
            PlanError::Description { error, .. } => {
                write!(
                    formatter,
                    "{}",
                    SentText::new("description".to_owned(), error.clone())
                )
            }
            PlanError::OpensNotYours { row, opens } => {
                let path = match (self.tool.rows(), row) {
                    (Some(rows), Some(row)) => format!("{rows}[{row}].opens"),
                    (Some(_) | None, _) => "opens".to_owned(),
                };
                let opens = opens.text();
                write!(formatter, "{}", Refusal::OpensNotYours { path, opens })
            }
            PlanError::OverCapacity {
                capacity: Capacity::Steps,
                after,
                max,
                ..
            } => match self.tool {
                Tool::CreateNode => write!(
                    formatter,
                    "tree is at node capacity ({max} nodes) — delete a node before adding another"
                ),
                Tool::GetNodes
                | Tool::UpdateNodes
                | Tool::CreateTree
                | Tool::CreateSubtree
                | Tool::ListTrees
                | Tool::DeleteTree
                | Tool::GetTree
                | Tool::UpdateTree
                | Tool::UpdateFolders
                | Tool::GetDiagnostics
                | Tool::GetProgress
                | Tool::FindNodes
                | Tool::ChangeEdges
                | Tool::DeleteNode
                | Tool::AddKind
                | Tool::RemoveKind
                | Tool::UpdateKind
                | Tool::ImportSubgraph => write!(
                    formatter,
                    "this tree would hold {after} nodes, max {max} — split it across roadmaps, or delete what it \
                     has outgrown"
                ),
            },
            PlanError::OverCapacity {
                capacity: Capacity::Edges,
                after,
                max,
                ..
            } => write!(
                formatter,
                "this tree would hold {after} edges, max {max} — remove edges with change_edges before adding more"
            ),
            PlanError::OverCapacity {
                capacity: Capacity::Kinds,
                after,
                max,
                ..
            } => match self.tool {
                Tool::AddKind => write!(
                    formatter,
                    "the legend is full ({} of {max} kinds) — remove a kind before adding another",
                    after - 1
                ),
                Tool::GetNodes
                | Tool::UpdateNodes
                | Tool::ChangeEdges
                | Tool::CreateTree
                | Tool::CreateSubtree
                | Tool::ListTrees
                | Tool::DeleteTree
                | Tool::GetTree
                | Tool::UpdateTree
                | Tool::UpdateFolders
                | Tool::GetDiagnostics
                | Tool::GetProgress
                | Tool::FindNodes
                | Tool::CreateNode
                | Tool::DeleteNode
                | Tool::RemoveKind
                | Tool::UpdateKind
                | Tool::ImportSubgraph => write!(
                    formatter,
                    "this import would leave {after} kinds in the legend, max {max}"
                ),
            },
            PlanError::HueTaken {
                row: Some(row),
                hue,
                owner,
            } => write!(
                formatter,
                "kinds[{row}].hue \"{}\" already belongs to kind \"{}\" — a hue names one kind, so pick a free one",
                hue.name(),
                owner.as_str()
            ),
            PlanError::HueTaken {
                row: None,
                hue,
                owner,
            } => write!(
                formatter,
                "hue \"{}\" already belongs to kind \"{}\" — a hue names one kind, so pick a free one",
                hue.name(),
                owner.as_str()
            ),
            PlanError::KindExists { kind } => write!(
                formatter,
                "kind \"{}\" already exists in this legend",
                kind.as_str()
            ),
            PlanError::NoSuchKind { kind } => {
                write!(formatter, "no kind \"{}\" in this legend", kind.as_str())
            }
            PlanError::KindInUse { kind, hue, steps } => write!(
                formatter,
                "kind \"{}\" is in use — {steps} node(s) still wear hue \"{}\"; recolor them first",
                kind.as_str(),
                hue.name()
            ),
            PlanError::NothingToSet { .. } => write!(
                formatter,
                "nothing to set — pass at least one of \"label\", \"description\", \"hue\"."
            ),
            PlanError::TreeIdTaken { tree } => write!(
                formatter,
                "the roadmap id \"{}\" is taken already. Send the call again with another requestId.",
                tree.text()
            ),
            PlanError::TreeEditEmpty => write!(
                formatter,
                "nothing to set — pass at least one of \"title\", \"guide\", \"folder\"."
            ),
            PlanError::BlankTitle => write!(formatter, "title must not be blank"),
            PlanError::NoSuchFolder { folder } => {
                let folder = folder.text();
                write!(formatter, "{}", Refusal::NoSuchFolder { folder })
            }
            PlanError::FolderIdTaken { folder } => write!(
                formatter,
                "the folder id \"{}\" is taken already. Send the call again with another requestId.",
                folder.text()
            ),
            PlanError::FolderNameTaken {
                name,
                holder,
                holder_name,
            } => write!(
                formatter,
                "a folder name is one per account, and \"{name}\" is taken by your folder \"{}\" (\"{holder_name}\")",
                holder.text()
            ),
            PlanError::FolderCapacity { after, max } => write!(
                formatter,
                "you would hold {after} folders, max {max} — delete or ungroup a folder first"
            ),
            PlanError::FolderRowSetsNothing { row, .. } => write!(
                formatter,
                "rows[{row}] sets nothing — pass at least one of name, guide."
            ),
            PlanError::NotInFolder { tree, folder } => write!(
                formatter,
                "roadmap \"{}\" is not in the folder \"{}\" — roadmaps names the roadmaps a deleted folder takes \
                 with it, as list_trees with \"folder\" lists them",
                tree.text(),
                folder.text()
            ),
        }
    }
}

// A value as a refusal names it: what it is, and what it says, never a wall of JSON.
pub struct Sent<'a>(&'a Value);

impl<'a> Sent<'a> {
    pub const SHOWN_BYTES: usize = 64;

    pub fn new(value: &'a Value) -> Sent<'a> {
        Sent(value)
    }

    // The sent value as a string, its cap counted in code points; null is not sent.
    pub fn string(&self, path: &str, cap: Option<usize>) -> Result<Option<&'a str>, Refusal> {
        let text = match self.0 {
            Value::Null => return Ok(None),
            Value::String(text) => text.as_str(),
            Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
                return Err(Refusal::WrongType {
                    argument: path.to_owned(),
                    wanted: "a string",
                    given: self.type_name(),
                });
            }
        };

        let chars = text.chars().count();
        match cap {
            Some(cap) if chars > cap => Err(Refusal::TooLong {
                path: path.to_owned(),
                chars,
                cap,
            }),
            Some(_) | None => Ok(Some(text)),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self.0 {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    // A fraction is spelled as C's shortest `%g` that reads back as the same double, as today's sentences spell it.
    pub fn literal(&self) -> String {
        match self.0 {
            Value::Array(_) | Value::Object(_) => format!("an {}", self.type_name()),
            Value::String(text) if text.len() > Self::SHOWN_BYTES => {
                format!("a {}-character string", text.len())
            }
            Value::Number(number) if number.is_f64() => {
                let fraction = number.as_f64().unwrap_or_default();
                let scientific = format!("{fraction:e}");
                let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
                let exponent: i32 = exponent.parse().unwrap_or_default();
                let digits = mantissa.chars().filter(char::is_ascii_digit).count();
                let precision = digits.max(15) as i32;
                if exponent < -4 || exponent >= precision {
                    let sign = if exponent < 0 { '-' } else { '+' };
                    return format!("{mantissa}e{sign}{:02}", exponent.abs());
                }
                format!("{fraction}")
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.0.to_string()
            }
        }
    }
}

// A call's arguments, or one row of them, read by the names its tool publishes; a null is an argument not sent.
pub struct Arguments<'a> {
    values: &'a Map<String, Value>,
    path: String,
}

impl<'a> Arguments<'a> {
    // The cap every id a call sends is held to, a tree's, a step's or a kind's.
    pub const ID_CHARS: usize = StepId::MAX_CHARS;

    pub fn new(sent: &'a Value) -> Result<Arguments<'a>, Refusal> {
        let Value::Object(values) = sent else {
            return Err(Refusal::NotAnObject {
                given: Sent::new(sent).type_name(),
            });
        };

        Ok(Arguments {
            values,
            path: String::new(),
        })
    }

    // `name` as a refusal names it: under the row's path, where the arguments are a row.
    pub fn path(&self, name: &str) -> String {
        match self.path.is_empty() {
            true => name.to_owned(),
            false => format!("{}.{name}", self.path),
        }
    }

    pub fn value(&self, name: &str) -> Option<&'a Value> {
        self.values.get(name).filter(|value| !value.is_null())
    }

    pub fn sent(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    pub fn sent_null(&self, name: &str) -> bool {
        self.values.get(name).is_some_and(Value::is_null)
    }

    // A tree id the store could not hold names no tree, so it is refused as one, quoting what was sent.
    pub fn tree_id(&self) -> Result<TreeId, Refusal> {
        let Some(sent) = self.value("treeId") else {
            return Err(Refusal::MissingTreeId);
        };
        let Some(text) = Sent::new(sent).string("treeId", Some(Self::ID_CHARS))? else {
            return Err(Refusal::MissingTreeId);
        };
        if text.is_empty() {
            return Err(Refusal::MissingTreeId);
        }

        TreeId::new(text).map_err(|_| Refusal::NoSuchTree {
            tree: text.to_owned(),
        })
    }

    pub fn optional_bool(&self, name: &str) -> Result<Option<bool>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        match sent {
            Value::Bool(flag) => Ok(Some(*flag)),
            Value::Null
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => Err(Refusal::WrongType {
                argument: self.path(name),
                wanted: "a boolean",
                given: Sent::new(sent).type_name(),
            }),
        }
    }

    pub fn optional_string(
        &self,
        name: &str,
        cap: Option<usize>,
    ) -> Result<Option<&'a str>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };

        Sent::new(sent).string(&self.path(name), cap)
    }

    pub fn optional_one_of<T: Copy>(
        &self,
        name: &str,
        legal: &[(&'static str, T)],
    ) -> Result<Option<T>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let names: Vec<&'static str> = legal.iter().map(|(legal_name, _)| *legal_name).collect();
        let Value::String(text) = sent else {
            return Err(Refusal::NotAStringOneOf {
                argument: self.path(name),
                given: Sent::new(sent).type_name(),
                legal: names,
            });
        };

        match legal.iter().find(|(legal_name, _)| legal_name == text) {
            Some((_, chosen)) => Ok(Some(*chosen)),
            None => Err(Refusal::NotOneOf {
                path: self.path(name),
                given: Sent::new(sent).literal(),
                legal: names,
            }),
        }
    }

    // The fields `name` asks for, none where it asks for nothing.
    pub fn fields<F: Copy + Ord>(
        &self,
        name: &str,
        vocabulary: &[(&'static str, F)],
    ) -> Result<Option<BTreeSet<F>>, Refusal> {
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let legal: Vec<&'static str> = vocabulary.iter().map(|(field, _)| *field).collect();
        let Value::Array(asked) = sent else {
            return Err(Refusal::FieldsNotAnArray {
                argument: name.to_owned(),
                legal,
            });
        };

        let mut chosen = BTreeSet::new();
        for (index, field) in asked.iter().enumerate() {
            let element = format!("{name}[{index}]");
            let Value::String(field) = field else {
                return Err(Refusal::FieldNotAString { element, legal });
            };
            let Some((_, known)) = vocabulary.iter().find(|(legal_name, _)| legal_name == field)
            else {
                return Err(Refusal::FieldUnknown {
                    element,
                    name: field.clone(),
                    legal,
                });
            };
            chosen.insert(*known);
        }
        Ok(Some(chosen))
    }

    // A string the tool requires: sent, a string, not empty and within its cap.
    pub fn required_string(&self, name: &str, cap: Option<usize>) -> Result<&'a str, Refusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Err(Refusal::MissingArgument { path });
        };
        let Some(text) = Sent::new(sent).string(&path, cap)? else {
            return Err(Refusal::MissingArgument { path });
        };
        if text.is_empty() {
            return Err(Refusal::WrongType {
                argument: path,
                wanted: "a non-empty string",
                given: "\"\"",
            });
        }

        Ok(text)
    }

    // A list of rows, each an object, at most `max` of them, each read under its own path.
    pub fn objects(&self, name: &str, max: usize) -> Result<Option<Vec<Arguments<'a>>>, Refusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let Value::Array(items) = sent else {
            return Err(Refusal::WrongType {
                argument: path,
                wanted: "an array of objects",
                given: Sent::new(sent).type_name(),
            });
        };
        if items.len() > max {
            return Err(Refusal::TooManyItems {
                path,
                items: items.len(),
                max,
            });
        }

        let mut rows = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let path = format!("{path}[{index}]");
            let Value::Object(values) = item else {
                return Err(Refusal::ItemNotAnObject {
                    path,
                    given: Sent::new(item).type_name(),
                });
            };
            rows.push(Arguments { values, path });
        }
        Ok(Some(rows))
    }

    // A list of ids, at most `max` of them, each a non-empty string within the id cap.
    pub fn ids(&self, name: &str, max: usize) -> Result<Option<Vec<&'a str>>, Refusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let Value::Array(items) = sent else {
            return Err(Refusal::WrongType {
                argument: path,
                wanted: "an array of strings",
                given: Sent::new(sent).type_name(),
            });
        };
        if items.len() > max {
            return Err(Refusal::TooManyItems {
                path,
                items: items.len(),
                max,
            });
        }

        let mut ids = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let path = format!("{path}[{index}]");
            let id = match item {
                Value::String(id) if !id.is_empty() => id.as_str(),
                Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Array(_)
                | Value::Object(_) => {
                    return Err(Refusal::ItemNotAString {
                        path,
                        given: Sent::new(item).literal(),
                    });
                }
            };
            Sent::new(item).string(&path, Some(Self::ID_CHARS))?;
            ids.push(id);
        }
        Ok(Some(ids))
    }

    // Links as sent: each an object `{url, label?}` or a url alone, their count and lengths within the caps.
    pub fn links(&self, name: &str) -> Result<Option<Vec<Link>>, Refusal> {
        let path = self.path(name);
        let Some(sent) = self.value(name) else {
            return Ok(None);
        };
        let Value::Array(items) = sent else {
            return Err(Refusal::WrongType {
                argument: path,
                wanted: "an array of links",
                given: Sent::new(sent).type_name(),
            });
        };
        if items.len() > Links::MAX_LINKS {
            return Err(Refusal::TooManyItems {
                path,
                items: items.len(),
                max: Links::MAX_LINKS,
            });
        }

        let mut links = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let path = format!("{path}[{index}]");
            let link = match item {
                Value::String(_) => {
                    let url = Sent::new(item).string(&path, Some(Links::URL_MAX_CHARS))?;
                    Link::new(url.unwrap_or_default().to_owned(), String::new())
                }
                Value::Object(values) => {
                    let row = Arguments {
                        values,
                        path: path.clone(),
                    };
                    let url = row.required_string("url", Some(Links::URL_MAX_CHARS))?;
                    let label = row.optional_string("label", Some(Links::LABEL_MAX_CHARS))?;
                    Link::new(url.to_owned(), label.unwrap_or_default().to_owned())
                }
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => {
                    return Err(Refusal::LinkNotAnObject {
                        path,
                        given: Sent::new(item).type_name(),
                    });
                }
            };
            links.push(link);
        }
        Ok(Some(links))
    }

    // The tree a step is to open, "" for none; an id no tree could hold is no tree of the caller's.
    pub fn opens(&self, name: &str) -> Result<Option<Opens>, Refusal> {
        let Some(opened) = self.optional_string(name, Some(Self::ID_CHARS))? else {
            return Ok(None);
        };
        if opened.is_empty() {
            return Ok(Some(Opens::Nothing));
        }

        match TreeId::new(opened) {
            Ok(tree) => Ok(Some(Opens::Tree(tree))),
            Err(_) => Err(Refusal::OpensNotYours {
                path: self.path(name),
                opens: opened.to_owned(),
            }),
        }
    }

    // Where these arguments sit in the call: empty for the call's own, `updates[2]` for a row.
    pub fn location(&self) -> &str {
        &self.path
    }

    // A step id the tool requires, within the id cap.
    pub fn required_step(&self, name: &str) -> Result<StepId, Refusal> {
        let text = self.required_string(name, Some(Self::ID_CHARS))?;
        let Ok(step) = StepId::new(text) else {
            unreachable!(
                "a sent id of 1 to {} characters is a step id",
                Self::ID_CHARS
            );
        };

        Ok(step)
    }

    pub fn optional_step(&self, name: &str) -> Result<Option<StepId>, Refusal> {
        match self.value(name) {
            Some(_) => self.required_step(name).map(Some),
            None => Ok(None),
        }
    }

    pub fn optional_kind(&self, name: &str) -> Result<Option<KindId>, Refusal> {
        if self.value(name).is_none() {
            return Ok(None);
        }
        let text = self.required_string(name, Some(Self::ID_CHARS))?;
        let Ok(kind) = KindId::new(text) else {
            unreachable!(
                "a sent id of 1 to {} characters is a kind id",
                Self::ID_CHARS
            );
        };

        Ok(Some(kind))
    }

    // A kind the tool names by `id` or its alias `kindId`, the refusal naming the spelling sent.
    pub fn kind_handle(&self) -> Result<KindId, Refusal> {
        let name = match (self.value("id"), self.value("kindId")) {
            (Some(_), _) => "id",
            (None, Some(_)) => "kindId",
            (None, None) => {
                return Err(Refusal::MissingHandle {
                    name: "id",
                    hint: Refusal::KIND_HINT,
                });
            }
        };
        let Some(kind) = self.optional_kind(name)? else {
            unreachable!("a kind handle sent is read");
        };

        Ok(kind)
    }

    // A legend kind as a row or a tool sends it: its id and hue required, its texts within their caps.
    pub fn sent_kind(&self) -> Result<SentKind, Refusal> {
        let kind = self.required_string("id", Some(Arguments::ID_CHARS))?;
        let hues: Vec<(&'static str, Hue)> =
            Hue::palette().into_iter().map(|hue| (hue.name(), hue)).collect();
        let Some(hue) = self.optional_one_of("hue", &hues)? else {
            return Err(Refusal::MissingArgument {
                path: self.path("hue"),
            });
        };
        let label = self.optional_string("label", Some(KindLabel::MAX_CHARS))?;
        let description = self.optional_string("description", Some(KindDescription::MAX_CHARS))?;

        let Ok(kind) = KindId::new(kind) else {
            unreachable!(
                "a sent id of 1 to {} characters is a kind id",
                Arguments::ID_CHARS
            );
        };
        let mut sent = SentKind::new(kind, hue);
        if let Some(label) = label {
            let label = KindLabel::new(label).map_err(|error| Refusal::TextsTooLong {
                texts: vec![SentText::new(self.path("label"), error)],
            })?;
            sent = sent.with_label(label);
        }
        if let Some(description) = description {
            let description =
                KindDescription::new(description).map_err(|error| Refusal::TextsTooLong {
                    texts: vec![SentText::new(self.path("description"), error)],
                })?;
            sent = sent.with_description(description);
        }
        Ok(sent)
    }

    // `kinds`: the legend a new roadmap is born with, none where none is sent.
    pub fn born_legend(&self, tool: Tool) -> Result<Option<BornLegend>, Refusal> {
        let Some(rows) = self.objects("kinds", Roadmap::MAX_KINDS)? else {
            return Ok(None);
        };

        let mut kinds = Vec::with_capacity(rows.len());
        for row in &rows {
            kinds.push(row.sent_kind()?);
        }
        BornLegend::new(kinds).map(Some).map_err(|error| Refusal::Plan { tool, error })
    }

    // A folder of the caller's to file a roadmap in, `""` for out of every folder.
    pub fn filing(&self, name: &str) -> Result<Option<Filing>, Refusal> {
        let Some(sent) = self.optional_string(name, Some(ListTrees::FOLDER_CHARS))? else {
            return Ok(None);
        };
        if sent.is_empty() {
            return Ok(Some(Filing::Out));
        }

        let folder = FolderId::new(sent).map_err(|_| Refusal::NoSuchFolder {
            folder: sent.to_owned(),
        })?;
        Ok(Some(Filing::Into(folder)))
    }

    pub fn step_ids(&self, name: &str, max: usize) -> Result<Option<Vec<StepId>>, Refusal> {
        let Some(ids) = self.ids(name, max)? else {
            return Ok(None);
        };

        let mut steps = Vec::with_capacity(ids.len());
        for id in ids {
            let Ok(step) = StepId::new(id) else {
                unreachable!(
                    "a sent id of 1 to {} characters is a step id",
                    Self::ID_CHARS
                );
            };
            steps.push(step);
        }
        Ok(Some(steps))
    }

    // The seq the caller read, refused as sent when it is anything but a whole number from zero up, null included.
    pub fn expected_seq(&self) -> Result<Option<TreeSeq>, Refusal> {
        let Some(sent) = self.values.get("expectedSeq") else {
            return Ok(None);
        };

        match sent.as_u64() {
            Some(seq) => Ok(Some(TreeSeq::new(seq))),
            None => Err(Refusal::ExpectedSeq),
        }
    }

    // The id a resend is sent under: a string within the request cap that holds no part mark.
    pub fn request_id(&self) -> Result<Option<RequestId>, Refusal> {
        let Some(sent) = self.value("requestId") else {
            return Ok(None);
        };
        let Some(text) = Sent::new(sent).string("requestId", Some(RequestId::MAX_CHARS))? else {
            return Ok(None);
        };
        if text.is_empty() {
            return Err(Refusal::WrongType {
                argument: "requestId".to_owned(),
                wanted: "a non-empty string",
                given: "\"\"",
            });
        }
        if text.contains(RequestId::PART_MARK) {
            return Err(Refusal::RequestIdMark);
        }

        RequestId::new(text).map(Some).map_err(|_| Refusal::RequestIdMark)
    }

    // The arguments but the request, as the engine tells one call from another: sorted keys, one text.
    pub fn sent_but_request(&self) -> String {
        let mut sent = self.values.clone();
        sent.remove("requestId");

        Value::Object(sent).to_string()
    }

    // A whole page size, a fraction cut down to its whole part.
    pub fn limit(&self, default: usize, max: usize) -> Result<usize, Refusal> {
        let Some(sent) = self.value("limit") else {
            return Ok(default);
        };
        let refused = Refusal::LimitOutOfRange {
            given: Sent::new(sent).literal(),
            max,
        };

        let Some(number) = sent.as_f64() else {
            return Err(refused);
        };
        if !(1.0..=max as f64).contains(&number) {
            return Err(refused);
        }
        Ok(number as usize)
    }

    pub fn cursor(&self) -> Option<&'a str> {
        self.value("cursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty())
    }

    // The ids asked for, in the order asked, each once.
    pub fn node_ids(&self, max: usize) -> Result<Vec<&'a str>, Refusal> {
        let count_refused = Refusal::NodeIdCount { max };
        let Some(Value::Array(sent)) = self.value("nodeIds") else {
            return Err(count_refused);
        };
        if sent.is_empty() || sent.len() > max {
            return Err(count_refused);
        }

        let mut ids: Vec<&'a str> = Vec::with_capacity(sent.len());
        for (index, id) in sent.iter().enumerate() {
            let path = format!("nodeIds[{index}]");
            let Some(id) = Sent::new(id).string(&path, Some(Self::ID_CHARS))? else {
                return Err(Refusal::WrongType {
                    argument: path,
                    wanted: "a string",
                    given: "null",
                });
            };
            if id.is_empty() {
                return Err(Refusal::WrongType {
                    argument: path,
                    wanted: "a non-empty string",
                    given: "\"\"",
                });
            }
            if ids.contains(&id) {
                return Err(Refusal::NodeIdRepeated { id: id.to_owned() });
            }
            ids.push(id);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use domain::errors::UnconfirmedBranch;
    use domain::records::{Kind, Parent};
    use domain::time::RecordStamp;
    use serde_json::json;

    use super::*;

    #[test]
    fn every_refusal_is_worded_once_from_the_values_that_decided_it() {
        let fields = vec!["id", "label"];
        let refusals = [
            (Tool::GetTree, Refusal::NoSuchTool),
            (Tool::GetTree, Refusal::NotGranted { grant: Grant::Read }),
            (
                Tool::GetTree,
                Refusal::UnknownArgument {
                    path: "nodeId".to_owned(),
                    holder: None,
                    declared: vec!["treeId".to_owned(), "fields".to_owned()],
                },
            ),
            (
                Tool::GetNodes,
                Refusal::UnknownArgument {
                    path: "fields[0].name".to_owned(),
                    holder: Some("fields[0]".to_owned()),
                    declared: vec![],
                },
            ),
            (Tool::GetTree, Refusal::NotAnObject { given: "string" }),
            (Tool::GetProgress, Refusal::MissingTreeId),
            (
                Tool::FindNodes,
                Refusal::WrongType {
                    argument: "owns".to_owned(),
                    wanted: "a boolean",
                    given: "string",
                },
            ),
            (
                Tool::GetNodes,
                Refusal::TooLong {
                    path: "nodeIds[0]".to_owned(),
                    chars: 130,
                    cap: 128,
                },
            ),
            (
                Tool::FindNodes,
                Refusal::NotOneOf {
                    path: "state".to_owned(),
                    given: "\"done\"".to_owned(),
                    legal: vec!["locked", "available", "complete"],
                },
            ),
            (
                Tool::FindNodes,
                Refusal::NotAStringOneOf {
                    argument: "color".to_owned(),
                    given: "number",
                    legal: vec!["gold", "sky"],
                },
            ),
            (
                Tool::GetTree,
                Refusal::FieldsNotAnArray {
                    argument: "kindFields".to_owned(),
                    legal: fields.clone(),
                },
            ),
            (
                Tool::GetNodes,
                Refusal::FieldNotAString {
                    element: "fields[1]".to_owned(),
                    legal: fields.clone(),
                },
            ),
            (
                Tool::GetProgress,
                Refusal::FieldUnknown {
                    element: "fields[0]".to_owned(),
                    name: "colour".to_owned(),
                    legal: fields,
                },
            ),
            (
                Tool::GetTree,
                Refusal::LimitOutOfRange {
                    given: "0".to_owned(),
                    max: 1000,
                },
            ),
            (
                Tool::FindNodes,
                Refusal::CursorUnknown {
                    cursor: "Big task".to_owned(),
                },
            ),
            (Tool::GetNodes, Refusal::NodeIdCount { max: 200 }),
            (
                Tool::GetNodes,
                Refusal::NodeIdRepeated {
                    id: "Big task".to_owned(),
                },
            ),
            (
                Tool::GetDiagnostics,
                Refusal::NoSuchTree {
                    tree: "t_00000000000000ff".to_owned(),
                },
            ),
            (
                Tool::ListTrees,
                Refusal::NoSuchFolder {
                    folder: "f_00000000000000ff".to_owned(),
                },
            ),
            (Tool::GetNodes, Refusal::AnswerTooLarge { cap: 262144 }),
            (Tool::GetTree, Refusal::Failed),
        ];

        let mut sentences: Vec<String> =
            refusals.iter().map(|(tool, refusal)| refusal.sentence(*tool)).collect();
        sentences.push(Refusal::no_such_tool("roadmap_nope"));

        assert_eq!(
            sentences,
            [
                "roadmap_get_tree: no such tool on this server — call tools/list for the whole surface.",
                "roadmap_get_tree: this connection was not granted roadmap:read, so it cannot run this tool. \
                 Reconnect and approve that level.",
                "roadmap_get_tree: unknown argument \"nodeId\". This tool takes: treeId, fields.",
                "roadmap_get_nodes: unknown argument \"fields[0].name\". fields[0] takes: no arguments.",
                "roadmap_get_tree: arguments must be a JSON object of this tool's named arguments, got string",
                "roadmap_get_progress: missing required argument \"treeId\". Call list_trees to see the roadmaps you own \
                 and their ids.",
                "roadmap_find_nodes: argument \"owns\" must be a boolean, got string",
                "roadmap_get_nodes: nodeIds[0] is 130 characters, 2 over the 128 cap",
                "roadmap_find_nodes: state \"done\" is not one of {locked, available, complete}",
                "roadmap_find_nodes: argument \"color\" must be a string, got number, one of {gold, sky}",
                "roadmap_get_tree: argument \"kindFields\" must be an array of field names, one of {id, label}",
                "roadmap_get_nodes: fields[1] must be a string, one of {id, label}",
                "roadmap_get_progress: fields[0] \"colour\" is not one of {id, label}",
                "roadmap_get_tree: argument \"limit\" must be a number between 1 and 1000, got 0",
                "roadmap_find_nodes: cursor \"Big task\" names no node in this result set. Call again without a cursor to \
                 walk it from the start.",
                "roadmap_get_nodes: nodeIds must contain 1 to 200 unique node ids",
                "roadmap_get_nodes: nodeIds repeats \"Big task\"",
                "roadmap_get_diagnostics: no such tree \"t_00000000000000ff\"",
                "roadmap_list_trees: no folder \"f_00000000000000ff\" of yours. Call list_trees without \"folder\" to see each \
                 roadmap's folder.",
                "roadmap_get_nodes: response exceeds the 262144-byte limit; retry with fewer nodeIds or fewer fields \
                 (summary instead of description). No nodes were omitted silently.",
                "roadmap_get_tree: that call failed inside the server. The outcome may be uncertain; read the affected \
                 records before retrying. The detail is in the server log.",
                "roadmap_nope: no such tool on this server — call tools/list for the whole surface.",
            ]
        );
    }

    #[test]
    fn a_sent_value_is_judged_by_code_points_and_quoted_as_the_sentence_spells_it() {
        let sent = json!({
            "treeId": "t_1",
            "limit": 1e-7,
            "nodeIds": ["Big task", "Big task"],
            "fields": ["id", 12],
            "color": "x".repeat(70),
            "state": 12,
            "owns": null,
            "query": "é".repeat(129),
            "prerequisites": "Big task",
            "links": 12,
        });
        let arguments = Arguments::new(&sent).unwrap();
        let hues = [("gold", 0), ("sky", 1)];
        let fields = [("id", 0), ("label", 1)];

        let refusals = [
            arguments.tree_id().err(),
            arguments.limit(200, 1000).err(),
            arguments.node_ids(200).err(),
            arguments.fields("fields", &fields).err(),
            arguments.optional_one_of("color", &hues).err(),
            arguments.optional_one_of("state", &hues).err(),
            arguments.optional_string("query", Some(Arguments::ID_CHARS)).err(),
            arguments.ids("prerequisites", 200).err(),
            arguments.links("links").err(),
        ];
        let accepted = (
            arguments.optional_bool("owns"),
            arguments.optional_string("query", None).map(|query| query.map(str::len)),
            Arguments::new(&json!({"treeId": "", "limit": 2.9}))
                .map(|empty| (empty.tree_id(), empty.limit(200, 1000))),
        );
        let literals = [json!(0.1), json!(1e300), json!(-3), json!(true), json!([1])]
            .map(|value| Sent::new(&value).literal());

        assert_eq!(
            refusals,
            [
                Some(Refusal::NoSuchTree {
                    tree: "t_1".to_owned()
                }),
                Some(Refusal::LimitOutOfRange {
                    given: "1e-07".to_owned(),
                    max: 1000
                }),
                Some(Refusal::NodeIdRepeated {
                    id: "Big task".to_owned()
                }),
                Some(Refusal::FieldNotAString {
                    element: "fields[1]".to_owned(),
                    legal: vec!["id", "label"]
                }),
                Some(Refusal::NotOneOf {
                    path: "color".to_owned(),
                    given: "a 70-character string".to_owned(),
                    legal: vec!["gold", "sky"]
                }),
                Some(Refusal::NotAStringOneOf {
                    argument: "state".to_owned(),
                    given: "number",
                    legal: vec!["gold", "sky"]
                }),
                Some(Refusal::TooLong {
                    path: "query".to_owned(),
                    chars: 129,
                    cap: 128
                }),
                Some(Refusal::WrongType {
                    argument: "prerequisites".to_owned(),
                    wanted: "an array of strings",
                    given: "string"
                }),
                Some(Refusal::WrongType {
                    argument: "links".to_owned(),
                    wanted: "an array of links",
                    given: "number"
                }),
            ]
        );
        assert_eq!(
            accepted,
            (
                Ok(None),
                Ok(Some(258)),
                Ok((Err(Refusal::MissingTreeId), Ok(2)))
            )
        );
        assert_eq!(literals, ["0.1", "1e+300", "-3", "true", "an array"]);
    }

    #[test]
    fn a_write_refusal_names_what_the_caller_sends_next() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let guide = EditPart::Edited(BTreeSet::from([MetaRegister::Guide]));
        let title_and_guide =
            EditPart::Edited(BTreeSet::from([MetaRegister::Title, MetaRegister::Guide]));

        let refusals = [
            (
                Tool::ChangeEdges,
                Refusal::SeqConflict {
                    expected: TreeSeq::new(10),
                    current: TreeSeq::new(12),
                },
            ),
            (Tool::CreateNode, Refusal::NotYours),
            (Tool::CreateNode, Refusal::RequestConflict),
            (Tool::CreateNode, Refusal::RequestIdMark),
            (
                Tool::DeleteNode,
                Refusal::EngineRefused {
                    code: "too-large".to_owned(),
                },
            ),
            (
                Tool::UpdateNodes,
                Refusal::EngineRefusedPartly {
                    tool: Tool::UpdateNodes,
                    code: "too-large".to_owned(),
                    written: vec![EditPart::Edited(BTreeSet::new())],
                    refused: vec![EditPart::Own],
                },
            ),
            (
                Tool::UpdateTree,
                Refusal::EngineRefusedPartly {
                    tool: Tool::UpdateTree,
                    code: "stale".to_owned(),
                    written: vec![EditPart::Account],
                    refused: vec![EditPart::Reached(tree), guide.clone()],
                },
            ),
            (
                Tool::CreateNode,
                Refusal::EngineRefusedEarlier {
                    tool: Tool::CreateNode,
                    code: "too-large".to_owned(),
                },
            ),
            (
                Tool::CreateNode,
                Refusal::OpensGone {
                    tree: "t_0000000000000002".to_owned(),
                },
            ),
            (
                Tool::ChangeEdges,
                Refusal::Busy {
                    tool: Tool::ChangeEdges,
                    resend: Resend::Same,
                },
            ),
            (
                Tool::DeleteNode,
                Refusal::Busy {
                    tool: Tool::DeleteNode,
                    resend: Resend::Finish(vec![EditPart::Edited(BTreeSet::new()), EditPart::Own]),
                },
            ),
            (
                Tool::CreateSubtree,
                Refusal::Busy {
                    tool: Tool::CreateSubtree,
                    resend: Resend::Finish(vec![EditPart::Account, EditPart::Reached(tree)]),
                },
            ),
            (
                Tool::DeleteNode,
                Refusal::Busy {
                    tool: Tool::DeleteNode,
                    resend: Resend::AfterReading(vec![
                        EditPart::Edited(BTreeSet::new()),
                        EditPart::Own,
                    ]),
                },
            ),
            (
                Tool::UpdateTree,
                Refusal::Busy {
                    tool: Tool::UpdateTree,
                    resend: Resend::AfterReading(vec![guide, EditPart::Reached(tree)]),
                },
            ),
            (
                Tool::UpdateTree,
                Refusal::Busy {
                    tool: Tool::UpdateTree,
                    resend: Resend::Finish(vec![EditPart::Account, title_and_guide]),
                },
            ),
            (
                Tool::CreateTree,
                Refusal::Busy {
                    tool: Tool::CreateTree,
                    resend: Resend::Uncertain,
                },
            ),
            (
                Tool::ChangeEdges,
                Refusal::Busy {
                    tool: Tool::ChangeEdges,
                    resend: Resend::Uncertain,
                },
            ),
            (
                Tool::UpdateFolders,
                Refusal::Busy {
                    tool: Tool::UpdateFolders,
                    resend: Resend::Uncertain,
                },
            ),
            (
                Tool::UpdateNodes,
                Refusal::Busy {
                    tool: Tool::UpdateNodes,
                    resend: Resend::Running,
                },
            ),
            (
                Tool::ImportSubgraph,
                Refusal::DescriptionBytes {
                    bytes: 786_532,
                    cap: 786_432,
                },
            ),
            (
                Tool::UpdateNodes,
                Refusal::MissingOneOf {
                    path: "updates[0].color".to_owned(),
                    legal: vec!["olive", "plum"],
                },
            ),
            (
                Tool::UpdateNodes,
                Refusal::NotAnArray {
                    path: "updates[0].links".to_owned(),
                },
            ),
            (Tool::DeleteNode, Refusal::NodeFormMissing),
            (Tool::DeleteNode, Refusal::NodeFormsBoth),
            (Tool::DeleteNode, Refusal::NodeIdsEmpty),
            (
                Tool::DeleteNode,
                Refusal::Plan {
                    tool: Tool::DeleteNode,
                    error: PlanError::UnknownSteps {
                        tree,
                        steps: vec![
                            StepId::new("Big task").unwrap(),
                            StepId::new("Small task").unwrap(),
                        ],
                    },
                },
            ),
            (
                Tool::ChangeEdges,
                Refusal::Plan {
                    tool: Tool::ChangeEdges,
                    error: PlanError::RowCount {
                        list: RowList::EdgeChanges,
                        rows: 0,
                        max_rows: 500,
                    },
                },
            ),
        ];

        let sentences: Vec<String> =
            refusals.iter().map(|(tool, refusal)| refusal.sentence(*tool)).collect();
        let outcomes: Vec<&str> = refusals.iter().map(|(_, refusal)| refusal.outcome()).collect();

        assert_eq!(
            sentences,
            [
                "roadmap_change_edges: expectedSeq conflict: requested 10, current seq is 12. Nothing changed; read \
                 get_nodes or get_tree and retry with the current seq.",
                "roadmap_create_node: this tree belongs to another account. Call list_trees to see the roadmaps you \
                 own.",
                "roadmap_create_node: this requestId was sent before with other arguments; nothing was written. Send \
                 a new requestId for a new call.",
                "roadmap_create_node: requestId must not contain \"#\" — send any other id of your choosing",
                "roadmap_delete_node: the roadmap refused this write (too-large); nothing was written.",
                "roadmap_update_nodes: the roadmap wrote the tree, then refused your own marks or pointers \
                 (too-large): that part was not written. Read the tree with get_tree before sending it again.",
                "roadmap_update_tree: the roadmap wrote its folder, then refused its title on the step that holds it \
                 and its guide (stale): those parts were not written. Read the tree with get_tree before sending it \
                 again.",
                "roadmap_create_node: this requestId was answered before: the roadmap refused that send (too-large), \
                 which may have written part of it, and each send under it answers so. Read the tree with get_tree \
                 before sending it again.",
                "roadmap_create_node: the tree \"t_0000000000000002\" this call opens was deleted before its pointers \
                 were written: the call wrote the tree, and none of your own marks or pointers. Read the tree with \
                 get_tree before sending them again.",
                "roadmap_change_edges: the roadmap is busy just now and this send wrote nothing. Send the same call \
                 again in a moment.",
                "roadmap_delete_node: the roadmap is busy just now, and this call may have written the tree, and \
                 perhaps your own marks or pointers. Send the same call again with the same requestId in a moment and \
                 it finishes what began.",
                "roadmap_create_subtree: the roadmap is busy just now, and this call may have written the subtree on \
                 its step, and perhaps the subtree's legend. Send the same call again with the same requestId in a \
                 moment and it finishes what began.",
                "roadmap_delete_node: the roadmap is busy just now, and this call, sent without a requestId, may have \
                 written the tree, and perhaps your own marks or pointers. Read the tree with get_tree before sending \
                 it again. Send it with a requestId, and a resend finishes what began.",
                "roadmap_update_tree: the roadmap is busy just now, and this call, sent without a requestId, may have \
                 written its guide, and perhaps its title on the step that holds it. Read the tree with get_tree \
                 before sending it again. Send it with a requestId, and a resend finishes what began.",
                "roadmap_update_tree: the roadmap is busy just now, and this call may have written its folder, and \
                 perhaps its title and guide. Send the same call again with the same requestId in a moment and it \
                 finishes what began.",
                "roadmap_create_tree: the roadmap failed while writing this call, so it may have been written. Read \
                 your roadmaps and folders with list_trees before sending it again.",
                "roadmap_change_edges: the roadmap failed while writing this call, so it may have been written. Read \
                 the tree with get_tree before sending it again.",
                "roadmap_update_folders: the roadmap failed while writing this call, so it may have been written. \
                 Read your roadmaps and folders with list_trees before sending it again.",
                "roadmap_update_nodes: another send of this requestId is still running, and it may have written. Send \
                 the same call again with the same requestId in a moment and it answers what that send wrote.",
                "roadmap_import_subgraph: nodes carries 786532 bytes of description text, 100 over the 786432-byte \
                 cap one call may carry — split the import",
                "roadmap_update_nodes: missing required argument \"updates[0].color\", one of {olive, plum}",
                "roadmap_update_nodes: updates[0].links must be an array",
                "roadmap_delete_node: missing required argument \"nodeId\" (or a \"nodeIds\" list of 1 to 200 ids). \
                 Call get_tree with fields [\"id\",\"label\"] to list the ids this tree has.",
                "roadmap_delete_node: pass a single \"nodeId\" or a \"nodeIds\" list, not both — one form names what \
                 this call deletes.",
                "roadmap_delete_node: argument \"nodeIds\" is an empty list — pass at least one id to delete.",
                "roadmap_delete_node: no node in this tree is named \"Big task\", \"Small task\" — nothing was \
                 deleted. Call get_tree with fields [\"id\",\"label\"] to list the ids this tree has.",
                "roadmap_change_edges: add and remove must contain 1 to 500 edges in total. Call get_tree with fields \
                 [\"id\",\"prerequisites\"] to list the edges this tree has.",
            ]
        );
        assert_eq!(
            outcomes,
            [
                "refused",
                "refused",
                "request-conflict",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "busy",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused",
                "refused"
            ]
        );
    }

    // The plan refusals no step of the MCP transcript meets, each as the tool that plans it answers.
    #[test]
    fn a_plan_refusal_is_worded_by_the_lists_and_ids_of_the_tool_that_planned_it() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let subtree = TreeId::new("t_0000000000000002").unwrap();
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let big_task = StepId::new("big-task").unwrap();
        let small_task = StepId::new("small-task").unwrap();
        let build = KindId::new("build").unwrap();
        let learn = KindId::new("learn").unwrap();

        let legend = vec![
            Kind::new(build.clone(), RecordStamp::Unstamped).with_label("Build".to_owned()),
            Kind::new(learn.clone(), RecordStamp::Unstamped),
        ];
        let place = Parent::new(tree, big_task.clone());
        let many_unnamed = (0..12).map(|row| Unnamed::new(Some(row), Some(big_task.clone())));

        let refusals = [
            (
                Tool::DeleteNode,
                PlanError::Refused(PlanRefusal::BranchUnconfirmed {
                    tree,
                    unconfirmed: vec![
                        UnconfirmedBranch::new(big_task.clone(), subtree),
                        UnconfirmedBranch::new(small_task.clone(), tree),
                    ],
                }),
            ),
            (
                Tool::DeleteTree,
                PlanError::Refused(PlanRefusal::Rule(RuleRefusal::NotARoot {
                    tree: subtree,
                    place: place.clone(),
                    root: tree,
                    write: RootWrite::Deletion,
                })),
            ),
            (
                Tool::UpdateTree,
                PlanError::Refused(PlanRefusal::Rule(RuleRefusal::NotARoot {
                    tree: subtree,
                    place,
                    root: tree,
                    write: RootWrite::Folder,
                })),
            ),
            (Tool::CreateTree, PlanError::EmptyLegend),
            (
                Tool::ChangeEdges,
                PlanError::RowCount {
                    list: RowList::EdgeChanges,
                    rows: 600,
                    max_rows: 500,
                },
            ),
            (
                Tool::UpdateFolders,
                PlanError::RowCount {
                    list: RowList::FolderRows,
                    rows: 60,
                    max_rows: 50,
                },
            ),
            (
                Tool::UpdateNodes,
                PlanError::RepeatedStep {
                    list: RowList::Updates,
                    row: 1,
                    step: big_task.clone(),
                    first_row: 0,
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::RepeatedStep {
                    list: RowList::Nodes,
                    row: 1,
                    step: big_task.clone(),
                    first_row: 0,
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::RepeatedKind {
                    row: 1,
                    kind: build.clone(),
                    first_row: 0,
                },
            ),
            (
                Tool::ChangeEdges,
                PlanError::RepeatedEdge {
                    from: big_task.clone(),
                    to: small_task.clone(),
                    first: EdgeList::Remove,
                    again: EdgeList::Remove,
                },
            ),
            (Tool::UpdateNodes, PlanError::NoLinksAdded { row: 0 }),
            (
                Tool::UpdateNodes,
                PlanError::OutOfOrderUnmarked {
                    step: big_task.clone(),
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::TombstoneAlsoSent {
                    steps: vec![big_task.clone(), small_task.clone()],
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::TombstonePrerequisite {
                    row: 0,
                    step: big_task.clone(),
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::UnknownSteps {
                    tree,
                    steps: vec![big_task.clone()],
                },
            ),
            (
                Tool::CreateNode,
                PlanError::UnknownKind {
                    row: None,
                    kind: learn.clone(),
                    legend: vec![],
                },
            ),
            (
                Tool::UpdateNodes,
                PlanError::UnknownKind {
                    row: Some(0),
                    kind: learn.clone(),
                    legend: vec![build.clone()],
                },
            ),
            (
                Tool::UpdateNodes,
                PlanError::HueMismatch {
                    row: Some(0),
                    kind: build.clone(),
                    hue: Hue::Terracotta,
                    color: Hue::Sky,
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::UnnamedHue {
                    steps: many_unnamed.collect(),
                    legend,
                    legend_of_the_batch: true,
                },
            ),
            (
                Tool::UpdateNodes,
                PlanError::Links {
                    row: Some(0),
                    mode: LinksMode::Add,
                    error: LinksError::TooMany {
                        links: 40,
                        max_links: 32,
                    },
                },
            ),
            (
                Tool::UpdateNodes,
                PlanError::Links {
                    row: Some(0),
                    mode: LinksMode::Add,
                    error: LinksError::NotShown { index: 0 },
                },
            ),
            (
                Tool::CreateNode,
                PlanError::Links {
                    row: None,
                    mode: LinksMode::Replace,
                    error: LinksError::Repeated { index: 1, first: 0 },
                },
            ),
            (
                Tool::CreateNode,
                PlanError::Links {
                    row: None,
                    mode: LinksMode::Replace,
                    error: LinksError::Url {
                        index: 0,
                        error: TextError::Nul,
                    },
                },
            ),
            (
                Tool::CreateNode,
                PlanError::OverCapacity {
                    tree,
                    capacity: Capacity::Steps,
                    after: 2001,
                    max: 2000,
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::OverCapacity {
                    tree,
                    capacity: Capacity::Steps,
                    after: 2010,
                    max: 2000,
                },
            ),
            (
                Tool::ChangeEdges,
                PlanError::OverCapacity {
                    tree,
                    capacity: Capacity::Edges,
                    after: 8010,
                    max: 8000,
                },
            ),
            (
                Tool::ImportSubgraph,
                PlanError::OverCapacity {
                    tree,
                    capacity: Capacity::Kinds,
                    after: 8,
                    max: 6,
                },
            ),
            (
                Tool::UpdateKind,
                PlanError::NothingToSet {
                    kind: build.clone(),
                },
            ),
            (Tool::CreateTree, PlanError::TreeIdTaken { tree }),
            (Tool::UpdateTree, PlanError::TreeEditEmpty),
            (Tool::UpdateTree, PlanError::BlankTitle),
            (Tool::UpdateFolders, PlanError::FolderIdTaken { folder }),
            (
                Tool::UpdateFolders,
                PlanError::FolderNameTaken {
                    name: "Work".to_owned(),
                    holder: folder,
                    holder_name: "work".to_owned(),
                },
            ),
            (
                Tool::UpdateFolders,
                PlanError::FolderCapacity {
                    after: 110,
                    max: 100,
                },
            ),
            (
                Tool::UpdateFolders,
                PlanError::FolderRowSetsNothing { row: 0, folder },
            ),
            (Tool::UpdateFolders, PlanError::NotInFolder { tree, folder }),
        ];

        let mut sentences: Vec<String> = refusals
            .into_iter()
            .map(|(tool, error)| Refusal::Plan { tool, error }.sentence(tool))
            .collect();
        let sent_before_a_plan = [
            (
                Tool::UpdateNodes,
                Refusal::DescriptionsBoth {
                    row: "updates[0]".to_owned(),
                },
            ),
            (
                Tool::UpdateNodes,
                Refusal::LinksBoth {
                    row: "updates[0]".to_owned(),
                },
            ),
            (
                Tool::UpdateFolders,
                Refusal::TextsTooLong {
                    texts: vec![SentText::new("rows[0].name".to_owned(), TextError::Blank)],
                },
            ),
            (
                Tool::DeleteTree,
                Refusal::Busy {
                    tool: Tool::DeleteTree,
                    resend: Resend::Finish(vec![EditPart::Account, EditPart::Own]),
                },
            ),
        ];
        sentences.extend(sent_before_a_plan.iter().map(|(tool, refusal)| refusal.sentence(*tool)));

        assert_eq!(
            sentences,
            [
                "roadmap_delete_node: step \"big-task\" owns the subtree \"t_0000000000000002\"; step \"small-task\" \
                 owns the subtree \"t_0000000000000001\". Deleting a step that owns a subtree hides that subtree and \
                 everything under it until the step is revived; pass branches: [\"t_0000000000000002\", \
                 \"t_0000000000000001\"] to take them with their steps. Nothing was deleted.",
                "roadmap_delete_tree: this tree is a subtree: it hangs from step \"big-task\" of \
                 \"t_0000000000000001\" under the roadmap \"t_0000000000000001\", and goes and comes back with that \
                 step. Delete the step with delete_node, naming this tree in its branches, and revive the step to \
                 bring it back.",
                "roadmap_update_tree: \"t_0000000000000002\" is a subtree: it hangs from step \"big-task\" of \
                 \"t_0000000000000001\" and sits in the folder of its roadmap \"t_0000000000000001\" — file that \
                 roadmap instead",
                "roadmap_create_tree: kinds, when sent, names at least one kind — leave it out for the default \
                 legend",
                "roadmap_change_edges: add and remove must contain 1 to 500 edges in total",
                "roadmap_update_folders: rows has 60 items, max 50",
                "roadmap_update_nodes: updates repeats nodeId \"big-task\"",
                "roadmap_import_subgraph: nodes[1].id \"big-task\" is already used by nodes[0] — an id names one \
                 node per batch",
                "roadmap_import_subgraph: kinds[1].id \"build\" is already used by kinds[0] — an id names one kind \
                 per batch",
                "roadmap_change_edges: remove repeats edge \"big-task\" -> \"small-task\"",
                "roadmap_update_nodes: updates[0].addLinks, when sent, names at least one link — leave it out to \
                 keep the node's links as they are",
                "roadmap_update_nodes: \"big-task\": outOfOrder acknowledges completing a node before its \
                 prerequisites, so it rides status \"complete\" only",
                "roadmap_import_subgraph: tombstone names \"big-task\", \"small-task\", which nodes[] also carries — \
                 an id is upserted or tombstoned, never both",
                "roadmap_import_subgraph: nodes[0].prerequisites names \"big-task\", which tombstone deletes in this \
                 same call — drop it from one of them",
                "roadmap_import_subgraph: tombstone names \"big-task\", which this tree does not hold. Call get_tree \
                 with fields [\"id\",\"label\"] to list the ids this tree has.",
                "roadmap_create_node: kind \"learn\" is not a kind of this tree, whose legend holds none — add one \
                 with roadmap_add_kind first",
                "roadmap_update_nodes: updates[0].kind \"learn\" is not a kind of this tree; its legend holds \
                 \"build\"",
                "roadmap_update_nodes: updates[0].kind \"build\" wears terracotta, but updates[0].color is \"sky\" — \
                 send one of the two, or both when they agree",
                "roadmap_import_subgraph: nodes[0] \"big-task\", nodes[1] \"big-task\", nodes[2] \"big-task\", \
                 nodes[3] \"big-task\", nodes[4] \"big-task\", nodes[5] \"big-task\", nodes[6] \"big-task\", \
                 nodes[7] \"big-task\", nodes[8] \"big-task\", nodes[9] \"big-task\" and 2 more name neither \
                 \"kind\" nor \"color\", and no kind of the legend this batch would leave wears terracotta, the hue \
                 a new node takes without them — name one of that legend's kinds for each: \"build\" (Build), \
                 \"learn\"",
                "roadmap_update_nodes: links would hold 40 links, 8 over the 32 cap",
                "roadmap_update_nodes: updates[0].addLinks[0].url must start with http:, https: or mailto:, the \
                 links a person can open",
                "roadmap_create_node: links[1].url repeats links[0].url — send each link once",
                "roadmap_create_node: links[0].url cannot contain a NUL character",
                "roadmap_create_node: tree is at node capacity (2000 nodes) — delete a node before adding another",
                "roadmap_import_subgraph: this tree would hold 2010 nodes, max 2000 — split it across roadmaps, or \
                 delete what it has outgrown",
                "roadmap_change_edges: this tree would hold 8010 edges, max 8000 — remove edges with change_edges \
                 before adding more",
                "roadmap_import_subgraph: this import would leave 8 kinds in the legend, max 6",
                "roadmap_update_kind: nothing to set — pass at least one of \"label\", \"description\", \"hue\".",
                "roadmap_create_tree: the roadmap id \"t_0000000000000001\" is taken already. Send the call again \
                 with another requestId.",
                "roadmap_update_tree: nothing to set — pass at least one of \"title\", \"guide\", \"folder\".",
                "roadmap_update_tree: title must not be blank",
                "roadmap_update_folders: the folder id \"f_0000000000000001\" is taken already. Send the call again \
                 with another requestId.",
                "roadmap_update_folders: a folder name is one per account, and \"Work\" is taken by your folder \
                 \"f_0000000000000001\" (\"work\")",
                "roadmap_update_folders: you would hold 110 folders, max 100 — delete or ungroup a folder first",
                "roadmap_update_folders: rows[0] sets nothing — pass at least one of name, guide.",
                "roadmap_update_folders: roadmap \"t_0000000000000001\" is not in the folder \"f_0000000000000001\" \
                 — roadmaps names the roadmaps a deleted folder takes with it, as list_trees with \"folder\" lists \
                 them",
                "roadmap_update_nodes: updates[0]: \"description\" and \"appendDescription\" are both given — pass \
                 one: description replaces the body, appendDescription joins onto it.",
                "roadmap_update_nodes: updates[0]: \"links\" and \"addLinks\" are both given — pass one: links \
                 replaces the set, addLinks joins onto it.",
                "roadmap_update_folders: rows[0].name holds nothing but white space",
                "roadmap_delete_tree: the roadmap is busy just now, and this call may have written your list of \
                 roadmaps, and perhaps your own marks or pointers. Send the same call again with the same requestId \
                 in a moment and it finishes what began.",
            ]
        );
    }
}
