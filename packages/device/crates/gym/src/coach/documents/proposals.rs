use std::collections::BTreeMap;

use product_gym::addresses::AppOrigin;
use product_gym::ids::MovementId;
use product_gym::plan::PlanEntry;
use product_gym::proposal::{
    Diff, LineChange, Proposal, ProposalSource, ProposalState, RoutineProposal, WorkoutProposal,
};
use product_gym::routine::Routine;
use product_gym::values::{Name, Revision};
use product_gym::workout::LoggedWorkout;
use sync_core::json::{Json, ObjectBuilder};

use crate::records::{DiffLines, Instant};

// A proposal as the model reads it: what it would change, where it stands, and the words that keep the model from saying it is done.
pub struct ProposalDocument;

impl ProposalDocument {
    // Without its lines, as a routine carries the one that waits.
    pub fn routine_head(proposed: &RoutineProposal, routine: Option<&Routine>) -> ObjectBuilder {
        let proposal = proposed.proposal();
        let told = ProposalDocument::head(proposal, proposed.id().as_str())
            .str("routineId", proposed.routine().as_str())
            .str("intent", proposed.intent().name());

        let counted = routine.and_then(|routine| {
            let numbered = routine.clone().with_revision(Revision::FIRST);
            proposed.base(&numbered).map(|base| base.change_count())
        });
        match proposal.change_count().or(counted) {
            Some(count) => told.count("changeCount", u64::from(count)),
            None => told,
        }
    }

    // `logged` says how many sets of each movement the log holds, so nobody drops one without knowing.
    pub fn routine(
        proposed: &RoutineProposal,
        routine: Option<&Routine>,
        logged: &BTreeMap<MovementId, usize>,
        app: &AppOrigin,
    ) -> Json {
        let proposal = proposed.proposal();
        let base_name = proposed.base_name().or(routine.map(Routine::name));
        // A routine the account has not counted yet is at its first revision.
        let counted = routine.map(|routine| routine.revision().unwrap_or(Revision::FIRST));
        let base_revision = proposal.base_revision().or(counted);

        let mut told = ProposalDocument::routine_head(proposed, routine)
            .str("name", proposed.name().as_str())
            .json(
                "changes",
                ProposalDocument::changes(proposal.changes(), Some(logged)),
            );
        if let Some(revision) = base_revision {
            told = told.count("baseRevision", u64::from(revision.count()));
        }
        if let Some(name) = base_name {
            told = told.str("baseName", name.as_str());
        }

        let base_name = base_name.map(Name::as_str).unwrap_or_default();
        let note = match proposal.state() {
            ProposalState::Pending => format!(
                "Nothing has changed. {base_name} still reads exactly as it did, and this proposal is waiting in the lifter's app until they open it and tap Apply — no tool on this connection can apply it. Say so when you answer: the routine is unchanged and something is waiting for them."
            ),
            ProposalState::Applied => "This proposal was already applied by the lifter — this is the record of it, not a second change.".to_owned(),
            ProposalState::Dismissed => "The lifter rejected this proposal. Nothing changed. It stays in the routine's history. Do not resend the same id; propose again only if you have something different to say.".to_owned(),
            ProposalState::Superseded { .. } => "This proposal was superseded — the routine moved after it was minted, so it can no longer be applied. Read the routine again with list_routines before you propose anything else.".to_owned(),
        };
        ObjectBuilder::new()
            .json("proposal", told.object())
            .str("reviewUrl", &app.proposal_url(proposed.id()))
            .str("note", &note)
            .object()
    }

    // The person decides it on the workout's own card, which has no address.
    pub fn workout(proposed: &WorkoutProposal, workout: Option<&LoggedWorkout>) -> Json {
        let proposal = proposed.proposal();
        let planned: &[PlanEntry] =
            workout.map(|workout| workout.workout().planned()).unwrap_or_default();
        let change_count =
            proposal.change_count().unwrap_or_else(|| proposal.changes().change_count(planned));
        let base_revision = proposal
            .base_revision()
            .or(workout.map(|workout| workout.workout().plan_revision()))
            .unwrap_or(Revision::FIRST);

        let told = ProposalDocument::head(proposal, proposed.id().as_str())
            .str("sessionId", proposed.workout().as_str())
            .count("changeCount", u64::from(change_count))
            .count("baseRevision", u64::from(base_revision.count()))
            .json(
                "changes",
                ProposalDocument::changes(proposal.changes(), None),
            );
        let note = match proposal.state() {
            ProposalState::Pending => {
                "Nothing has changed. This workout keeps its plan, and this change is waiting on its card in the lifter's app until they tap Apply — no tool on this connection can apply it. Say so when you answer: the workout is unchanged and a change is waiting for them."
            }
            ProposalState::Applied => {
                "This change was already applied by the lifter — this is the record of it, not a second change."
            }
            ProposalState::Dismissed => {
                "The lifter dismissed this change, and the workout kept its plan. Do not resend the same id; propose again only if you have something different to say."
            }
            ProposalState::Superseded { .. } => {
                "This change was superseded — the workout's plan moved, or a newer change replaced it, so it can no longer be applied. Read the workout again with get_session before you propose anything else."
            }
        };

        ObjectBuilder::new().json("proposal", told.object()).str("note", note).object()
    }

    fn head<I: Clone + PartialEq>(proposal: &Proposal<I>, id: &str) -> ObjectBuilder {
        let told = ObjectBuilder::new()
            .str("id", id)
            .str("state", proposal.state().name())
            .str("summary", proposal.summary())
            .json("source", ProposalDocument::source(proposal.source()));

        match proposal.settled_at() {
            Some(at) => told.json("settledAt", Instant::written(at)),
            None => told,
        }
    }

    fn source(source: &ProposalSource) -> Json {
        let mut told = ObjectBuilder::new().str("door", source.door().name());
        if let Some(connection) = source.connection() {
            told = told.str("connection", connection);
        }
        if let Some(agent) = source.agent() {
            told = told.str("agent", agent);
        }
        if let Some(thread) = source.thread() {
            told = told.str("thread", thread.as_str());
        }

        told.object()
    }

    fn changes(changes: &Diff, logged: Option<&BTreeMap<MovementId, usize>>) -> Json {
        let lines = (1..).zip(changes.lines()).map(|(position, line)| {
            let told = DiffLines::written_line(line).count("position", position);

            match logged.filter(|_| line.change() == LineChange::Removed) {
                Some(logged) => {
                    let sets = logged.get(line.movement()).copied().unwrap_or_default();
                    told.count("loggedSets", sets as u64).object()
                }
                None => told.object(),
            }
        });

        Json::Array(lines.collect())
    }
}
