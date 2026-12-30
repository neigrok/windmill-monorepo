use product_roadmap::coach::{CoachMessage, Payload};
use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::Json;

use crate::coach::ability::RoadmapAbility;
use crate::coach::records::facts::CallFacts;
use crate::coach::standing_roadmap::StepField;
use crate::coach::step_form::FormField;

// What a call was of, by the name its message keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedAbility {
    Ran(RoadmapAbility),
    // What a turn was told of the roadmaps before Coach read for itself.
    Context,
    // What a turn was told of the New step form, which an earlier version of the app asked Coach from.
    Draft,
    Unknown,
}

impl RecordedAbility {
    const CONTEXT: &'static str = "context";
    const DRAFT: &'static str = "draft";

    pub fn new(name: &str) -> RecordedAbility {
        match name {
            RecordedAbility::CONTEXT => RecordedAbility::Context,
            RecordedAbility::DRAFT => RecordedAbility::Draft,
            name => {
                RoadmapAbility::named(name).map_or(RecordedAbility::Unknown, RecordedAbility::Ran)
            }
        }
    }
}

// A call as the message of its turn keeps it: how much it answered, and none of what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedCall {
    ability: RecordedAbility,
    // None of one about every roadmap.
    tree: Option<TreeId>,
    is_done: bool,
    count: Option<u64>,
    fresh: Option<u64>,
    done: Option<u64>,
    steps: Vec<StepId>,
    fields: Vec<StepField>,
}

impl RecordedCall {
    // Those of a message, in the order they ran.
    pub fn listed(message: &CoachMessage) -> Vec<RecordedCall> {
        let calls = message.calls().map(Payload::as_str);
        let calls = calls.and_then(|calls| Json::parse(calls.as_bytes()).ok());
        let calls = calls.as_ref().and_then(Json::as_array).unwrap_or_default();

        calls.iter().map(RecordedCall::new).collect()
    }

    fn new(call: &Json) -> RecordedCall {
        let text = |member: &str| call.get(member).and_then(Json::as_str);
        let count = |member: &str| call.get(member).and_then(Json::as_number)?.safe_count();
        let texts = |member: &str| {
            let listed = call.get(member).and_then(Json::as_array).unwrap_or_default();
            listed.iter().filter_map(Json::as_str)
        };
        let fields = StepField::all().into_iter();

        RecordedCall {
            ability: RecordedAbility::new(text("ability").unwrap_or_default()),
            tree: text("treeId").and_then(|tree| TreeId::new(tree).ok()),
            is_done: text("outcome") == Some(CallFacts::DONE),
            count: count("steps"),
            fresh: count("fresh"),
            done: count("done"),
            steps: texts("nodeIds").filter_map(|step| StepId::new(step).ok()).collect(),
            fields: fields.filter(|field| texts("fields").any(|it| it == field.name())).collect(),
        }
    }

    pub fn ability(&self) -> RecordedAbility {
        self.ability
    }

    pub fn tree(&self) -> Option<TreeId> {
        self.tree
    }

    // Whether it answered, and was not refused.
    pub fn is_done(&self) -> bool {
        self.is_done
    }

    // The steps it answered, or the roadmaps of one that lists those.
    pub fn count(&self) -> u64 {
        self.count.unwrap_or_default()
    }

    // Those of its steps that the turn had not read before. None of a call that answers no steps, and of one from before that was counted.
    pub fn fresh(&self) -> Option<u64> {
        self.fresh
    }

    // Those of its steps that were done. None where it did not say of each.
    pub fn done(&self) -> Option<u64> {
        self.done
    }

    // The steps it asked for by name.
    pub fn steps(&self) -> &[StepId] {
        &self.steps
    }

    pub fn fields(&self) -> &[StepField] {
        &self.fields
    }
}

// What a write did to its step, as its receipt says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptChange {
    Completed,
    Reset,
    Renamed,
    Described,
    Relinked,
    // More of it than one of these.
    Changed,
    // By their words.
    AddedSubtasks(Vec<String>),
    // With the names of the steps it follows.
    Created(Vec<String>),
    // With the name of the step it follows from then on.
    Linked(String),
    // It filled the New step form of an earlier version of the app, and wrote nothing.
    Drafted(Vec<FormField>),
}

// What a message tells of one write that stood, by the name its step had then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedReceipt {
    tree: TreeId,
    step: StepId,
    label: String,
    change: ReceiptChange,
}

impl RecordedReceipt {
    // None of one in a shape that this build cannot read, which keeps its place among the others.
    pub fn new(receipt: &Json) -> Option<RecordedReceipt> {
        let text = |member: &str| receipt.get(member).and_then(Json::as_str);

        Some(RecordedReceipt {
            tree: TreeId::new(text("treeId")?).ok()?,
            step: StepId::new(text("nodeId")?).ok()?,
            label: text("label")?.to_owned(),
            change: RecordedReceipt::told_change(receipt, text("change")?)?,
        })
    }

    // Lists that were too long for the message are not in it, and the change is told without them.
    fn told_change(receipt: &Json, change: &str) -> Option<ReceiptChange> {
        let texts = |member: &str| {
            let listed = receipt.get(member).and_then(Json::as_array).unwrap_or_default();
            listed.iter().filter_map(Json::as_str).map(str::to_owned).collect::<Vec<String>>()
        };
        let fields = texts("fields");
        let named = |field: &FormField| fields.iter().any(|named| named == field.name());

        Some(match change {
            "completed" => ReceiptChange::Completed,
            "reset" => ReceiptChange::Reset,
            "created" => ReceiptChange::Created(texts("prerequisites")),
            "linked" => match texts("prerequisites").into_iter().next() {
                Some(followed) => ReceiptChange::Linked(followed),
                None => ReceiptChange::Changed,
            },
            "drafted" => {
                ReceiptChange::Drafted(FormField::all().into_iter().filter(named).collect())
            }
            "changed" => match (fields.as_slice(), texts("items")) {
                ([], items) if !items.is_empty() => ReceiptChange::AddedSubtasks(items),
                ([field], items) if items.is_empty() => match field.as_str() {
                    "label" => ReceiptChange::Renamed,
                    "description" => ReceiptChange::Described,
                    "links" => ReceiptChange::Relinked,
                    _ => ReceiptChange::Changed,
                },
                (_, _) => ReceiptChange::Changed,
            },
            _ => return None,
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn change(&self) -> &ReceiptChange {
        &self.change
    }
}
