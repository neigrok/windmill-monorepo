use crate::changes::Changes;
use crate::errors::Refusal;
use crate::intent::{Guard, Intent, Maker, Write, Written};
use crate::proposal::{RoutineProposal, WorkoutProposal};
use crate::routine::Routine;
use crate::rows::Rows;
use crate::rules::coach::{end_thread, write_message};
use crate::rules::movements::{name_own_movement, override_movement};
use crate::rules::notes::date_note;
use crate::rules::routine_proposals::propose_for_routine;
use crate::rules::routines::{count_revision, end_routine, found_routine, rewrite_routine};
use crate::rules::sets::{SetNumbers, correct_set, log_set};
use crate::rules::weigh_ins::refuse_weigh_in_ahead;
use crate::rules::workout_proposals::propose_for_workout;
use crate::rules::workouts::{end_workout, refuse_sent_plan, refuse_sent_workout, revise_plan};
use crate::time::EpochMillis;
use crate::workout::{LoggedSet, LoggedWorkout, Workout};

// What an intent brings with it, or why it is refused: its records in its order, each read as the ones before left it.
pub struct Consequences<'a> {
    intent: &'a Intent,
    rows: Rows<'a>,
    numbers: SetNumbers,
    changes: Changes,
    now: EpochMillis,
}

impl<'a> Consequences<'a> {
    pub fn new(intent: &'a Intent, stored: Rows<'a>, now: EpochMillis) -> Consequences<'a> {
        let numbers = SetNumbers::new(&stored.sets());

        let mut rows = stored;
        for written in intent.writes() {
            rows.land(written);
        }

        Consequences {
            intent,
            rows,
            numbers,
            changes: Changes::default(),
            now,
        }
    }

    pub fn settle(mut self) -> Result<Changes, Refusal> {
        if let Some(field) = self.intent.server_fields().first() {
            return Err(Refusal::ServerField(*field));
        }

        for written in self.intent.writes() {
            if let Written::Routine { write, .. } = written {
                self.append(count_revision(write)?);
            }
        }

        for (place, written) in self.intent.writes().iter().enumerate() {
            let changes = self.judge(written, &self.intent.writes()[place + 1..])?;
            self.append(changes);
        }

        Ok(self.changes)
    }

    fn append(&mut self, changes: Changes) {
        for change in changes.all() {
            self.rows.apply(change);
        }
        self.changes.merge(changes);
    }

    fn judge(&mut self, written: &Written, later: &[Written]) -> Result<Changes, Refusal> {
        match written {
            Written::Routine { write, is_renamed } => self.judge_routine(write, *is_renamed),
            Written::Movement { write, is_renamed } => name_own_movement(write, *is_renamed),
            Written::Override { write, is_renamed } => match write.joined() {
                Some(joined) => {
                    override_movement(write.stored(), joined, *is_renamed, self.rows.movements())
                }
                None => Ok(Changes::default()),
            },
            Written::Workout {
                write,
                maker,
                plan_guard,
            } => self.judge_workout(write, *maker, *plan_guard),
            Written::Set {
                write,
                maker,
                is_redated,
            } => self.judge_set(write, *maker, *is_redated),
            Written::RoutineProposal { write, guard } => match write {
                Write::Created(proposal) => self.judge_routine_proposal(proposal, *guard, later),
                Write::Changed { .. } | Write::Ended(_) => Ok(Changes::default()),
            },
            Written::WorkoutProposal { write, guard } => match write {
                Write::Created(proposal) => self.judge_workout_proposal(proposal, *guard, later),
                Write::Changed { .. } | Write::Ended(_) => Ok(Changes::default()),
            },
            Written::Thread(write) => match write {
                Write::Ended(thread) => Ok(end_thread(
                    &self.rows.messages_in(thread.id()),
                    &self.rows.routine_proposals_from(thread.id()),
                    &self.rows.workout_proposals_from(thread.id()),
                )),
                Write::Created(_) | Write::Changed { .. } => Ok(Changes::default()),
            },
            Written::Message { write, sent } => match write.joined() {
                Some(joined) => {
                    write_message(write.stored(), joined, sent).map(|()| Changes::default())
                }
                None => Ok(Changes::default()),
            },
            Written::Note { write, is_retitled } => match write.joined() {
                Some(joined) => date_note(write.stored(), joined, *is_retitled, self.now),
                None => Ok(Changes::default()),
            },
            Written::WeighIn(write) => match write.joined() {
                Some(joined) => {
                    refuse_weigh_in_ahead(joined, self.now).map(|()| Changes::default())
                }
                None => Ok(Changes::default()),
            },
        }
    }

    fn judge_routine(&self, write: &Write<Routine>, is_renamed: bool) -> Result<Changes, Refusal> {
        match write {
            Write::Created(routine) => found_routine(
                routine,
                self.rows.holds_creation(routine.id()),
                self.rows.movements(),
            ),
            Write::Changed { stored, joined } => rewrite_routine(
                stored,
                joined,
                is_renamed,
                self.rows.movements(),
                &self.rows.proposals_for_routine(joined.id()),
                self.now,
            ),
            Write::Ended(routine) => Ok(end_routine(
                &self.rows.proposals_for_routine(routine.id()),
                &self.rows.workouts_from(routine.id()),
            )),
        }
    }

    fn judge_workout(
        &self,
        write: &Write<Workout>,
        maker: Maker,
        plan_guard: Option<Guard>,
    ) -> Result<Changes, Refusal> {
        match write {
            Write::Created(workout) => {
                refuse_sent_workout(workout, maker).map(|()| Changes::default())
            }
            Write::Changed { stored, joined } => {
                let logged = LoggedWorkout::new(stored.clone(), self.rows.sets_in(stored.id()));
                if let Some(guard) = plan_guard {
                    let origin = self.intent.origin();
                    let movements = self.rows.movements();
                    refuse_sent_plan(&logged, joined, origin, guard, movements, self.now)?;
                }

                let proposals = self.rows.proposals_for_workout(joined.id());
                revise_plan(&logged, joined, &proposals, self.now)
            }
            Write::Ended(workout) => {
                let logged = LoggedWorkout::new(workout.clone(), self.rows.sets_in(workout.id()));
                end_workout(
                    &logged,
                    &self.rows.proposals_for_workout(workout.id()),
                    self.now,
                )
            }
        }
    }

    fn judge_set(
        &mut self,
        write: &Write<LoggedSet>,
        maker: Maker,
        is_redated: bool,
    ) -> Result<Changes, Refusal> {
        match write {
            Write::Created(set) => {
                let workout = self.rows.workout(set.workout());
                let changes = log_set(set, maker, workout, self.rows.movements())?;

                // The engine's serial writes the number; a movement that has none left is refused here.
                let number = self.numbers.number(set)?;
                self.numbers.take(set, number);
                Ok(changes)
            }
            Write::Changed { stored, joined } => {
                correct_set(stored, Some(joined), is_redated).map(|()| Changes::default())
            }
            Write::Ended(stored) => {
                correct_set(stored, None, is_redated).map(|()| Changes::default())
            }
        }
    }

    // A proposal later in the intent is newer than this one, so this one leaves it standing.
    fn judge_routine_proposal(
        &self,
        proposal: &RoutineProposal,
        guard: Guard,
        later: &[Written],
    ) -> Result<Changes, Refusal> {
        let mut rivals = self.rows.proposals_for_routine(proposal.routine());
        rivals.retain(|rival| {
            let is_newer = later.iter().any(|written| written.makes_routine_proposal(rival.id()));
            rival.id() != proposal.id() && !is_newer
        });

        propose_for_routine(
            proposal,
            self.intent.origin(),
            guard,
            self.rows.routine(proposal.routine()),
            self.rows.movements(),
            &rivals,
            self.now,
        )
    }

    fn judge_workout_proposal(
        &self,
        proposal: &WorkoutProposal,
        guard: Guard,
        later: &[Written],
    ) -> Result<Changes, Refusal> {
        let mut rivals = self.rows.proposals_for_workout(proposal.workout());
        rivals.retain(|rival| {
            let is_newer = later.iter().any(|written| written.makes_workout_proposal(rival.id()));
            rival.id() != proposal.id() && !is_newer
        });

        let workout = self
            .rows
            .workout(proposal.workout())
            .map(|workout| LoggedWorkout::new(workout.clone(), self.rows.sets_in(workout.id())));
        propose_for_workout(
            proposal,
            self.intent.origin(),
            guard,
            workout.as_ref(),
            self.rows.movements(),
            &rivals,
            self.now,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{Change, ProposalBase};
    use crate::coach::{Message, Role, Thread};
    use crate::ids::{
        MessageId, MovementId, RoutineId, RoutineProposalId, SetId, ThreadId, WorkoutId,
        WorkoutProposalId,
    };
    use crate::intent::{Origin, ServerField};
    use crate::movement::{Equipment, Movements, Pattern, SeedMovement, Seeds, Step};
    use crate::plan::{Plan, PlanEntry, SetTarget, Targets};
    use crate::proposal::{
        Diff, Door, Proposal, ProposalSource, ProposalState, RoutineIntent, Settlement,
    };
    use crate::values::{HeldLoad, Name, Reps, Revision, SetNumber};
    use crate::workout::{ClosedBy, Finish};

    fn seeds() -> Seeds {
        Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )])
    }

    fn line(kg: f64) -> PlanEntry {
        let target = SetTarget::new(None, Some(HeldLoad::new(kg).unwrap()));
        let targets = Targets::new(Some(vec![target]), None);
        PlanEntry::new(MovementId::new("squat").unwrap(), targets)
    }

    fn routine(kg: f64) -> Routine {
        let id = RoutineId::new("routine-1").unwrap();
        Routine::new(id, Name::new("Leg day"), vec![line(kg)])
            .with_revision(Revision::new(3).unwrap())
    }

    fn workout() -> Workout {
        let id = WorkoutId::new("workout-1").unwrap();
        Workout::new(id, EpochMillis::new(1_800_000_000_000))
    }

    fn set(id: &str, completed_at: EpochMillis) -> LoggedSet {
        LoggedSet::new(
            SetId::new(id).unwrap(),
            WorkoutId::new("workout-1").unwrap(),
            MovementId::new("squat").unwrap(),
            HeldLoad::new(100.0).unwrap(),
            Reps::new(5).unwrap(),
            completed_at,
        )
    }

    fn routine_proposal(id: &str, base: &Routine, kg: f64) -> RoutineProposal {
        RoutineProposal::new(
            RoutineId::new("routine-1").unwrap(),
            RoutineIntent::Revise,
            Name::new("Leg day"),
            Proposal::new(
                RoutineProposalId::new(id).unwrap(),
                Diff::new(base.entries(), &[line(kg)]),
                ProposalSource::new(Door::Ask, None, None, None),
            ),
        )
    }

    fn logged(set: LoggedSet) -> Written {
        Written::Set {
            write: Write::Created(set),
            maker: Maker::Delta,
            is_redated: false,
        }
    }

    fn proposed(proposal: RoutineProposal) -> Written {
        Written::RoutineProposal {
            write: Write::Created(proposal),
            guard: Guard::Held,
        }
    }

    #[test]
    fn a_register_the_server_writes_is_refused_from_anyone() {
        let seeds = seeds();
        let refusals = ServerField::all().map(|field| {
            let intent = Intent::new(Origin::Server, vec![field], vec![]);
            let rows = Rows::new(Movements::new(&seeds, vec![], vec![]));
            Consequences::new(&intent, rows, EpochMillis::EPOCH).settle().unwrap_err()
        });

        assert_eq!(refusals.each_ref().map(Refusal::code), ["invalid"; 11]);
        assert_eq!(
            refusals[0].to_string(),
            "the server alone writes revision of a routine"
        );
    }

    #[test]
    fn a_late_set_moves_the_finish_the_next_one_is_measured_from() {
        let seeds = seeds();
        let closed_at = EpochMillis::new(1_800_003_600_000);
        let three_hours_on = EpochMillis::new(1_800_014_400_000);
        let six_hours_on = EpochMillis::new(1_800_025_200_000);
        let stale = workout().with_finish(Finish::new(closed_at, Some(ClosedBy::Stale)));
        let settled = |writes: Vec<Written>| {
            let rows = Rows::new(Movements::new(&seeds, vec![], vec![]))
                .with_workouts(vec![stale.clone()]);
            let intent = Intent::new(Origin::Replica, vec![], writes);
            Consequences::new(&intent, rows, six_hours_on).settle()
        };
        let continued = |until: EpochMillis| Change::WorkoutContinued {
            workout: WorkoutId::new("workout-1").unwrap(),
            until,
        };

        let first = logged(set("set-0001", three_hours_on));
        let second = logged(set("set-0002", six_hours_on));
        assert_eq!(
            settled(vec![first.clone(), second.clone()]),
            Ok(Changes::new(vec![
                continued(three_hours_on),
                continued(six_hours_on)
            ]))
        );
        assert_eq!(
            settled(vec![second, first]),
            Err(Refusal::WorkoutFinished(
                WorkoutId::new("workout-1").unwrap()
            ))
        );
    }

    #[test]
    fn a_new_set_is_numbered_after_the_stored_ones_and_the_ones_logged_before_it() {
        let seeds = seeds();
        let at = EpochMillis::new(1_800_000_060_000);
        let last = SetNumber::new(i64::from(*SetNumber::RANGE.end())).unwrap();
        let before_last = SetNumber::new(i64::from(last.count()) - 1).unwrap();
        let settled = |stored: SetNumber, writes: Vec<Written>| {
            let rows = Rows::new(Movements::new(&seeds, vec![], vec![]))
                .with_workouts(vec![workout()])
                .with_sets(vec![set("set-0001", at).with_number(stored)]);
            let intent = Intent::new(Origin::Replica, vec![], writes);
            Consequences::new(&intent, rows, at).settle()
        };
        let deleted = Written::Set {
            write: Write::Ended(set("set-0001", at).with_number(last)),
            maker: Maker::Delta,
            is_redated: false,
        };
        let second = logged(set("set-0002", at));
        let third = logged(set("set-0003", at));

        assert_eq!(
            settled(before_last, vec![second.clone()]),
            Ok(Changes::default())
        );
        assert_eq!(
            settled(before_last, vec![second.clone(), third]).unwrap_err().code(),
            "invalid"
        );
        assert_eq!(
            settled(last, vec![deleted, second]).unwrap_err().code(),
            "invalid"
        );
    }

    #[test]
    fn a_proposal_sent_with_an_edit_is_over_the_routine_the_edit_left() {
        let seeds = seeds();
        let now = EpochMillis::new(1_800_000_000_000);
        let stored = routine(100.0);
        let edited = routine(105.0);
        let standing = routine_proposal("proposal-1", &stored, 102.5);
        let rows = Rows::new(Movements::new(&seeds, vec![], vec![]))
            .with_routines(vec![stored.clone()])
            .with_routine_proposals(vec![standing]);

        let edit = Written::Routine {
            write: Write::Changed {
                stored,
                joined: edited.clone(),
            },
            is_renamed: false,
        };
        let newer = routine_proposal("proposal-2", &edited, 110.0);
        let intent = Intent::new(Origin::Replica, vec![], vec![proposed(newer), edit]);

        let settled = |proposal: &str, by: Option<&str>| {
            Change::RoutineProposalSettled(Settlement::new(
                RoutineProposalId::new(proposal).unwrap(),
                ProposalState::Superseded {
                    by: by.map(|by| RoutineProposalId::new(by).unwrap()),
                },
                now,
            ))
        };
        assert_eq!(
            Consequences::new(&intent, rows, now).settle(),
            Ok(Changes::new(vec![
                Change::RoutineCounted {
                    routine: RoutineId::new("routine-1").unwrap(),
                    revision: Revision::new(4).unwrap(),
                },
                Change::RoutineProposalMade {
                    proposal: RoutineProposalId::new("proposal-2").unwrap(),
                    base: ProposalBase::new(Revision::new(4).unwrap(), 1),
                    routine_name: Name::new("Leg day"),
                },
                settled("proposal-1", Some("proposal-2")),
                settled("proposal-2", None),
            ]))
        );
    }

    #[test]
    fn of_two_proposals_in_one_intent_the_later_takes_the_place_of_the_earlier() {
        let seeds = seeds();
        let now = EpochMillis::new(1_800_000_000_000);
        let routine = routine(100.0);
        let rows =
            Rows::new(Movements::new(&seeds, vec![], vec![])).with_routines(vec![routine.clone()]);

        let first = routine_proposal("proposal-9", &routine, 105.0);
        let second = routine_proposal("proposal-1", &routine, 110.0);
        let intent = Intent::new(
            Origin::Replica,
            vec![],
            vec![proposed(first), proposed(second)],
        );

        let made = |id: &str| Change::RoutineProposalMade {
            proposal: RoutineProposalId::new(id).unwrap(),
            base: ProposalBase::new(Revision::new(3).unwrap(), 1),
            routine_name: Name::new("Leg day"),
        };
        assert_eq!(
            Consequences::new(&intent, rows, now).settle(),
            Ok(Changes::new(vec![
                made("proposal-9"),
                made("proposal-1"),
                Change::RoutineProposalSettled(Settlement::new(
                    RoutineProposalId::new("proposal-9").unwrap(),
                    ProposalState::Superseded {
                        by: Some(RoutineProposalId::new("proposal-1").unwrap()),
                    },
                    now
                )),
            ]))
        );
    }

    #[test]
    fn what_an_intent_ends_takes_what_hangs_from_it_and_nothing_else() {
        let seeds = seeds();
        let now = EpochMillis::new(1_800_000_600_000);
        let thread = Thread::new(
            ThreadId::new("thread-01").unwrap(),
            "Lighter legs".to_owned(),
        );
        let source = ProposalSource::new(
            Door::Ask,
            None,
            None,
            Some(ThreadId::new("thread-01").unwrap()),
        );

        let finished = workout()
            .with_plan(Plan::new("Leg day".to_owned(), vec![line(100.0)]))
            .with_routine(Some(RoutineId::new("routine-1").unwrap()), None)
            .with_finish(Finish::new(now, Some(ClosedBy::Finish)));
        let next_id = WorkoutId::new("workout-2").unwrap();
        let next = Workout::new(next_id.clone(), now)
            .with_routine(Some(RoutineId::new("routine-1").unwrap()), None);
        let for_next = WorkoutProposal::new(
            next_id,
            Proposal::new(
                WorkoutProposalId::new("proposal-2").unwrap(),
                Diff::new(&[], &[]),
                source,
            ),
        );
        let message = Message::new(
            MessageId::new("message-1").unwrap(),
            ThreadId::new("thread-01").unwrap(),
            Role::Lifter,
            now,
        );

        let rows = Rows::new(Movements::new(&seeds, vec![], vec![]))
            .with_routines(vec![routine(100.0)])
            .with_workouts(vec![finished.clone(), next])
            .with_sets(vec![set("set-0001", now)])
            .with_routine_proposals(vec![routine_proposal("proposal-1", &routine(100.0), 105.0)])
            .with_workout_proposals(vec![for_next])
            .with_messages(vec![message]);
        let intent = Intent::new(
            Origin::Replica,
            vec![],
            vec![
                Written::Workout {
                    write: Write::Ended(finished),
                    maker: Maker::Delta,
                    plan_guard: None,
                },
                Written::Routine {
                    write: Write::Ended(routine(100.0)),
                    is_renamed: false,
                },
                Written::Thread(Write::Ended(thread)),
            ],
        );

        assert_eq!(
            Consequences::new(&intent, rows, now).settle(),
            Ok(Changes::new(vec![
                Change::SetEnded(SetId::new("set-0001").unwrap()),
                Change::RoutineProposalEnded(RoutineProposalId::new("proposal-1").unwrap()),
                Change::WorkoutUnlinked(WorkoutId::new("workout-2").unwrap()),
                Change::MessageEnded(MessageId::new("message-1").unwrap()),
                Change::WorkoutProposalUnthreaded(WorkoutProposalId::new("proposal-2").unwrap()),
            ]))
        );
    }
}
