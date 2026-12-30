use product_roadmap::ids::{StepId, TreeId};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::coach_write::CoachWrite;
use crate::coach::input::CallInput;
use crate::coach::proposals::propose::ProposeRoadmapChange;
use crate::coach::reads::find_nodes::FindNodes;
use crate::coach::reads::get_diagnostics::GetDiagnostics;
use crate::coach::reads::get_nodes::GetNodes;
use crate::coach::reads::get_progress::GetProgress;
use crate::coach::reads::get_tree::GetTree;
use crate::coach::reads::list_trees::ListTrees;
use crate::coach::refusal::CoachRefusal;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::turn_reads::TurnReads;
use crate::coach::writes::connect::Connect;
use crate::coach::writes::create_node::CreateNode;
use crate::coach::writes::set_progress::SetProgress;
use crate::coach::writes::update_node::UpdateNode;

// The abilities that read, each a page at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadAbility {
    GetTree,
    GetNodes,
    FindNodes,
    GetProgress,
    GetDiagnostics,
    ListTrees,
}

impl ReadAbility {
    pub fn all() -> [ReadAbility; 6] {
        [
            ReadAbility::GetTree,
            ReadAbility::GetNodes,
            ReadAbility::FindNodes,
            ReadAbility::GetProgress,
            ReadAbility::GetDiagnostics,
            ReadAbility::ListTrees,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            ReadAbility::GetTree => "get_tree",
            ReadAbility::GetNodes => "get_nodes",
            ReadAbility::FindNodes => "find_nodes",
            ReadAbility::GetProgress => "get_progress",
            ReadAbility::GetDiagnostics => "get_diagnostics",
            ReadAbility::ListTrees => "list_trees",
        }
    }

    pub fn answer(
        self,
        input: &Json,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<Json, CoachRefusal> {
        let input = CallInput::new(input);

        match self {
            ReadAbility::GetTree => GetTree::new(input)?.answer(roadmaps, about),
            ReadAbility::GetNodes => GetNodes::new(input)?.answer(roadmaps, about),
            ReadAbility::FindNodes => FindNodes::new(input)?.answer(roadmaps, about),
            ReadAbility::GetProgress => GetProgress::new(input)?.answer(roadmaps, about),
            ReadAbility::GetDiagnostics => GetDiagnostics::new(input)?.answer(roadmaps, about),
            ReadAbility::ListTrees => ListTrees::new(input)?.answer(roadmaps),
        }
    }
}

// The abilities that write at once, each as something a person does to a step by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteAbility {
    SetProgress,
    UpdateNode,
    CreateNode,
    Connect,
}

impl WriteAbility {
    pub fn all() -> [WriteAbility; 4] {
        [
            WriteAbility::SetProgress,
            WriteAbility::UpdateNode,
            WriteAbility::CreateNode,
            WriteAbility::Connect,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            WriteAbility::SetProgress => "set_progress",
            WriteAbility::UpdateNode => "update_node",
            WriteAbility::CreateNode => "create_node",
            WriteAbility::Connect => "connect",
        }
    }

    pub fn answer(
        self,
        input: &Json,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
        reads: &TurnReads,
    ) -> Result<CoachWrite, CoachRefusal> {
        let input = CallInput::new(input);

        match self {
            WriteAbility::SetProgress => SetProgress::new(input)?.answer(roadmaps, about),
            WriteAbility::UpdateNode => UpdateNode::new(input)?.answer(roadmaps, about, reads),
            WriteAbility::CreateNode => CreateNode::new(input)?.answer(roadmaps, about),
            WriteAbility::Connect => Connect::new(input)?.answer(roadmaps, about),
        }
    }

    // What the model is told once it stands: of a new step its id, of any other nothing, for it named the step itself.
    pub fn result(self, step: &StepId) -> Json {
        let result = ObjectBuilder::new();

        match self {
            WriteAbility::CreateNode => result.str("nodeId", step.as_str()).object(),
            WriteAbility::SetProgress | WriteAbility::UpdateNode | WriteAbility::Connect => {
                result.object()
            }
        }
    }
}

// All that Coach can do over a person's roadmaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadmapAbility {
    Read(ReadAbility),
    Write(WriteAbility),
    Propose,
}

impl RoadmapAbility {
    // None of one that this build has not.
    pub fn named(name: &str) -> Option<RoadmapAbility> {
        let reads = ReadAbility::all().into_iter().map(RoadmapAbility::Read);
        let writes = WriteAbility::all().into_iter().map(RoadmapAbility::Write);
        let mut abilities = reads.chain(writes).chain([RoadmapAbility::Propose]);

        abilities.find(|ability| ability.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            RoadmapAbility::Read(read) => read.name(),
            RoadmapAbility::Write(write) => write.name(),
            RoadmapAbility::Propose => ProposeRoadmapChange::NAME,
        }
    }
}
