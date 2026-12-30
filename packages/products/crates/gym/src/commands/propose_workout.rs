use std::collections::BTreeSet;

use crate::commands::propose_routine::ProposeRoutine;
use crate::errors::{RecordRef, Refusal, ValueError};
use crate::ids::{MovementId, WorkoutId, WorkoutProposalId};
use crate::intent::{Guard, Named, Origin};
use crate::movement::Movements;
use crate::plan::PlanEntry;
use crate::proposal::{Diff, Proposal, ProposalSource, WorkoutProposal};
use crate::rules::workout_proposals::propose_for_workout;
use crate::time::EpochMillis;
use crate::values::{EnteredText, Words};
use crate::workout::LoggedWorkout;

// A change to the plan of an open workout an agent proposes, under the id it minted, for the person to apply.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposeWorkout {
    id: WorkoutProposalId,
    workout: WorkoutId,
    entries: Vec<PlanEntry>,
    // The movements it takes out.
    removes: BTreeSet<MovementId>,
    summary: Words,
    source: ProposalSource,
}

impl ProposeWorkout {
    pub fn new(
        id: WorkoutProposalId,
        workout: WorkoutId,
        entries: Vec<PlanEntry>,
        removes: BTreeSet<MovementId>,
        summary: Option<&str>,
        source: ProposalSource,
    ) -> Result<ProposeWorkout, ValueError> {
        let summary = EnteredText::new(summary.unwrap_or_default())
            .within_bytes("a proposal's summary", ProposeRoutine::SUMMARY_BYTES)?;

        Ok(ProposeWorkout {
            id,
            workout,
            entries,
            removes,
            summary: summary.into_words(),
            source,
        })
    }

    pub fn id(&self) -> &WorkoutProposalId {
        &self.id
    }

    pub fn workout(&self) -> &WorkoutId {
        &self.workout
    }

    // The proposal as it lands, with the plan's revision it was made over. The ones it takes the place of are its rule's to settle.
    pub fn run(
        &self,
        held: &Named<WorkoutProposal>,
        workout: &Named<LoggedWorkout>,
        movements: &Movements,
        now: EpochMillis,
    ) -> Result<WorkoutProposal, Refusal> {
        held.refuse_taken(RecordRef::WorkoutProposal(self.id.clone()))?;
        let named = RecordRef::Workout(self.workout.clone());
        let workout = workout.standing(named.clone())?;

        let planned = workout.workout().planned();
        let changes = Diff::new(planned, &self.entries);
        let change_count = changes.change_count(planned);
        let proposal = Proposal::new(self.id.clone(), changes, self.source.clone())
            .with_summary(self.summary.as_str().to_owned());
        let proposal = WorkoutProposal::new(self.workout.clone(), proposal);

        propose_for_workout(
            &proposal,
            Origin::Server,
            Guard::Missing,
            Some(workout),
            movements,
            &[],
            now,
        )?;
        if change_count == 0 {
            return Err(Refusal::ProposalChangesNothing(named));
        }
        proposal.proposal().changes().refuse_unnamed(&self.removes)?;

        let landed = proposal
            .proposal()
            .clone()
            .with_base_revision(workout.workout().plan_revision())
            .with_change_count(change_count);
        Ok(proposal.with_proposal(landed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{Equipment, Pattern, SeedMovement, Seeds};
    use crate::plan::{Plan, Targets};
    use crate::proposal::Door;
    use crate::values::{Name, RestSeconds, Revision};
    use crate::workout::{Finish, Workout};

    fn line(rest: i64) -> PlanEntry {
        let rest = RestSeconds::new(rest).unwrap();
        PlanEntry::new(
            MovementId::new("bench-press").unwrap(),
            Targets::new(None, Some(rest)),
        )
    }

    // The one movement there is.
    fn bench_press() -> BTreeSet<MovementId> {
        BTreeSet::from([MovementId::new("bench-press").unwrap()])
    }

    fn run(entries: Vec<PlanEntry>, workout: Workout) -> Result<WorkoutProposal, Refusal> {
        run_over(&Named::Unknown, entries, BTreeSet::new(), workout)
    }

    fn run_over(
        held: &Named<WorkoutProposal>,
        entries: Vec<PlanEntry>,
        removes: BTreeSet<MovementId>,
        workout: Workout,
    ) -> Result<WorkoutProposal, Refusal> {
        let bench = SeedMovement::new(
            MovementId::new("bench-press").unwrap(),
            Name::new("Bench press"),
            Pattern::Press,
            Equipment::Barbell,
            Equipment::Barbell.step(),
            None,
        );
        let seeds = Seeds::new(vec![bench]);
        let movements = Movements::new(&seeds, vec![], vec![]);

        let proposed = ProposeWorkout::new(
            WorkoutProposalId::new("proposal-1").unwrap(),
            workout.id().clone(),
            entries,
            removes,
            Some("Rest longer"),
            ProposalSource::new(Door::Ask, None, None, None),
        );
        proposed.unwrap().run(
            held,
            &Named::Alive(LoggedWorkout::new(workout, vec![])),
            &movements,
            EpochMillis::new(2_000),
        )
    }

    #[test]
    fn a_plan_s_proposal_is_made_over_the_revision_it_changes_and_never_over_a_workout_that_ended()
    {
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_000),
        )
        .with_plan(Plan::new("Push".to_owned(), vec![line(120)]))
        .with_plan_revision(Revision::FIRST);
        let named = RecordRef::Workout(workout.id().clone());

        let made = run(vec![line(180)], workout.clone()).unwrap();
        assert_eq!(made.proposal().base_revision(), Some(Revision::FIRST));
        assert_eq!(made.proposal().change_count(), Some(1));
        assert_eq!(made.proposal().summary(), "Rest longer");
        assert_eq!(made.proposal().changes().document(), [line(180)]);

        assert_eq!(
            run(vec![line(120)], workout.clone()),
            Err(Refusal::ProposalChangesNothing(named))
        );

        let ended = workout.clone().with_finish(Finish::new(EpochMillis::new(1_500), None));
        assert_eq!(
            run(vec![line(180)], ended),
            Err(Refusal::WorkoutFinished(workout.id().clone()))
        );
    }

    #[test]
    fn a_plan_s_line_left_out_is_taken_out_only_where_the_proposal_names_its_movement() {
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_000),
        )
        .with_plan(Plan::new("Push".to_owned(), vec![line(120)]));
        let run = |entries: Vec<PlanEntry>, removes: BTreeSet<MovementId>| {
            run_over(&Named::Unknown, entries, removes, workout.clone())
        };

        let made = run(vec![], bench_press()).unwrap();
        assert_eq!(made.proposal().changes().removed(), bench_press());

        let refused = [
            run(vec![], BTreeSet::new()),
            run(vec![line(180)], bench_press()),
        ];
        assert_eq!(
            refused.map(|answer| answer.unwrap_err().to_string()),
            [
                "the proposal leaves out bench-press, which it does not name as removed",
                "the proposal names as removed bench-press, which it does not take out",
            ]
        );
    }

    #[test]
    fn a_proposal_is_never_made_under_the_id_of_one_that_is_gone() {
        let workout = Workout::new(
            WorkoutId::new("workout-1").unwrap(),
            EpochMillis::new(1_000),
        )
        .with_plan(Plan::new("Push".to_owned(), vec![line(120)]));

        let id = WorkoutProposalId::new("proposal-1").unwrap();
        assert_eq!(
            run_over(&Named::Dead, vec![line(180)], BTreeSet::new(), workout),
            Err(Refusal::RecordDead(RecordRef::WorkoutProposal(id)))
        );
    }
}
