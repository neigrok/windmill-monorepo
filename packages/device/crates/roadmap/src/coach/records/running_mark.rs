use device_ai::ids::CallId;
use device_coach::product::RoundMark;
use product_roadmap::ids::{MessageId, StepId, TreeId};
use product_roadmap::records::{Life, Step};
use product_roadmap::values::SubtaskLabel;
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::acts::added_subtasks::AddedSubtasks;
use crate::coach::records::facts::ReceiptFacts;
use crate::coach::refusal::RefusalCode;
use crate::step::workspace::{ItemId, Subtask};

// The subtasks of a write whose words stand already, for a store takes the records of one scope at a time. They are written only over the step as those words left it.
#[derive(Clone, PartialEq)]
pub struct RestOfWrite {
    added: AddedSubtasks,
    over: String,
}

impl RestOfWrite {
    pub fn new(added: AddedSubtasks, over: String) -> RestOfWrite {
        RestOfWrite { added, over }
    }

    pub fn added(&self) -> &AddedSubtasks {
        &self.added
    }

    // What a step and its subtasks say, as a digest: it tells whether a person changed any of it since.
    pub fn digest(step: &Step, subtasks: &[Subtask]) -> String {
        let text = |text: &str| Json::String(text.into());
        let links = step.links().iter().flat_map(|link| [text(link.url()), text(link.label())]);
        let subtasks = subtasks.iter().flat_map(|subtask| {
            let done = Json::Bool(subtask.is_done());
            [text(subtask.id().as_str()), text(subtask.label()), done]
        });
        let said = ObjectBuilder::new()
            .bool("present", step.present())
            .str("label", step.label())
            .str("description", step.description())
            .json("links", Json::Array(links.collect()))
            .json("subtasks", Json::Array(subtasks.collect()));

        RowHash::new(&Canonical::new(&said.object())).to_string()
    }

    // The digest of the step and its subtasks that this was to follow.
    pub fn over(&self) -> &str {
        &self.over
    }

    fn from_row(row: &Json) -> Option<RestOfWrite> {
        let text = |member: &str| row.get(member).and_then(Json::as_str);
        let subtasks = row.get("subtasks").and_then(Json::as_array)?.iter().map(|subtask| {
            let id = subtask.get("id").and_then(Json::as_str)?;
            let label = subtask.get("label").and_then(Json::as_str)?;
            Some((ItemId::new(id), SubtaskLabel::new(label).ok()?))
        });

        let tree = TreeId::new(text("treeId")?).ok()?;
        let step = StepId::new(text("nodeId")?).ok()?;
        Some(RestOfWrite {
            added: AddedSubtasks::new(tree, step, subtasks.collect::<Option<_>>()?),
            over: text("over")?.to_owned(),
        })
    }

    fn row(&self) -> Json {
        let subtasks = self.added.items().iter().map(|(id, label)| {
            ObjectBuilder::new().str("id", id.as_str()).str("label", label.as_str()).object()
        });

        ObjectBuilder::new()
            .str("treeId", &self.added.tree().text())
            .str("nodeId", self.added.step().as_str())
            .json("subtasks", Json::Array(subtasks.collect()))
            .str("over", &self.over)
            .object()
    }
}

// How far a write that stands got.
#[derive(Clone, PartialEq)]
pub enum RunStage {
    Whole,
    Rest(RestOfWrite),
    // The rest was not written, by the code the model is told.
    Short(RefusalCode),
}

// A write of the turn that stands, by the call that asked for it. It is kept in the write's own commit, so nothing asks for it twice.
#[derive(Clone, PartialEq)]
pub struct CoachRun {
    asked_in: CallId,
    call: String,
    step: StepId,
    facts: Json,
    receipt: ReceiptFacts,
    stage: RunStage,
}

impl CoachRun {
    pub fn new(
        asked_in: &CallId,
        call: &str,
        step: StepId,
        facts: Json,
        receipt: ReceiptFacts,
    ) -> CoachRun {
        CoachRun {
            asked_in: asked_in.clone(),
            call: call.to_owned(),
            step,
            facts,
            receipt,
            stage: RunStage::Whole,
        }
    }

    pub fn with_rest(self, rest: RestOfWrite) -> CoachRun {
        CoachRun {
            stage: RunStage::Rest(rest),
            ..self
        }
    }

    // Once the rest stands too.
    pub fn finished(self) -> CoachRun {
        let receipt = match &self.stage {
            RunStage::Rest(rest) => {
                let items: Vec<SubtaskLabel> =
                    rest.added.items().iter().map(|(_, label)| label.clone()).collect();
                self.receipt.with_items(&items)
            }
            RunStage::Whole | RunStage::Short(_) => self.receipt,
        };

        CoachRun {
            receipt,
            stage: RunStage::Whole,
            ..self
        }
    }

    pub fn cut_short(self, code: RefusalCode) -> CoachRun {
        CoachRun {
            stage: RunStage::Short(code),
            ..self
        }
    }

    pub fn is_of(&self, asked_in: &CallId, call: &str) -> bool {
        self.asked_in == *asked_in && self.call == call
    }

    pub fn asked_in(&self) -> &CallId {
        &self.asked_in
    }

    pub fn call(&self) -> &str {
        &self.call
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn facts(&self) -> &Json {
        &self.facts
    }

    pub fn receipt(&self) -> &ReceiptFacts {
        &self.receipt
    }

    // What the conversation keeps of the write. A part that does not stand is named as missing.
    pub fn told_receipt(&self) -> Json {
        match &self.stage {
            RunStage::Whole => self.receipt.json().clone(),
            RunStage::Rest(_) | RunStage::Short(_) => {
                self.receipt.clone().with_missing("subtasks").json().clone()
            }
        }
    }

    pub fn stage(&self) -> &RunStage {
        &self.stage
    }

    fn from_row(row: &Json) -> Option<CoachRun> {
        let text = |member: &str| row.get(member).and_then(Json::as_str);
        let stage = match (row.get("rest"), text("short")) {
            (Some(rest), _) => RunStage::Rest(RestOfWrite::from_row(rest)?),
            (None, Some(name)) => {
                let code = RefusalCode::all().into_iter().find(|code| code.name() == name);
                RunStage::Short(code?)
            }
            (None, None) => RunStage::Whole,
        };

        Some(CoachRun {
            asked_in: CallId::new(text("callId")?)?,
            call: text("id")?.to_owned(),
            step: StepId::new(text("nodeId")?).ok()?,
            facts: row.get("call")?.clone(),
            receipt: ReceiptFacts::from_json(row.get("receipt")?.clone()),
            stage,
        })
    }

    fn row(&self) -> Json {
        let row = ObjectBuilder::new()
            .str("callId", self.asked_in.as_str())
            .str("id", &self.call)
            .str("nodeId", self.step.as_str())
            .json("call", self.facts.clone())
            .json("receipt", self.receipt.json().clone());

        match &self.stage {
            RunStage::Rest(rest) => row.json("rest", rest.row()).object(),
            RunStage::Short(code) => row.str("short", code.name()).object(),
            RunStage::Whole => row.object(),
        }
    }
}

// The phone's own row of a turn it runs: the round in flight, and the writes that stand of it.
#[derive(Clone, PartialEq)]
pub struct RunningMark {
    message: MessageId,
    round: Option<RoundMark>,
    runs: Vec<CoachRun>,
}

impl RunningMark {
    // The kind of row the registry declares it under.
    pub const KIND: &'static str = "runningTurn";

    pub fn key(message: &MessageId) -> String {
        format!("{}:{}", RunningMark::KIND, message.as_str())
    }

    // Before the first round.
    pub fn new(message: MessageId) -> RunningMark {
        RunningMark {
            message,
            round: None,
            runs: Vec::new(),
        }
    }

    pub fn message_id(key: &str) -> Option<MessageId> {
        let id = key.strip_prefix(RunningMark::KIND)?.strip_prefix(':')?;

        MessageId::new(id).ok()
    }

    // None of a row that says nothing of a round, unless it holds the rest of a write. What else it holds and this build does not know, a run among it, is passed over, and the turn goes on.
    pub fn from_row(message: MessageId, row: &Json) -> Option<RunningMark> {
        let runs = row.get("runs").and_then(Json::as_array).unwrap_or_default().iter();
        let runs = runs.filter_map(CoachRun::from_row).collect();
        let round = RunningMark::round_in(row);

        let mark = RunningMark {
            message,
            round: round.clone().flatten(),
            runs,
        };
        (round.is_some() || mark.has_rest()).then_some(mark)
    }

    // The round a row names, where it names one or says that there is none yet.
    fn round_in(row: &Json) -> Option<Option<RoundMark>> {
        let bytes = row.get("bytesBefore")?.as_number()?.safe_count()?;
        let bytes = usize::try_from(bytes).ok()?;
        let round = match row.get("callId")? {
            Json::Null => None,
            Json::String(call) => Some(RoundMark::new(CallId::new(call)?, bytes)),
            Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => return None,
        };

        Some(round)
    }

    // Whether a part of a write is still to be written, which is known by no other record. So a row that says so is let go of by nothing before that part is written or told of as missing.
    pub fn has_rest(&self) -> bool {
        self.runs.iter().any(|run| match run.stage() {
            RunStage::Rest(_) => true,
            RunStage::Whole | RunStage::Short(_) => false,
        })
    }

    pub fn with_round(self, round: RoundMark) -> RunningMark {
        RunningMark {
            round: Some(round),
            ..self
        }
    }

    // With this run after the others, or in the place it had.
    pub fn with_run(mut self, run: CoachRun) -> RunningMark {
        let held = self
            .runs
            .iter_mut()
            .find(|held| held.asked_in == run.asked_in && held.call == run.call);

        match held {
            Some(held) => *held = run,
            None => self.runs.push(run),
        }
        self
    }

    pub fn message(&self) -> &MessageId {
        &self.message
    }

    pub fn round(&self) -> Option<&RoundMark> {
        self.round.as_ref()
    }

    pub fn runs(&self) -> &[CoachRun] {
        &self.runs
    }

    pub fn run(&self, asked_in: &CallId, call: &str) -> Option<&CoachRun> {
        self.runs.iter().find(|run| run.is_of(asked_in, call))
    }

    pub fn row(&self) -> Json {
        let bytes = self.round.as_ref().map_or(0, RoundMark::bytes_before);
        let bytes = u64::try_from(bytes).unwrap_or_default();
        let row = ObjectBuilder::new()
            .str_or_null(
                "callId",
                self.round.as_ref().map(|round| round.call().as_str()),
            )
            .count("bytesBefore", bytes);
        if self.runs.is_empty() {
            return row.object();
        }

        let runs = self.runs.iter().map(CoachRun::row);
        row.json("runs", Json::Array(runs.collect())).object()
    }
}
