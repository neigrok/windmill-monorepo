use std::collections::BTreeSet;

use device_ai::ids::CallId;
use device_coach::product::RoundMark;
use product_roadmap::ids::{MessageId, StepId, TreeId};
use product_roadmap::records::{Life, Step};
use product_roadmap::values::SubtaskLabel;
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};

use crate::acts::added_subtasks::AddedSubtasks;
use crate::coach::ability::RoadmapAbility;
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

// What a call made that is to be made once.
#[derive(Clone, PartialEq)]
pub enum RunMade {
    // A write of a step, with what the conversation keeps of it.
    Step {
        step: StepId,
        receipt: ReceiptFacts,
        stage: RunStage,
    },
    // A proposal, with what the model was told of it.
    Proposal {
        tree: TreeId,
        answer: Json,
    },
}

impl RunMade {
    const PROPOSAL: &'static str = "proposal";

    fn from_row(row: &Json) -> Option<RunMade> {
        let text = |member: &str| row.get(member).and_then(Json::as_str);
        if let Some(proposal) = row.get(RunMade::PROPOSAL) {
            let tree = proposal.get("treeId").and_then(Json::as_str)?;
            return Some(RunMade::Proposal {
                tree: TreeId::new(tree).ok()?,
                answer: proposal.get("answer")?.clone(),
            });
        }

        let stage = match (row.get("rest"), text("short")) {
            (Some(rest), _) => RunStage::Rest(RestOfWrite::from_row(rest)?),
            (None, Some(name)) => {
                let code = RefusalCode::all().into_iter().find(|code| code.name() == name);
                RunStage::Short(code?)
            }
            (None, None) => RunStage::Whole,
        };
        Some(RunMade::Step {
            step: StepId::new(text("nodeId")?).ok()?,
            receipt: ReceiptFacts::from_json(row.get("receipt")?.clone()),
            stage,
        })
    }

    fn noted(&self, row: ObjectBuilder) -> ObjectBuilder {
        let (step, receipt, stage) = match self {
            RunMade::Step {
                step,
                receipt,
                stage,
            } => (step, receipt, stage),
            RunMade::Proposal { tree, answer } => {
                let made = ObjectBuilder::new().str("treeId", &tree.text());
                let made = made.json("answer", answer.clone());
                return row.json(RunMade::PROPOSAL, made.object());
            }
        };

        let row = row.str("nodeId", step.as_str()).json("receipt", receipt.json().clone());
        match stage {
            RunStage::Rest(rest) => row.json("rest", rest.row()),
            RunStage::Short(code) => row.str("short", code.name()),
            RunStage::Whole => row,
        }
    }
}

// A call of the turn whose write stands. It is kept in the write's own commit, so nothing asks for it twice.
#[derive(Clone, PartialEq)]
pub struct CoachRun {
    asked_in: CallId,
    call: String,
    facts: Json,
    made: RunMade,
}

impl CoachRun {
    pub fn new(asked_in: &CallId, call: &str, facts: Json, made: RunMade) -> CoachRun {
        CoachRun {
            asked_in: asked_in.clone(),
            call: call.to_owned(),
            facts,
            made,
        }
    }

    // Once the rest stands too.
    pub fn finished(self) -> CoachRun {
        let (step, receipt, rest) = match self.made {
            RunMade::Step {
                step,
                receipt,
                stage: RunStage::Rest(rest),
            } => (step, receipt, rest),
            made @ (RunMade::Step { .. } | RunMade::Proposal { .. }) => {
                return CoachRun { made, ..self };
            }
        };

        let items: Vec<SubtaskLabel> =
            rest.added.items().iter().map(|(_, label)| label.clone()).collect();
        let made = RunMade::Step {
            step,
            receipt: receipt.with_items(&items),
            stage: RunStage::Whole,
        };
        CoachRun { made, ..self }
    }

    pub fn cut_short(self, code: RefusalCode) -> CoachRun {
        let made = match self.made {
            RunMade::Step { step, receipt, .. } => RunMade::Step {
                step,
                receipt,
                stage: RunStage::Short(code),
            },
            made @ RunMade::Proposal { .. } => made,
        };

        CoachRun { made, ..self }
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

    pub fn facts(&self) -> &Json {
        &self.facts
    }

    pub fn made(&self) -> &RunMade {
        &self.made
    }

    // What the conversation keeps of the write. A part that does not stand is named as missing. A proposal is a record of its own, which the message names.
    pub fn told_receipt(&self) -> Option<Json> {
        let (receipt, stage) = match &self.made {
            RunMade::Step { receipt, stage, .. } => (receipt, stage),
            RunMade::Proposal { .. } => return None,
        };

        Some(match stage {
            RunStage::Whole => receipt.json().clone(),
            RunStage::Rest(_) | RunStage::Short(_) => {
                receipt.clone().with_missing("subtasks").json().clone()
            }
        })
    }

    // A proposal is made in one commit, whole.
    pub fn stage(&self) -> &RunStage {
        match &self.made {
            RunMade::Step { stage, .. } => stage,
            RunMade::Proposal { .. } => &RunStage::Whole,
        }
    }

    fn from_row(row: &Json) -> Option<CoachRun> {
        let text = |member: &str| row.get(member).and_then(Json::as_str);

        Some(CoachRun {
            asked_in: CallId::new(text("callId")?)?,
            call: text("id")?.to_owned(),
            facts: row.get("call")?.clone(),
            made: RunMade::from_row(row)?,
        })
    }

    fn row(&self) -> Json {
        let row = ObjectBuilder::new()
            .str("callId", self.asked_in.as_str())
            .str("id", &self.call)
            .json("call", self.facts.clone());

        self.made.noted(row).object()
    }
}

// The phone's own row of a turn it runs: the round in flight, what the turn did before that, and the writes that stand of it.
#[derive(Clone, PartialEq)]
pub struct RunningMark {
    message: MessageId,
    round: Option<RoundMark>,
    latest: Option<RoadmapAbility>,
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
            latest: None,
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
            latest: row.get("latest").and_then(Json::as_str).and_then(RoadmapAbility::named),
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

    pub fn with_round(self, round: RoundMark, latest: Option<RoadmapAbility>) -> RunningMark {
        RunningMark {
            round: Some(round),
            latest: latest.or(self.latest),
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

    // None until an ability has run.
    pub fn latest(&self) -> Option<RoadmapAbility> {
        self.latest
    }

    pub fn runs(&self) -> &[CoachRun] {
        &self.runs
    }

    pub fn run(&self, asked_in: &CallId, call: &str) -> Option<&CoachRun> {
        self.runs.iter().find(|run| run.is_of(asked_in, call))
    }

    // The roadmaps it has made a proposal about.
    pub fn proposed(&self) -> BTreeSet<TreeId> {
        let trees = self.runs.iter().filter_map(|run| match run.made() {
            RunMade::Proposal { tree, .. } => Some(*tree),
            RunMade::Step { .. } => None,
        });

        trees.collect()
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
        let row = match self.latest {
            Some(latest) => row.str("latest", latest.name()),
            None => row,
        };
        if self.runs.is_empty() {
            return row.object();
        }

        let runs = self.runs.iter().map(CoachRun::row);
        row.json("runs", Json::Array(runs.collect())).object()
    }
}
