use std::collections::BTreeMap;

use device_ai::ids::CallId;
use product_roadmap::ids::{KindId, MessageId, ProposalId, ReplicaId, StepId, TreeId};
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::coach::proposals::minted_record::MintedRecord;
use crate::coach::proposals::propose::ProposeRoadmapChange;
use crate::coach::records::coach_reading::CoachReading;
use crate::coach::records::facts::CallFacts;
use crate::coach::records::run_write::RunRefusal;
use crate::coach::records::running_mark::{CoachRun, RunMade, RunningMark};
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing_reading::{Extent, StandingReading};
use crate::coach::turn_reads::TurnReads;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::reading::RoadmapReading;

// A set of changes that Coach asks for, kept as a proposal and written nowhere else: its roadmap stays as it is until the person applies it. The phone's row of the turn takes the call's name in the same commit, so one call never makes two.
#[derive(Clone)]
pub struct RunProposal {
    message: MessageId,
    asked_in: CallId,
    call: String,
    tree: TreeId,
    input: Json,
    about: Option<TreeId>,
    reads: TurnReads,
}

impl RunProposal {
    pub fn new(
        message: MessageId,
        asked_in: CallId,
        call: String,
        tree: TreeId,
        input: Json,
    ) -> RunProposal {
        RunProposal {
            message,
            asked_in,
            call,
            tree,
            input,
            about: None,
            reads: TurnReads::default(),
        }
    }

    // What the conversation is about, and what its turn has read, which is what the model wrote the changes over.
    pub fn with_turn(self, about: Option<TreeId>, reads: TurnReads) -> RunProposal {
        RunProposal {
            about,
            reads,
            ..self
        }
    }
}

impl RoadmapAct for RunProposal {
    type Made = Result<CoachRun, RunRefusal>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Self::Made>, ActError> {
        let refused = |refusal| Ok(Decision::new(Err(refusal), None));
        let replica = ReplicaId::new(desk.head().replica().as_str());
        let mut reading = RoadmapReading::new(desk.store())?;
        let turn = CoachReading::new(&mut reading).turn_message(&self.message, replica)?;
        let mark = match turn.running() {
            Ok(mark) => mark,
            Err(refusal) => return refused(RunRefusal::Record(refusal)),
        };
        if let Some(run) = mark.run(&self.asked_in, &self.call) {
            return Ok(Decision::new(Ok(run.clone()), None));
        }

        // What an earlier act has still to write would leave the proposal out of date as it lands.
        if !reading.made_note(self.tree)?.is_finished() {
            let tree = self.tree.text();
            let refusal = CoachRefusal::naming(RefusalCode::RoadmapNotReady, &tree);
            return refused(RunRefusal::Call(refusal));
        }
        let standing = StandingReading::new(Extent::Around(self.tree));
        let standing = standing.with_stamps().with_every_step().standing(&mut reading)?;
        let proposals = CoachReading::new(&mut reading).proposals_about(self.tree)?;
        let call = ProposeRoadmapChange::new(&self.input);
        let change = call
            .as_ref()
            .map_err(CoachRefusal::clone)
            .and_then(|call| call.answer(&standing, self.about, &self.reads, &mark.proposed()));
        let change = match change {
            Ok(change) => change,
            Err(refusal) => return refused(RunRefusal::Call(refusal)),
        };

        let id = IdMint::new(RoadmapScope::Account, DrawnRecord::PROPOSAL)
            .id(desk, |id| ProposalId::new(id).ok())?;
        let steps = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
        let kinds = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::KIND);
        let mut ids = BTreeMap::new();
        for (name, is_kind) in change.refs() {
            let id = match is_kind {
                true => kinds.id(desk, |id| KindId::new(id).ok())?.as_str().to_owned(),
                false => steps.id(desk, |id| StepId::new(id).ok())?.as_str().to_owned(),
            };
            ids.insert(name.to_owned(), id);
        }

        let minted = match change.minted(id.as_str(), &ids) {
            Ok(minted) => minted,
            Err(refusal) => return refused(RunRefusal::Call(refusal)),
        };
        let record = MintedRecord::new(id, self.tree);
        let message = turn.coach().ok();
        let draft = match record.draft(&self.message, message, &minted, &proposals) {
            Ok(draft) => draft,
            Err(refusal) => return refused(RunRefusal::Record(refusal)),
        };

        let facts = CallFacts::call(ProposeRoadmapChange::NAME, &self.input, CallFacts::DONE);
        let made = RunMade::Proposal {
            tree: self.tree,
            answer: minted.result().clone(),
        };
        let run = CoachRun::new(&self.asked_in, &self.call, facts, made);
        let mark = mark.with_run(run.clone());
        let draft = draft.with_device_row(&RunningMark::key(&self.message), Some(mark.row()));
        Ok(Decision::new(Ok(run), Some((RoadmapScope::Account, draft))))
    }
}
